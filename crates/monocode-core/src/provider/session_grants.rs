//! What "Allow for this session" granted to Claude, kept for the app session so that the next
//! process of that session gets it back. zptah ends an idle process after a few minutes, and
//! Claude Code drops session rules with it.
//!
//! Memory only: nothing is written to disk and an app restart forgets everything. The grants go
//! to a new process over stdin and Claude Code matches them itself, so its deny and ask rules
//! still win.
use super::*;
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
};

#[derive(Default)]
struct Entry {
    /// Raised when the grants are dropped, so that no older process is reused or recorded from.
    generation: u64,
    grants: Option<Grants>,
}

struct Grants {
    cwd: PathBuf,
    access: AccessMode,
    allow: BTreeSet<String>,
    accept_edits: bool,
}

fn store() -> MutexGuard<'static, HashMap<i64, Entry>> {
    static STORE: OnceLock<Mutex<HashMap<i64, Entry>>> = OnceLock::new();
    STORE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl Entry {
    fn drop_grants(&mut self) {
        self.generation += 1;
        self.grants = None;
    }
}

/// The session was deleted or the user changed its access mode.
pub(super) fn forget(session: i64) {
    store().entry(session).or_default().drop_grants();
}

pub(super) fn generation(session: i64) -> u64 {
    store().get(&session).map_or(0, |entry| entry.generation)
}

/// One run's right to use and add to its session's grants.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scope {
    session: i64,
    generation: u64,
}

/// `None` for every run that neither records nor uses grants: another provider, a run no app
/// session owns, Mono and Chief chats, isolated and background runs, plan turns, and the access
/// modes that never ask or must not be widened. A run no person started may record the answer
/// someone gives on its card, but is not given the grants (`Settings::attended`).
pub(super) fn scope(request: &Request) -> Option<Scope> {
    let session = process::owner()?;
    let settings = &request.settings;
    if request.kind != Kind::Claude
        || settings.text_only
        || settings.isolate_mcp
        || settings.mono.is_some()
    {
        return None;
    }
    let mut store = store();
    let entry = store.entry(session).or_default();
    // Only a person's turn speaks for the session's access mode: the handoff recap and other
    // app runs force their own.
    if settings.attended
        && entry
            .grants
            .as_ref()
            .is_some_and(|grants| grants.access != settings.access)
    {
        entry.drop_grants();
    }
    let asks = matches!(
        settings.access,
        AccessMode::Supervised | AccessMode::AutoAcceptEdits | AccessMode::Auto
    );
    (asks && !settings.plan).then_some(Scope {
        session,
        generation: entry.generation,
    })
}

/// A permission rule as Claude Code writes it in its own settings: `Tool` or `Tool(content)`,
/// with backslashes and parentheses in the content escaped. `None` when there is content that
/// is not text: it must never become a rule for the whole tool.
fn rule(value: &Value) -> Option<String> {
    let tool = value["toolName"].as_str()?;
    let Some(content) = value.get("ruleContent") else {
        return Some(tool.to_owned());
    };
    let content = content.as_str().filter(|content| !content.is_empty())?;
    let content = content
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)");
    Some(format!("{tool}({content})"))
}

impl Scope {
    /// False once the grants were dropped after this run started.
    pub(super) fn current(&self) -> bool {
        store()
            .get(&self.session)
            .is_some_and(|entry| entry.generation == self.generation)
    }

    /// Records what was just sent to Claude: the output of `claude_permissions::session_updates`.
    pub(super) fn remember(&self, cwd: &Path, access: AccessMode, updates: &[Value]) {
        let mut store = store();
        let Some(entry) = store
            .get_mut(&self.session)
            .filter(|entry| entry.generation == self.generation)
        else {
            return;
        };
        if entry
            .grants
            .as_ref()
            .is_some_and(|grants| grants.cwd != cwd || grants.access != access)
        {
            entry.grants = None;
        }
        let grants = entry.grants.get_or_insert_with(|| Grants {
            cwd: cwd.into(),
            access,
            allow: BTreeSet::new(),
            accept_edits: false,
        });
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        for update in updates {
            match update["type"].as_str() {
                Some("addRules") => grants
                    .allow
                    .extend(list(&update["rules"]).iter().filter_map(rule)),
                Some("setMode") => grants.accept_edits |= update["mode"] == "acceptEdits",
                _ => {}
            }
        }
    }

    /// The control requests that give a new process its grants, sent after `initialize`.
    pub(super) fn frames(&self, cwd: &Path, access: AccessMode) -> Vec<Value> {
        let store = store();
        let Some(grants) = store
            .get(&self.session)
            .filter(|entry| entry.generation == self.generation)
            .and_then(|entry| entry.grants.as_ref())
            .filter(|grants| grants.cwd == cwd && grants.access == access)
        else {
            return Vec::new();
        };
        let request = |id: &str, request: Value| json!({"type":"control_request","request_id":id,"request":request});
        let mut frames = Vec::new();
        if !grants.allow.is_empty() {
            frames.push(request(
                "native-grants",
                json!({"subtype":"apply_flag_settings","settings":{"permissions":{
                    "allow": grants.allow,
                }}}),
            ));
        }
        // Only the asking mode is raised: `auto` already covers edits.
        if grants.accept_edits && access == AccessMode::Supervised {
            frames.push(request(
                "native-grant-mode",
                json!({"subtype":"set_permission_mode","mode":"acceptEdits"}),
            ));
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(cwd: &Path) -> Request {
        Request {
            kind: Kind::Claude,
            binary: "unused".into(),
            cwd: cwd.into(),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: crate::agent::Settings {
                attended: true,
                ..Default::default()
            },
        }
    }
    fn owned(session: i64, request: &Request) -> Option<Scope> {
        process::owned_by(session, || scope(request))
    }
    fn updates() -> Vec<Value> {
        vec![
            json!({"type":"addRules","behavior":"allow","destination":"session","rules":[
                {"toolName":"Bash","ruleContent":r"python3 -c 'print(1\n)'"},
                {"toolName":"mcp__server__tool"},
            ]}),
            json!({"type":"setMode","mode":"acceptEdits","destination":"session"}),
        ]
    }
    fn frames(session: i64, request: &Request) -> Vec<Value> {
        owned(session, request).map_or_else(Vec::new, |scope| {
            scope.frames(&request.cwd, request.settings.access)
        })
    }
    fn grant(session: i64, request: &Request) {
        owned(session, request).unwrap().remember(
            &request.cwd,
            request.settings.access,
            &updates(),
        );
    }

    #[test]
    fn a_later_run_of_the_session_gets_the_grants_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let request = request(dir.path());
        assert!(frames(9101, &request).is_empty());
        grant(9101, &request);
        let got = frames(9101, &request);
        assert_eq!(
            got[0]["request"],
            json!({"subtype":"apply_flag_settings","settings":{"permissions":{
                "allow":[r"Bash(python3 -c 'print\(1\\n\)')","mcp__server__tool"],
            }}})
        );
        assert_eq!(
            got[1]["request"],
            json!({"subtype":"set_permission_mode","mode":"acceptEdits"})
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn another_session_or_directory_gets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        grant(9102, &request(dir.path()));
        assert!(frames(9103, &request(dir.path())).is_empty());
        assert!(frames(9102, &request(other.path())).is_empty());
        assert!(!frames(9102, &request(dir.path())).is_empty());
    }

    #[test]
    fn deleting_or_changing_access_drops_the_grants_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let request = request(dir.path());
        grant(9104, &request);
        let before = owned(9104, &request).unwrap();
        forget(9104);
        assert!(!before.current());
        // An answer from the process that was running then is not recorded again.
        before.remember(&request.cwd, request.settings.access, &updates());
        assert!(frames(9104, &request).is_empty());

        grant(9104, &request);
        let mut changed = request.clone();
        changed.settings.access = AccessMode::ReadOnly;
        assert!(owned(9104, &changed).is_none());
        assert!(frames(9104, &request).is_empty());
    }

    #[test]
    fn deleting_the_session_in_the_store_drops_its_grants() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let request = request(dir.path());
        grant(9108, &request);
        let mut store = crate::store::Store::open(&data.path().join("native.db")).unwrap();
        store.delete(9108).unwrap();
        assert!(frames(9108, &request).is_empty());
    }

    #[test]
    fn restricted_runs_get_no_grants_and_keep_them_for_later() {
        let dir = tempfile::tempdir().unwrap();
        let request = request(dir.path());
        grant(9105, &request);
        for restrict in [
            (|r: &mut Request| r.settings.plan = true) as fn(&mut Request),
            |r| r.settings.text_only = true,
            |r| r.settings.isolate_mcp = true,
            |r| {
                r.settings.mono = Some(crate::agent::MonoContext {
                    mono: Default::default(),
                    root: "/monos".into(),
                    executable: "monocode".into(),
                    browser_database: None,
                    role: Default::default(),
                })
            },
            |r| r.kind = Kind::Codex,
        ] {
            let mut restricted = request.clone();
            restrict(&mut restricted);
            assert!(owned(9105, &restricted).is_none());
        }
        assert!(scope(&request).is_none(), "no app session owns this run");
        assert!(!frames(9105, &request).is_empty());
    }

    #[test]
    fn rule_content_that_is_not_text_never_widens_to_the_whole_tool() {
        for content in [json!(5), json!(null), json!(""), json!(["ls"])] {
            assert_eq!(
                rule(&json!({"toolName":"Bash","ruleContent":content})),
                None
            );
        }
        assert_eq!(rule(&json!({"toolName":"Bash"})).as_deref(), Some("Bash"));
    }

    #[cfg(unix)]
    const ASK: &str = "ask me";

    /// A fake Claude that logs its pid at start and every frame it reads. It asks for one
    /// shell command when the prompt says so.
    #[cfg(unix)]
    fn fake_claude(tools: &Path, log: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let binary = tools.join("claude");
        std::fs::write(
            &binary,
            format!(
                r#"#!/usr/bin/env python3
import json,os,sys
def note(s): open({log:?},'a').write(s)
def send(v): print(json.dumps(v),flush=True)
note('pid %d\n' % os.getpid())
for line in sys.stdin:
 note(line)
 v=json.loads(line)
 if v['type']=='control_request':
  send({{'type':'control_response','response':{{'subtype':'success','request_id':v['request_id']}}}})
 elif v['type']=='user' and 'ask me' in json.dumps(v['message']):
  send({{'type':'control_request','request_id':'p','request':{{'subtype':'can_use_tool','tool_name':'Bash','input':{{}},'permission_suggestions':[{{'type':'addRules','behavior':'allow','destination':'localSettings','rules':[{{'toolName':'Bash','ruleContent':'touch probe.txt'}}]}}]}}}})
 elif v['type'] in ('user','control_response'):
  send({{'type':'result','subtype':'success','num_turns':1}})
"#
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        binary
    }

    /// One turn of `session`, answering any card "for this session". Returns what the fake
    /// Claude logged during the turn.
    #[cfg(unix)]
    fn turn(session: i64, request: Request, log: &Path) -> String {
        let _ = std::fs::remove_file(log);
        let (controls, receive) = mpsc::channel();
        process::owned_by(session, || {
            run_with_controls(
                request,
                Arc::new(AtomicBool::new(false)),
                Some(receive),
                |events| {
                    for event in events {
                        if let Event::Approval(card) = event {
                            let _ = controls.send(Control {
                                id: card.id,
                                decision: Decision::Session,
                            });
                        }
                    }
                    Ok(())
                },
            )
        })
        .unwrap();
        std::fs::read_to_string(log).unwrap_or_default()
    }

    /// The whole path through `run_with_controls` with the process kept warm between turns.
    #[cfg(unix)]
    #[test]
    fn only_a_fitting_warm_process_is_reused() {
        // The idle limit and pool are process-wide: run in a process of its own.
        const CHILD: &str = "ZPTAH_SESSION_GRANT_WARM_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "provider::session_grants::tests::only_a_fitting_warm_process_is_reused",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            return;
        }
        crate::provider::configure_idle_agents(1);
        let dir = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let log = tools.path().join("stdin.log");
        let mut base = request(dir.path());
        base.binary = fake_claude(tools.path(), &log);
        base.provider_id = Some("11111111-2222-4333-8444-555555555555".into());
        let run = |session: i64, prompt: &str, attended: bool| {
            let mut request = base.clone();
            request.prompt = prompt.into();
            request.settings.attended = attended;
            turn(session, request, &log)
        };
        let started = |log: &str| log.contains("pid ");
        let given = |log: &str| log.contains("apply_flag_settings");

        let first = run(9106, ASK, true);
        assert!(started(&first) && !given(&first), "{first}");
        // The process that was answered serves the next typed turn.
        let typed = run(9106, "again", true);
        assert!(!started(&typed), "{typed}");
        // A turn no person started does not land on it, and is given nothing.
        let unattended = run(9106, "from slack", false);
        assert!(started(&unattended) && !given(&unattended), "{unattended}");
        // Its process stays usable for the next such turn.
        let unattended = run(9106, "scheduled", false);
        assert!(!started(&unattended), "{unattended}");
        // The next typed turn gets a process with the grants again, before its prompt.
        let back = run(9106, "typed", true);
        assert!(started(&back) && given(&back), "{back}");
        let at = |needle: &str| back.find(needle).unwrap_or_else(|| panic!("{back}"));
        assert!(at("Bash(touch probe.txt)") < at("\"type\":\"user\""));
        // A grant given on a process that started without the earlier ones does not make that
        // process fit for a typed turn: it lacks them.
        let _ = run(9106, "from slack", false);
        let answered = run(9106, ASK, false);
        assert!(!started(&answered) && !given(&answered), "{answered}");
        let typed = run(9106, "typed", true);
        assert!(started(&typed) && given(&typed), "{typed}");
        // Cleared grants: the waiting process that holds them is not reused.
        forget(9106);
        let cleared = run(9106, "typed", true);
        assert!(started(&cleared) && !given(&cleared), "{cleared}");
        // Another session starts with nothing.
        let other = run(9107, "typed", true);
        assert!(!given(&other), "{other}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        crate::provider::configure_idle_agents(0);
    }
}
