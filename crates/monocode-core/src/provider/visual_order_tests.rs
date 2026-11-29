//! A visual is shown after the text the provider wrote before publishing it, and a turn
//! ends on the frame that completes it.
use super::*;
use crate::visual_bridge::Server;
use std::os::unix::fs::PermissionsExt;

/// One session per test: they run side by side in one process.
const ORDERED: i64 = 4_547_601;
const COMPLETED: i64 = 4_547_602;

/// A Codex app-server that writes `Before.`, publishes a visual, waits for the reply,
/// writes `After.` and completes the turn, then (if `trailer`) writes frames that belong
/// to whoever uses the process next.
fn script(trailer: bool) -> String {
    format!(
        r#"#!/usr/bin/env python3
import json, os, socket, sys
def send(value):
    print(json.dumps(value), flush=True)
for line in sys.stdin:
    value = json.loads(line)
    if value.get('id') == 1:
        send({{'id': 1, 'result': {{}}}})
    elif value.get('id') == 2:
        send({{'id': 2, 'result': {{'thread': {{'id': 'order-thread'}}}}}})
    elif value.get('id') == 3:
        hold = os.environ.get('MONOCODE_TEST_HOLD_READER')
        if hold:
            # From here the run loop's reader leaves the pipe alone until the test frees it.
            open(hold, 'w').close()
        send({{'method': 'item/agentMessage/delta', 'params': {{'itemId': 'a', 'delta': 'Before.'}}}})
        address, port = os.environ['MONOCODE_VISUAL_ENDPOINT'].rsplit(':', 1)
        with socket.create_connection((address, int(port)), timeout=10) as connection:
            connection.settimeout(10)
            request = {{
                'session': int(os.environ['MONOCODE_VISUAL_SESSION']),
                'token': os.environ['MONOCODE_VISUAL_TOKEN'],
                'request_id': 'order-' + str(os.getpid()),
                'document': {{'id': 'order', 'title': 'Order', 'source': 'return () => visual.text("x");'}},
            }}
            connection.sendall((json.dumps(request) + '\n').encode())
            response = json.loads(connection.makefile('rb').readline())
            assert response['ok'] is True, response
        send({{'method': 'item/agentMessage/delta', 'params': {{'itemId': 'b', 'delta': 'After.'}}}})
        send({{'method': 'turn/completed', 'params': {{'turn': {{'status': 'completed'}}}}}})
        if {trailer}:
            send({{'id': 'late', 'method': 'item/commandExecution/requestApproval', 'params': {{'command': 'ls', 'itemId': 'c'}}}})
            sys.stdout.write('{{ not json\n'); sys.stdout.flush()
        break
"#,
        trailer = if trailer { "True" } else { "False" }
    )
}

struct Run {
    log: Vec<String>,
    result: Result<(), String>,
}

/// Runs one turn of the fake provider. `hold` keeps the reader off the pipe until
/// four emits have happened with the publication already queued; the provider
/// takes the reader off the pipe right before it writes its text. The stall
/// bound that would release a publication is raised far beyond the test, so the
/// outcome cannot depend on how long those emits take.
fn turn(session: i64, trailer: bool, hold: bool) -> Run {
    RELEASE_AFTER_OVERRIDE.with(|cell| cell.set(Some(Duration::from_secs(3600))));
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("provider");
    std::fs::write(&binary, script(trailer)).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    let server = Server::start(session).unwrap();
    let hold_file = dir.path().join("hold");
    let mut settings = Settings::default();
    settings
        .environment
        .extend(server.environment(&std::env::current_exe().unwrap()));
    if hold {
        settings.environment.insert(
            intake::HOLD_READER.into(),
            hold_file.to_string_lossy().into_owned(),
        );
    }
    let request = Request {
        kind: Kind::Codex,
        binary,
        cwd: dir.path().into(),
        prompt: "hi".into(),
        provider_id: None,
        model: None,
        settings,
    };
    let mut log = Vec::new();
    let mut queued_emits = 0;
    let result = run(request, Arc::new(AtomicBool::new(false)), |events| {
        for event in events {
            match event {
                Event::Text(text) => log.push(format!("text:{text}")),
                Event::Approval(_) => log.push("approval".into()),
                _ => {}
            }
        }
        if hold && hold_file.exists() && server.published() > 0 {
            queued_emits += 1;
            if queued_emits == 4 {
                std::fs::remove_file(&hold_file).unwrap();
            }
        }
        for publication in server.drain() {
            log.push(format!("visual:{}", publication.document.id));
            let _ = publication.reply.send(Ok(json!({"saved": true})));
        }
        Ok(())
    });
    RELEASE_AFTER_OVERRIDE.with(|cell| cell.set(None));
    Run { log, result }
}

#[test]
fn a_visual_published_while_text_before_it_is_unread_waits_for_that_text() {
    // The reader cannot touch the pipe until the run loop has gone through four
    // emits with the publication queued, so "Before." is provably still in the
    // pipe when a heartbeat could drain the visual.
    let run = turn(ORDERED, false, true);
    run.result.unwrap();
    let text = |value: &str| format!("text:{value}");
    assert_eq!(
        run.log,
        [text("Before."), "visual:order".into(), text("After.")]
    );
}

#[test]
fn the_turn_ends_on_the_frame_that_completes_it() {
    // Frames written after `turn/completed` belong to the parked process. This turn
    // neither raises a card for them nor fails on them.
    let run = turn(COMPLETED, true, false);
    run.result.unwrap();
    assert!(!run.log.contains(&"approval".to_owned()), "{:?}", run.log);
    assert_eq!(run.log.last().map(String::as_str), Some("text:After."));
}
