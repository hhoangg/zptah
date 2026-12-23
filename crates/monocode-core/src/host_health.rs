//! How loaded this machine is, for a web device's `host.health`: CPU, memory, load, the heavy
//! processes that zptah's sessions started, and a "high usage" state that uses the same
//! thresholds as the desktop's own resource warning ([`resources::Pressure`]).
//!
//! Measuring blocks (it reads the process table), so [`measure`] runs off the UI thread; a
//! [`Tracker`] then folds each reading into the sustained-usage state on the owner's thread.
//! Only executable names leave this module, never arguments: those can hold secrets.
use crate::resources::{self, Memory, OwnedProcess, Pressure, Reason, Sample, Usage};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Readings closer than this are served from the last one.
pub const MIN_INTERVAL: Duration = Duration::from_secs(3);
/// After a gap this long nobody was watching: start the sustained-usage count afresh.
const STALE_AFTER: Duration = Duration::from_secs(30);
/// How many processes one reading lists.
const MAX_PROCESSES: usize = 10;
/// A process is heavy from this much CPU (percent of one core) or memory.
const HEAVY_CPU: f64 = 5.0;
const HEAVY_MEMORY: u64 = 256 * 1024 * 1024;
const NAME_MAX: usize = 64;

/// One reading of the machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measurement {
    pub cpu_percent: Option<f64>,
    pub memory: Option<Memory>,
    pub memory_pressure: Option<u32>,
    pub load: Option<[f64; 3]>,
    pub processes: Vec<OwnedProcess>,
}

static TICKS: Mutex<Option<resources::CpuTicks>> = Mutex::new(None);

/// Forgets the previous CPU reading, so the next [`measure`] times its own short interval.
pub fn forget_cpu() {
    *TICKS.lock().unwrap_or_else(|error| error.into_inner()) = None;
}

/// Reads the machine. Blocking: the first reading after [`forget_cpu`] waits a moment to have
/// two CPU readings to compare. The CPU delta is kept apart from the desktop's own monitor, so
/// the two never shorten each other's interval.
pub fn measure() -> Measurement {
    let now = resources::cpu_ticks();
    let before = std::mem::replace(
        &mut *TICKS.lock().unwrap_or_else(|error| error.into_inner()),
        now,
    );
    let cpu_percent = match (before, now) {
        (Some(before), Some(now)) => resources::cpu_percent_between(before, now),
        (None, Some(first)) => {
            std::thread::sleep(Duration::from_millis(250));
            resources::cpu_ticks().and_then(|second| {
                *TICKS.lock().unwrap_or_else(|error| error.into_inner()) = Some(second);
                resources::cpu_percent_between(first, second)
            })
        }
        _ => None,
    };
    let (memory, memory_pressure) = resources::memory();
    Measurement {
        cpu_percent,
        memory,
        memory_pressure,
        load: resources::load_average(),
        processes: resources::processes().unwrap_or_default(),
    }
}

/// The sustained-usage state across readings.
#[derive(Debug, Default)]
pub struct Tracker {
    pressure: Pressure,
    last: Option<Instant>,
}

impl Tracker {
    /// Whether a reading taken at `now` is due, and whether the gap was long enough that the
    /// CPU baseline and the count must start afresh (call [`forget_cpu`] first then).
    pub fn due(&self, now: Instant) -> Due {
        match self.last {
            None => Due::Fresh,
            Some(last) if now.duration_since(last) >= STALE_AFTER => Due::Fresh,
            Some(last) if now.duration_since(last) >= MIN_INTERVAL => Due::Yes,
            Some(_) => Due::No,
        }
    }

    /// Folds `measurement` in and says what to show.
    pub fn observe(&mut self, measurement: Measurement, now: Instant, fresh: bool) -> Health {
        if fresh {
            self.pressure.pause();
        }
        self.last = Some(now);
        self.pressure.sample(
            Sample {
                usage: Usage {
                    cpu_percent: measurement.cpu_percent,
                    memory_pressure: measurement.memory_pressure,
                },
                stall_share: 0.,
            },
            now,
        );
        Health {
            high_usage: self.pressure.active,
            reasons: self.pressure.reasons.clone(),
            measurement,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// A reading was taken lately: serve it again.
    No,
    /// Take a reading.
    Yes,
    /// Take a reading and start afresh.
    Fresh,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub high_usage: bool,
    pub reasons: Vec<Reason>,
    pub measurement: Measurement,
}

impl Health {
    /// The `host.health` result. `session` maps a session the app owns to the id the web knows
    /// it by, or `None` when this device may not see it: that process is then left out.
    pub fn to_value(&self, mut session: impl FnMut(i64) -> Option<String>) -> Value {
        let m = &self.measurement;
        let processes: Vec<Value> = m
            .processes
            .iter()
            .filter(|p| p.cpu_percent >= HEAVY_CPU || p.memory_bytes >= HEAVY_MEMORY || p.agent)
            .filter_map(|p| {
                Some(json!({
                    "pid": p.pid,
                    "name": executable_name(&p.command),
                    "sessionId": session(p.session)?,
                    "cpuPercent": round1(p.cpu_percent),
                    "memoryBytes": p.memory_bytes,
                    "agent": p.agent,
                }))
            })
            .take(MAX_PROCESSES)
            .collect();
        json!({
            "cpuPercent": m.cpu_percent.map(round1),
            "memory": m.memory.map(|memory| json!({
                "usedBytes": memory.used_bytes,
                "totalBytes": memory.total_bytes,
            })),
            "load": m.load.map(|load| load.map(|v| (v * 100.).round() / 100.)),
            "highUsage": {
                "active": self.high_usage,
                "reasons": self.reasons.iter().map(|reason| match reason {
                    Reason::Cpu => "cpu",
                    Reason::Memory => "memory",
                    Reason::Stalls => "stalls",
                }).collect::<Vec<_>>(),
            },
            "processes": processes,
            "intervalMs": MIN_INTERVAL.as_millis() as u64,
        })
    }
}

fn round1(value: f64) -> f64 {
    (value * 10.).round() / 10.
}

/// The program's file name, without its path or arguments.
fn executable_name(command: &str) -> String {
    let program = command.split_whitespace().next().unwrap_or_default();
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    name.chars().take(NAME_MAX).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    fn busy() -> Measurement {
        Measurement {
            cpu_percent: Some(97.),
            memory_pressure: Some(1),
            ..Measurement::default()
        }
    }

    fn process(pid: u32, session: i64, command: &str, cpu: f64, mib: u64) -> OwnedProcess {
        OwnedProcess {
            pid,
            identity: format!("{pid}:1:1"),
            session,
            command: command.into(),
            cpu_percent: cpu,
            memory_bytes: mib * 1024 * 1024,
            agent: false,
        }
    }

    #[test]
    fn high_usage_needs_sustained_readings_and_clears_after_recovery() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        assert_eq!(tracker.due(start), Due::Fresh);
        assert!(!tracker.observe(busy(), at(start, 0), true).high_usage);
        assert_eq!(tracker.due(at(start, 1)), Due::No);
        assert_eq!(tracker.due(at(start, 4)), Due::Yes);
        assert!(!tracker.observe(busy(), at(start, 4), false).high_usage);
        let health = tracker.observe(busy(), at(start, 8), false);
        assert!(health.high_usage);
        assert_eq!(health.reasons, [Reason::Cpu]);
        let calm = Measurement {
            cpu_percent: Some(10.),
            memory_pressure: Some(1),
            ..Measurement::default()
        };
        let mut last = health;
        for step in 3..9 {
            last = tracker.observe(calm.clone(), at(start, step * 4), false);
        }
        assert!(!last.high_usage);
    }

    #[test]
    fn a_long_gap_starts_the_count_afresh() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        tracker.observe(busy(), at(start, 0), true);
        tracker.observe(busy(), at(start, 4), false);
        assert_eq!(tracker.due(at(start, 120)), Due::Fresh);
        // Two high readings before the gap do not count with the one after it.
        assert!(!tracker.observe(busy(), at(start, 120), true).high_usage);
    }

    #[test]
    fn memory_pressure_alone_raises_it() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        let squeezed = Measurement {
            cpu_percent: Some(20.),
            memory_pressure: Some(4),
            ..Measurement::default()
        };
        let mut health = tracker.observe(squeezed.clone(), at(start, 0), true);
        for step in 1..3 {
            health = tracker.observe(squeezed.clone(), at(start, step * 4), false);
        }
        assert!(health.high_usage);
        assert_eq!(health.reasons, [Reason::Memory]);
    }

    #[test]
    fn the_value_lists_heavy_processes_by_name_only_for_visible_sessions() {
        let health = Health {
            high_usage: false,
            reasons: vec![],
            measurement: Measurement {
                cpu_percent: Some(41.26),
                memory: Some(Memory {
                    used_bytes: 8,
                    total_bytes: 16,
                }),
                load: Some([1.234, 2., 3.]),
                memory_pressure: Some(1),
                processes: vec![
                    process(10, 1, "/usr/bin/cargo build --token=hunter2", 80., 100),
                    process(11, 2, "node server.js", 50., 100),
                    process(12, 1, "sleep 1", 0.1, 1),
                    process(13, 1, "rustc", 1., 512),
                ],
            },
        };
        let value = health.to_value(|id| (id == 1).then(|| format!("s{id}")));
        assert_eq!(value["cpuPercent"], 41.3);
        assert_eq!(value["memory"], json!({"usedBytes": 8, "totalBytes": 16}));
        assert_eq!(value["load"], json!([1.23, 2.0, 3.0]));
        let names: Vec<_> = value["processes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["name"].as_str().unwrap(),
                    p["sessionId"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(names, [("cargo", "s1"), ("rustc", "s1")]);
        assert!(!value.to_string().contains("hunter2"));
    }

    #[test]
    fn cpu_between_two_readings_ignores_idle_time() {
        use resources::{cpu_percent_between, CpuTicks};
        let before = CpuTicks {
            total: 100,
            idle: 60,
        };
        let now = CpuTicks {
            total: 200,
            idle: 110,
        };
        assert_eq!(cpu_percent_between(before, now), Some(50.));
        assert_eq!(cpu_percent_between(now, now), None);
        assert_eq!(cpu_percent_between(now, before), None);
    }

    #[test]
    fn proc_files_and_vm_stat_parse() {
        let stat = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4 5 6 7 8 9 10\n";
        assert_eq!(
            resources::parse_proc_stat(stat),
            Some(resources::CpuTicks {
                total: 1000,
                idle: 850
            })
        );
        assert_eq!(resources::parse_proc_stat("intr 1 2"), None);
        let meminfo = "MemTotal:       16000 kB\nMemFree: 100 kB\nMemAvailable:    4000 kB\n";
        assert_eq!(
            resources::parse_meminfo(meminfo),
            Some(Memory {
                used_bytes: 12000 * 1024,
                total_bytes: 16000 * 1024
            })
        );
        assert_eq!(resources::parse_meminfo("MemTotal: 5 kB"), None);
        let vm = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 5.\nPages active: 100.\nPages wired down: 50.\nPages occupied by compressor: 10.\n";
        assert_eq!(
            resources::parse_vm_stat(vm, 1 << 30),
            Some(Memory {
                used_bytes: 160 * 16384,
                total_bytes: 1 << 30
            })
        );
        assert_eq!(resources::parse_vm_stat("nonsense", 1 << 30), None);
    }

    #[test]
    fn pressure_levels_follow_the_memory_left() {
        let level = |used| {
            resources::pressure_from_memory(Memory {
                used_bytes: used,
                total_bytes: 100,
            })
        };
        assert_eq!(level(50), 1);
        assert_eq!(level(91), 2);
        assert_eq!(level(96), 4);
    }

    #[test]
    fn executable_names_drop_paths_and_arguments() {
        assert_eq!(executable_name("/opt/x/bin/node --inspect=0.0.0.0"), "node");
        assert_eq!(executable_name("C:\\tools\\cargo.exe build"), "cargo.exe");
        assert_eq!(executable_name(""), "");
    }
}
