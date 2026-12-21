//! The macOS side of the Ardia application: finding, quitting and hiding it through AppKit.
//! `osascript` would need the Apple Events permission, which this app (hardened runtime, no
//! apple-events entitlement) does not have, so the app registers this platform with the core.
use monocode_core::mono::browser::ardia::platform::{AppId, BUNDLE_ID, Platform, RealPlatform};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_foundation::NSString;
use std::sync::Arc;

struct MacPlatform;

fn running() -> Option<objc2::rc::Retained<NSRunningApplication>> {
    let id = NSString::from_str(BUNDLE_ID);
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).firstObject()
}

impl Platform for MacPlatform {
    fn can_launch(&self) -> bool {
        true
    }
    /// LaunchServices knows the bundle id wherever the app was copied to.
    fn installed(&self) -> bool {
        let id = NSString::from_str(BUNDLE_ID);
        NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&id)
            .is_some()
    }
    fn launch(&self) -> Result<(), String> {
        RealPlatform.launch()
    }
    /// A graceful quit request, like Cmd+Q in the app (Ardia may ask first when it is set to).
    fn quit(&self) -> Result<(), String> {
        match running() {
            Some(app) if app.terminate() => Ok(()),
            Some(_) => Err("Ardia did not accept the quit request".into()),
            None => Ok(()),
        }
    }
    fn is_hidden(&self) -> Option<bool> {
        running().map(|app| app.isHidden())
    }
    /// Ends a hung or stopped Ardia at once (SIGKILL through AppKit). Ardia restores its windows
    /// and tabs on the next launch.
    fn force_quit(&self) -> Result<(), String> {
        let Some(app) = running() else {
            return Ok(());
        };
        let pid = app.processIdentifier();
        app.forceTerminate();
        // A stopped (SIGSTOP) Ardia ignores `forceTerminate` (measured): kill it directly.
        let started = std::time::Instant::now();
        while !app.isTerminated() && started.elapsed() < std::time::Duration::from_secs(2) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Only the same Ardia process, still running: never a pid the system already reused.
        let same = running().is_some_and(|now| now.processIdentifier() == pid);
        if same && !app.isTerminated() && pid > 0 {
            // SAFETY: plain kill(2) on Ardia's own process id, read from AppKit just above.
            if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
                return Err(format!(
                    "could not kill Ardia: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(())
    }
    fn installed_version(&self) -> Option<String> {
        RealPlatform.installed_version()
    }
    fn frontmost_app(&self) -> Option<AppId> {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
    }
    fn is_active(&self) -> Option<bool> {
        running().map(|app| app.isActive())
    }
    /// Hides Ardia like Cmd+H. Ardia keeps running with its windows.
    fn hide(&self) -> Result<(), String> {
        match running() {
            Some(app) if !app.hide() => Err("Ardia did not accept the hide request".into()),
            _ => Ok(()),
        }
    }
    /// Gives the focus back to the application the user was in, found by its process id. No
    /// window is moved or raised beyond what activating that application does.
    fn activate(&self, pid: &AppId) -> Result<(), String> {
        match NSRunningApplication::runningApplicationWithProcessIdentifier(*pid) {
            Some(app) if app.activateWithOptions(NSApplicationActivationOptions::empty()) => Ok(()),
            Some(_) => Err(format!("application {pid} did not accept the activation")),
            None => Err(format!("application {pid} is not running any more")),
        }
    }
}

/// Registers the macOS platform with the core. Call it before the browser is first used.
pub fn register() {
    monocode_core::mono::browser::ardia::controller::set_platform(Arc::new(MacPlatform));
}

/// Live checks of the Ardia hardening against the real Ardia on this Mac, through zptah's own
/// path (this platform, the real `ardia` runner, the upstream's tool calls). Ignored: it quits,
/// stops and restarts the user's Ardia. Run with
/// `cargo ntest -p zptah-shell live_ardia -- --ignored --nocapture --test-threads=1`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use monocode_core::mono::browser::ardia::ArdiaUpstream;
    use monocode_core::mono::browser::ardia::controller::{Controller, Health, LAUNCH_WAIT};
    use monocode_core::mono::browser::ardia::runner::ProcessRunner;
    use monocode_core::mono::browser::ardia::upstream::Config;
    use monocode_core::mono::browser::gate::{ActConfig, Upstream};
    use monocode_core::mono::browser::trust::approval::{ApprovalQueue, UserAnswer};
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};

    fn call(up: &ArdiaUpstream, tool: &str, args: Value) -> (bool, String) {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": args}});
        let (reply, _) = up.post("", None, &message).unwrap();
        let result = reply.unwrap()["result"].clone();
        (
            result["isError"] == true,
            result["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(160)
                .collect(),
        )
    }

    /// Every tab id Ardia has open (the user's and zptah's).
    fn tab_ids(controller: &Controller) -> Vec<String> {
        let windows = controller
            .cli()
            .call("windows", &json!({}))
            .unwrap_or(Value::Null);
        windows
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|w| w["tabs"].as_array().cloned().unwrap_or_default())
            .filter_map(|t| t["id"].as_str().map(str::to_owned))
            .collect()
    }

    /// Resumes a stopped Ardia when the test ends, also when it fails.
    struct Resume;
    impl Drop for Resume {
        fn drop(&mut self) {
            if let Some(app) = running() {
                let _ = std::process::Command::new("/bin/kill")
                    .args(["-CONT", &app.processIdentifier().to_string()])
                    .status();
            }
            if running().is_none() {
                let _ = MacPlatform.launch();
            }
        }
    }

    fn signal(sig: &str) {
        let pid = running().expect("Ardia runs").processIdentifier();
        let status = std::process::Command::new("/bin/kill")
            .args([sig, &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        eprintln!("[live] sent {sig} to Ardia pid {pid}");
    }

    #[test]
    #[ignore = "live: quits, stops and restarts the real Ardia on this Mac"]
    fn live_ardia_hardening() {
        let controller = Controller::new(
            Arc::new(ProcessRunner::real()),
            Arc::new(MacPlatform),
            Arc::new(monocode_core::time::now_ms),
            LAUNCH_WAIT,
            Duration::from_millis(400),
        );
        controller.start_now().expect("Ardia starts");
        let profile = controller.profiles().unwrap()[0].id.clone();
        let queue = ApprovalQueue::new("live-mono");
        let weak = Arc::downgrade(&queue);
        let _sub = queue.subscribe(move || {
            if let Some(queue) = weak.upgrade() {
                for card in queue.pending() {
                    queue.answer(&card.id, UserAnswer::AllowOnce);
                }
            }
        });
        let up = ArdiaUpstream::new("live-mono", controller.clone());
        up.configure(Config {
            profile: profile.clone(),
            act: Some(ActConfig {
                level: monocode_core::mono::browser::BrowserLevel::ReadOnly,
                rules: Default::default(),
                store: None,
                mono_label: "Live test".into(),
                profile: None,
                approval_timeout: Duration::from_secs(10),
                queue: queue.clone(),
            }),
            output_dir: Some(std::env::temp_dir()),
            ..Config::default()
        });
        let _resume = Resume;
        let user_tabs = tab_ids(&controller);
        eprintln!("[live] the user's tabs before: {}", user_tabs.len());

        // (a) Ardia quit while idle: the next browser call starts it again and succeeds.
        MacPlatform.quit().unwrap();
        let t = Instant::now();
        while running().is_some() && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(300));
        }
        eprintln!("[live] (a) Ardia quit: {}", running().is_none());
        let t = Instant::now();
        let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
        eprintln!(
            "[live] (a) browser_open after quit: error={error} in {:?}, health={:?}: {text}",
            t.elapsed(),
            controller.health()
        );
        assert!(!error);

        // (b) Ardia hung (SIGSTOP): the ping finds it, zptah force-quits and restarts it.
        signal("-STOP");
        // Past the ping interval, as after a quiet moment.
        std::thread::sleep(Duration::from_secs(31));
        let t = Instant::now();
        let (error, text) = call(&up, "browser_open", json!({"url": "https://example.org"}));
        eprintln!(
            "[live] (b) browser_open on a stopped Ardia: error={error} in {:?}, health={:?}: {text}",
            t.elapsed(),
            controller.health()
        );
        assert!(!error);
        // A second hang right after the restart (inside the cooldown): Ardia counts as down and
        // the user is told. A slow command makes the next call ping at once.
        signal("-STOP");
        controller.note_slow();
        let t = Instant::now();
        let (error, text) = call(&up, "browser_open", json!({"url": "https://example.net"}));
        let notices = controller.take_notices();
        eprintln!(
            "[live] (b) second hang: error={error} in {:?}, health down={}, notices={notices:?}: {text}",
            t.elapsed(),
            controller.health().is_down()
        );
        assert!(error && controller.health().is_down() && notices.len() == 1);
        signal("-CONT");
        controller.ensure_live(&profile).unwrap();
        eprintln!("[live] (b) after SIGCONT: health={:?}", controller.health());
        assert_eq!(controller.health(), Health::Up);

        // (c) Tabs: a test conversation opens several, ending it closes only those.
        // The user's tabs: every tab but the ones zptah opened for its sessions.
        let ours: Vec<String> = controller
            .sessions()
            .iter()
            .flat_map(|session| controller.session_tabs(session))
            .collect();
        let before: Vec<String> = tab_ids(&controller)
            .into_iter()
            .filter(|t| !ours.contains(t))
            .collect();
        for n in 0..3 {
            let (error, text) = call(
                &up,
                "browser_open",
                json!({"url": format!("https://example.com/?zptah-live={n}")}),
            );
            assert!(!error, "{text}");
        }
        let during = tab_ids(&controller);
        up.end_conversation(0);
        let after = tab_ids(&controller);
        let opened: Vec<_> = during.iter().filter(|t| !before.contains(t)).collect();
        let closed_ok = opened.iter().all(|t| !after.contains(t));
        let kept_user = before.iter().all(|t| after.contains(t));
        eprintln!(
            "[live] (c) tabs before={} during={} after={} opened_by_test={} all_closed={closed_ok} users_kept={kept_user}",
            before.len(),
            during.len(),
            after.len(),
            opened.len()
        );
        assert!(closed_ok && kept_user);
        up.end_conversation(0);
        // Test pages an earlier, interrupted run of this test left open (example.com/.org/.net
        // only: never another page of the user's).
        let windows = controller
            .cli()
            .call("windows", &json!({}))
            .unwrap_or(Value::Null);
        let strays: Vec<String> = windows
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|w| w["tabs"].as_array().cloned().unwrap_or_default())
            .filter(|t| {
                let url = t["url"].as_str().unwrap_or("");
                [
                    "https://example.com/",
                    "https://example.org/",
                    "https://example.net/",
                ]
                .iter()
                .any(|p| url.starts_with(p))
            })
            .filter_map(|t| t["id"].as_str().map(str::to_owned))
            .collect();
        for id in &strays {
            let _ = controller.cli().tabs_close(id);
        }
        eprintln!("[live] closed {} leftover test tabs", strays.len());
        let final_tabs = tab_ids(&controller);
        eprintln!(
            "[live] the user's tabs at the end: {} (before: {}); Ardia running: {}",
            final_tabs.len(),
            user_tabs.len(),
            running().is_some()
        );
    }
}
