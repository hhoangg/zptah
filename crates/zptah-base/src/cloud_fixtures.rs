//! Fixtures of the cloud workspaces tests: `gh` and `sbx` faked, and a world of two codespaces and
//! two sandboxes. They use only `monocode_core` and the store, so tests of every layer can share
//! them (`test-support`).
use crate::runtime::Database;
use monocode_core::{
    cloud_sessions::{
        CloudRef, Host,
        backend::docker::{SandboxShell, ShellOutput},
        docker_start::{ClaudeAuth, SandboxSecrets},
        workspaces::WorkspaceTarget,
    },
    codespaces::{GhOutput, GhRunner},
    mono::cloud_api::CloudApi,
    remote::Machine,
    sandboxes::{SbxOutput, SbxRunner},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const AUTH_OK: &str = "github.com\n  \u{2713} Logged in to github.com account octo (keyring)\n  - Token scopes: 'codespace', 'repo'\n";
pub const USED: &str = "octo-used";
pub const LOST: &str = "octo-lost";
pub const SBX_USED: &str = "monoptah-fix-login-a1b2c3";
pub const SBX_LOST: &str = "monoptah-main-d4e5f6";

/// A time `hours` before now, as gh and sbx write it.
pub fn hours_ago(hours: f64) -> String {
    let ms = monocode_core::time::now_ms() - (hours * 3_600_000.0) as u64;
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

// ---------------------------------------------------------------------------- fakes

pub struct Gh {
    pub auth: Mutex<Result<GhOutput, String>>,
    pub list: Mutex<String>,
    pub calls: Mutex<Vec<String>>,
    /// `(uncommitted, unpushed)` per codespace for `view --json gitStatus`; clean when absent.
    pub git: Mutex<std::collections::HashMap<String, (bool, bool)>>,
    /// `view --json gitStatus` fails.
    pub git_fails: std::sync::atomic::AtomicBool,
}

impl Gh {
    pub fn new(list: Value) -> Arc<Self> {
        Arc::new(Self {
            auth: Mutex::new(Ok(ok(AUTH_OK))),
            list: Mutex::new(list.to_string()),
            calls: Mutex::new(vec![]),
            git: Mutex::new(Default::default()),
            git_fails: AtomicBool::new(false),
        })
    }
    pub fn count(&self, word: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.contains(word))
            .count()
    }
}

fn ok(stdout: &str) -> GhOutput {
    GhOutput {
        success: true,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

impl GhRunner for Gh {
    fn run(&self, args: &[String], _: Option<&str>) -> Result<GhOutput, String> {
        let line = args.join(" ");
        self.calls.lock().unwrap().push(line.clone());
        if line.starts_with("auth status") {
            return self.auth.lock().unwrap().clone();
        }
        if line.starts_with("codespace list") {
            return Ok(ok(&self.list.lock().unwrap()));
        }
        if line.starts_with("codespace view") && line.contains("gitStatus") {
            if self.git_fails.load(Ordering::Relaxed) {
                return Err("HTTP 502 from GitHub".into());
            }
            let (uncommitted, unpushed) = self
                .git
                .lock()
                .unwrap()
                .get(&args[3])
                .copied()
                .unwrap_or_default();
            return Ok(ok(&json!({"gitStatus": {"ahead": 0, "behind": 0,
                "hasUncommittedChanges": uncommitted, "hasUnpushedChanges": unpushed,
                "ref": "fix/login"}})
            .to_string()));
        }
        if line.starts_with("codespace view") {
            return Ok(ok(r#"{"state":"Available"}"#));
        }
        if line.starts_with("codespace delete") {
            // Gone from the account's list from now on.
            let name = &args[3];
            let mut list = self.list.lock().unwrap();
            let mut items: Vec<Value> = serde_json::from_str(&list).unwrap();
            items.retain(|item| item["name"] != name.as_str());
            *list = Value::Array(items).to_string();
            return Ok(ok(""));
        }
        if line.starts_with("codespace stop") {
            return Ok(ok(""));
        }
        if line.starts_with("api user/codespaces/") {
            return Ok(ok("https://octo-used.github.dev\n"));
        }
        panic!("unexpected gh call: {line}");
    }
}

pub fn codespace(name: &str, machine: &str, state: &str, created: String) -> Value {
    json!({
        "name": name, "displayName": format!("monoptah-{name}"), "state": state,
        "gitStatus": {"ref": "fix/login"}, "machineName": machine,
        "repository": "acme/alpha", "lastUsedAt": hours_ago(0.5), "createdAt": created,
    })
}

#[derive(Clone)]
pub struct Bx {
    pub id: &'static str,
    pub name: &'static str,
    pub state: String,
    pub cpus: u32,
    pub memory_mib: u64,
    pub created: String,
}

pub struct Sbx {
    pub boxes: Mutex<Vec<Bx>>,
    pub calls: Mutex<Vec<String>>,
    pub ls_reply: Mutex<Option<Result<SbxOutput, String>>>,
}

impl Sbx {
    pub fn new(boxes: Vec<Bx>) -> Arc<Self> {
        Arc::new(Self {
            boxes: Mutex::new(boxes),
            calls: Mutex::new(vec![]),
            ls_reply: Mutex::new(None),
        })
    }
    pub fn verbs(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.split_whitespace().next().unwrap().to_owned())
            .collect()
    }
    pub fn gone(&self, id: &str) -> bool {
        !self.boxes.lock().unwrap().iter().any(|b| b.id == id)
    }
}

fn json_of(b: &Bx) -> Value {
    json!({"id": b.id, "name": b.name, "agent": "shell", "state": b.state, "cpus": b.cpus,
        "memory_mib": b.memory_mib, "created_at": b.created})
}

fn sbx_ok(stdout: String) -> Result<SbxOutput, String> {
    Ok(SbxOutput {
        success: true,
        stdout,
        stderr: String::new(),
    })
}

impl SbxRunner for Sbx {
    fn run(&self, args: &[String], _: Option<&str>) -> Result<SbxOutput, String> {
        let args: Vec<&str> = args
            .iter()
            .map(String::as_str)
            .filter(|a| !matches!(*a, "--cloud" | "--no-input"))
            .collect();
        self.calls.lock().unwrap().push(args.join(" "));
        let mut boxes = self.boxes.lock().unwrap();
        match args[0] {
            "ls" => match self.ls_reply.lock().unwrap().clone() {
                Some(reply) => reply,
                None => sbx_ok(json!(boxes.iter().map(json_of).collect::<Vec<_>>()).to_string()),
            },
            "inspect" => {
                let Some(b) = boxes.iter_mut().find(|b| b.id == args[1]) else {
                    return Ok(SbxOutput {
                        success: false,
                        stdout: String::new(),
                        stderr: format!("error: sandbox '{}' not found", args[1]),
                    });
                };
                // A box that is going down has arrived by the time it is asked about.
                if matches!(b.state.as_str(), "stopping" | "hibernating") {
                    b.state = "stopped".into();
                }
                sbx_ok(json_of(b).to_string())
            }
            "stop" => {
                if let Some(b) = boxes.iter_mut().find(|b| b.id == args[1]) {
                    b.state = "stopping".into();
                }
                sbx_ok(String::new())
            }
            "rm" => {
                let id = args[args.len() - 1];
                boxes.retain(|b| b.id != id);
                sbx_ok(String::new())
            }
            other => panic!("unexpected sbx call: {other}"),
        }
    }
}

struct NoSsh;
impl SandboxShell for NoSsh {
    fn run(
        &self,
        _: &str,
        remote: &str,
        _: &str,
        _: &mut dyn FnMut(&str),
        _: &dyn Fn() -> bool,
        _: std::time::Duration,
    ) -> Result<ShellOutput, String> {
        panic!("ssh must not run: {remote}");
    }
}

struct NoSecrets;
impl SandboxSecrets for NoSecrets {
    fn claude_auth(&self, _: Option<&str>) -> Result<Option<ClaudeAuth>, String> {
        Ok(None)
    }
    fn git_payload(&self, _: &str, _: &str) -> Result<zeroize::Zeroizing<String>, String> {
        Err("no credentials in this test".into())
    }
}

#[derive(Default)]
pub struct FakeHost(pub Mutex<Vec<String>>, AtomicBool);
impl Host for FakeHost {
    fn machines(&self) -> Result<Vec<Machine>, String> {
        Ok(vec![])
    }
    fn connect(
        &self,
        _: &str,
        _: &str,
        _: &AtomicBool,
        _: &mut dyn FnMut(&str),
    ) -> Result<Machine, String> {
        panic!("the overview must not connect to a workspace")
    }
    fn ensure(&self, id: &str, _: &AtomicBool, _: &mut dyn FnMut(&str)) -> Result<(), String> {
        panic!("the overview must not wake {id}")
    }
    fn request(&self, id: &str, method: &str, _: Value) -> Result<Value, String> {
        panic!("unexpected host request {id} {method}")
    }
    fn disconnect(&self, id: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("disconnect {id}"));
        let _ = self.1.load(Ordering::Relaxed);
        Ok(())
    }
}

/// A real git checkout whose origin is the GitHub repository `acme/alpha`; removed on drop.
pub struct Checkout(pub PathBuf);
impl Checkout {
    pub fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "monoptah-workspaces-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["remote", "add", "origin", "git@github.com:acme/alpha.git"],
        ] {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        }
        Self(dir)
    }
    pub fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}
impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn memory_store() -> Database {
    Arc::new(Mutex::new(
        Store::open(std::path::Path::new(":memory:")).unwrap(),
    ))
}

pub fn api(store: &Database, gh: &Arc<Gh>, sbx: &Arc<Sbx>) -> Arc<CloudApi> {
    Arc::new(CloudApi::with_sandboxes(
        gh.clone(),
        Arc::new(FakeHost::default()),
        store.clone(),
        sbx.clone(),
        Arc::new(NoSsh),
        Arc::new(NoSecrets),
    ))
}

/// A live session of `local` in `cloud`; returns its id.
pub fn add_session(store: &Database, local: &str, cloud: &CloudRef) -> i64 {
    let store = store.lock().unwrap();
    let project = store
        .remember_cloud_ref_project(
            &format!("env-{}", cloud.name),
            &json!({"id":"p","cwd":"/workspaces/alpha"}),
            local,
            cloud,
        )
        .unwrap();
    store.create("claude", &project.key).unwrap().id
}

/// Two codespaces and two sandboxes; `USED` and `SBX_USED` have a session.
pub struct World {
    pub checkout: Checkout,
    pub store: Database,
    pub gh: Arc<Gh>,
    pub sbx: Arc<Sbx>,
    pub api: Arc<CloudApi>,
    pub used_session: i64,
    pub sandbox_session: i64,
}

pub fn world() -> World {
    world_in(memory_store())
}

/// [`world`] over `store`, which already holds other sessions.
pub fn world_in(store: Database) -> World {
    let checkout = Checkout::new();
    let gh = Gh::new(json!([
        codespace(USED, "basicLinux32gb", "Available", hours_ago(3.0)),
        codespace(LOST, "standardLinux32gb", "Shutdown", hours_ago(100.0)),
    ]));
    let sbx = Sbx::new(vec![
        Bx {
            id: "sbx_001a",
            name: SBX_USED,
            state: "running".into(),
            cpus: 4,
            memory_mib: 8192,
            created: hours_ago(2.0),
        },
        Bx {
            id: "sbx_001b",
            name: SBX_LOST,
            state: "hibernating".into(),
            cpus: 2,
            memory_mib: 4096,
            created: hours_ago(30.0),
        },
    ]);
    let used_session = add_session(&store, &checkout.path(), &CloudRef::codespace(USED));
    let sandbox_session = add_session(&store, &checkout.path(), &CloudRef::sandbox(SBX_USED));
    // The two orphans were this app's: an archived session still names each of them.
    for cloud in [CloudRef::codespace(LOST), CloudRef::sandbox(SBX_LOST)] {
        let id = add_session(&store, &checkout.path(), &cloud);
        store.lock().unwrap().set_archived(id, true).unwrap();
    }
    let api = api(&store, &gh, &sbx);
    World {
        checkout,
        store,
        gh,
        sbx,
        api,
        used_session,
        sandbox_session,
    }
}

// --------------------------------------------------------------------------- helpers

/// A workspace of the machine login (or a codespace), as a stop or delete names it.
pub fn target(cloud: CloudRef) -> WorkspaceTarget {
    WorkspaceTarget {
        cloud,
        account: None,
    }
}
