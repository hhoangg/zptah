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
    directories: BTreeSet<String>,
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

/// One run's right to use and add to its session's grants.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scope {
    session: i64,
    generation: u64,
}

/// `None` for every run that must not get grants: another provider, a run no app session owns,
/// Mono and Chief chats, isolated and background runs, plan turns, and the access modes that
/// never ask or must not be widened.
pub(super) fn scope(request: &Request) -> Option<Scope> {
    let session = process::owner()?;
    let settings = &request.settings;
    if request.kind != Kind::Claude
        || settings.text_only
        || settings.isolate_mcp
        || settings.mono.is_some()
        || settings.no_session_grants
    {
        return None;
    }
    let mut store = store();
    let entry = store.entry(session).or_default();
    if entry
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
/// with backslashes and parentheses in the content escaped.
fn rule(value: &Value) -> Option<String> {
    let tool = value["toolName"].as_str()?;
    Some(match value["ruleContent"].as_str() {
        Some(content) if !content.is_empty() => {
            let content = content
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            format!("{tool}({content})")
        }
        _ => tool.to_owned(),
    })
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
            .is_some_and(|grants| grants.cwd != cwd)
        {
            entry.grants = None;
        }
        let grants = entry.grants.get_or_insert_with(|| Grants {
            cwd: cwd.into(),
            access,
            allow: BTreeSet::new(),
            directories: BTreeSet::new(),
            accept_edits: false,
        });
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        for update in updates {
            match update["type"].as_str() {
                Some("addRules") => grants
                    .allow
                    .extend(list(&update["rules"]).iter().filter_map(rule)),
                Some("addDirectories") => grants.directories.extend(
                    list(&update["directories"])
                        .iter()
                        .filter_map(|d| d.as_str().map(str::to_owned)),
                ),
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
        if !grants.allow.is_empty() || !grants.directories.is_empty() {
            frames.push(request(
                "native-grants",
                json!({"subtype":"apply_flag_settings","settings":{"permissions":{
                    "allow": grants.allow,
                    "additionalDirectories": grants.directories,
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
            settings: Default::default(),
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
            json!({"type":"addDirectories","directories":["/shared"],"destination":"session"}),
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
                "additionalDirectories":["/shared"],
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
            |r| r.settings.no_session_grants = true,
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

    /// The whole path through `run_with_controls`: answer once, then start new processes.
    #[cfg(unix)]
    #[test]
    fn a_new_claude_process_of_the_session_is_given_the_grant() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let binary = tools.path().join("claude");
        let log = tools.path().join("stdin.log");
        std::fs::write(
            &binary,
            format!(
                r#"#!/usr/bin/env python3
import json,sys
def send(v): print(json.dumps(v),flush=True)
for line in sys.stdin:
 open({log:?},'a').write(line)
 v=json.loads(line)
 if v['type']=='control_request':
  send({{'type':'control_response','response':{{'subtype':'success','request_id':v['request_id']}}}})
 elif v['type']=='user':
  send({{'type':'control_request','request_id':'p','request':{{'subtype':'can_use_tool','tool_name':'Bash','input':{{}},'permission_suggestions':[{{'type':'addRules','behavior':'allow','destination':'localSettings','rules':[{{'toolName':'Bash','ruleContent':'touch probe.txt'}}]}}]}}}})
 elif v['type']=='control_response':
  send({{'type':'result','subtype':'success','num_turns':1}})
"#
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut request = request(dir.path());
        request.binary = binary;
        request.provider_id = Some("11111111-2222-4333-8444-555555555555".into());
        // A different model each time, so no turn can reuse a warm process.
        let turn = |session: i64, model: &str| {
            let _ = std::fs::remove_file(&log);
            let mut request = request.clone();
            request.model = Some(model.into());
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
            std::fs::read_to_string(&log).unwrap()
        };
        assert!(!turn(9106, "first").contains("apply_flag_settings"));
        let resumed = turn(9106, "second");
        let at = |needle: &str| resumed.find(needle).unwrap_or_else(|| panic!("{resumed}"));
        assert!(at("Bash(touch probe.txt)") < at("\"type\":\"user\""));
        assert!(!turn(9107, "third").contains("apply_flag_settings"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
