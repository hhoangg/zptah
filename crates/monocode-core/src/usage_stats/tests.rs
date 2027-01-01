use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
};

/// Accepts requests on a loopback port, answers each with `status` and hands over the body.
fn server(status: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (send, received) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = send.send(serve(stream, status));
        }
    });
    (url, received)
}

fn serve(mut stream: TcpStream, status: &str) -> String {
    let mut data = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let read = stream.read(&mut chunk).unwrap();
        data.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&data);
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if body.len() >= length {
                let request = format!("{}\n{}", head.lines().next().unwrap(), body);
                let reply =
                    format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                stream.write_all(reply.as_bytes()).unwrap();
                return request;
            }
        }
        assert!(read > 0, "the request ended early");
    }
}

fn recorder(dir: &tempfile::TempDir, host: &str) -> Recorder {
    Recorder::open(dir.path().join(FILE), Ok(Config::for_test(host)))
}

fn agreed(dir: &tempfile::TempDir, host: &str) -> Recorder {
    let mut recorder = recorder(dir, host);
    recorder.set_agreed(true);
    recorder
}

fn body(request: &str) -> Value {
    serde_json::from_str(request.split_once('\n').unwrap().1).unwrap()
}

#[test]
fn nothing_is_counted_or_sent_until_the_user_agrees() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = recorder(&dir, "http://127.0.0.1:9");
    assert!(recorder.should_ask());
    recorder.record(Actor::Person, Event::AppOpened, 100);
    assert!(recorder.preview().is_none());
    assert!(recorder.take_due(101).is_none());
    assert!(!dir.path().join(FILE).exists());
}

#[test]
fn a_build_without_a_key_a_dev_build_and_do_not_track_are_inactive() {
    let resolve = |key, host, development, dnt| {
        Config::resolve(key, host, development, dnt, "1.0.0").map(|_| ())
    };
    let host = Some("https://eu.i.posthog.com");
    assert_eq!(resolve(None, host, false, false), Err(Inactive::NoKey));
    assert_eq!(resolve(Some(""), host, false, false), Err(Inactive::NoKey));
    assert_eq!(resolve(Some("k"), None, false, false), Err(Inactive::NoKey));
    assert_eq!(
        resolve(Some("k"), Some("http://plain.example"), false, false),
        Err(Inactive::NoKey)
    );
    assert_eq!(
        resolve(Some("k"), host, true, false),
        Err(Inactive::Development)
    );
    assert_eq!(
        resolve(Some("k"), host, false, true),
        Err(Inactive::DoNotTrack)
    );
    assert_eq!(resolve(Some("k"), host, false, false), Ok(()));
    // This test binary is itself a build that may never send.
    assert!(Config::from_build(true, "1.0.0").is_err());

    for (value, set) in [
        (None, false),
        (Some(""), false),
        (Some("0"), false),
        (Some("false"), false),
        (Some("1"), true),
        (Some("true"), true),
    ] {
        assert_eq!(do_not_track(value), set, "{value:?}");
    }
}

#[test]
fn an_inactive_build_never_asks_counts_or_writes() {
    for reason in [Inactive::NoKey, Inactive::Development, Inactive::DoNotTrack] {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = Recorder::open(dir.path().join(FILE), Err(reason));
        assert!(!recorder.should_ask());
        recorder.set_agreed(true);
        recorder.record(Actor::Person, Event::AppOpened, 100);
        assert!(!recorder.on() && recorder.take_due(101).is_none());
        assert!(!dir.path().join(FILE).exists(), "{reason:?}");
    }
}

#[test]
fn turning_it_off_deletes_the_counts_and_the_install_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = agreed(&dir, "http://127.0.0.1:9");
    recorder.record(Actor::Person, Event::MonoCreated, 100);
    let first = recorder.state.install_id.clone().unwrap();

    recorder.set_agreed(false);
    let file = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(
        !file.contains(&first) && !file.contains("mono_created"),
        "{file}"
    );
    recorder.record(Actor::Person, Event::MonoCreated, 100);
    assert!(recorder.take_due(101).is_none() && recorder.preview().is_none());
    assert!(!recorder.should_ask());

    recorder.set_agreed(true);
    assert_ne!(recorder.state.install_id.clone().unwrap(), first);
}

#[test]
fn do_not_track_deletes_what_was_counted_before() {
    let dir = tempfile::tempdir().unwrap();
    agreed(&dir, "http://127.0.0.1:9").record(Actor::Person, Event::MonoCreated, 100);
    let mut recorder = Recorder::open(dir.path().join(FILE), Err(Inactive::DoNotTrack));
    assert!(recorder.take_due(101).is_none());
    let file = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!file.contains("mono_created"), "{file}");
}

#[test]
fn days_are_counted_apart_and_only_finished_ones_are_sent() {
    let (host, received) = server("200 OK");
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = agreed(&dir, &host);
    for _ in 0..7 {
        recorder.record(Actor::Person, Event::MonoMessage, 100);
    }
    recorder.record(Actor::Mono, Event::MonoMessage, 100);
    recorder.record(Actor::Person, Event::MonoMessage, 101);
    recorder.record(Actor::Person, Event::MonoMessage, 102);
    for _ in 0..3 {
        recorder.record(
            Actor::Person,
            Event::FeatureOn {
                feature: Feature::Slack,
            },
            101,
        );
    }

    // The counts survive a restart.
    let mut recorder = Recorder::open(dir.path().join(FILE), Ok(Config::for_test(&host)));
    assert!(recorder.take_due(102).unwrap().send());
    let request = received.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(request.starts_with("POST /batch/ "), "{request}");
    let sent = body(&request);
    let got: Vec<_> = sent["batch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["event"].as_str().unwrap(),
                e["properties"]["actor"].as_str().unwrap(),
                e["properties"]["count"].as_str().unwrap(),
                e["timestamp"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("mono_message", "person", "6-20", "1970-04-11T12:00:00Z"),
            ("mono_message", "mono", "1", "1970-04-11T12:00:00Z"),
            ("mono_message", "person", "1", "1970-04-12T12:00:00Z"),
            ("feature_on", "person", "1", "1970-04-12T12:00:00Z"),
        ]
    );
    // Sent once; today's stays.
    assert!(recorder.take_due(102).is_none());
    assert_eq!(recorder.state.pending.len(), 1);
}

/// Every key that may leave the machine. A new one must be added here and to the docs.
const ENVELOPE: [&str; 4] = ["distinct_id", "event", "properties", "timestamp"];
const PROPERTIES: [&str; 17] = [
    "$geoip_disable",
    "$ip",
    "$process_person_profile",
    "action",
    "actor",
    "app_version",
    "arch",
    "command",
    "count",
    "feature",
    "harness",
    "kind",
    "os",
    "page",
    "place",
    "surface",
    "trigger",
];

#[test]
fn the_payload_holds_only_allowed_keys_and_no_person_or_address() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = agreed(&dir, "http://127.0.0.1:9");
    let events = [
        Event::AppOpened,
        Event::SessionStarted {
            harness: Harness::Claude,
            place: Place::Sandbox,
        },
        Event::MonoCreated,
        Event::MonoMessage,
        Event::HabitRun,
        Event::WorkflowRun {
            trigger: Trigger::Schedule,
        },
        Event::AppAction {
            action: Name::action("sessions.start").unwrap(),
        },
        Event::SlashCommand {
            command: Name::command("compact").unwrap(),
        },
        Event::SettingsOpened {
            page: Name::page("privacy").unwrap(),
        },
        Event::TerminalOpened,
        Event::GitAction {
            kind: GitKind::PullRequest,
        },
        Event::FeatureOn {
            feature: Feature::Phone,
        },
        Event::UpdateInstalled,
    ];
    let day = today() - 1;
    for event in events {
        recorder.record(Actor::Person, event, day);
    }
    let preview: Value = serde_json::from_str(&recorder.preview().unwrap()).unwrap();
    let batch = preview["batch"].as_array().unwrap();
    assert_eq!(batch.len(), events.len());
    assert_eq!(
        preview.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["api_key", "batch"]
    );
    let id = recorder.state.install_id.clone().unwrap();
    for entry in batch {
        for key in entry.as_object().unwrap().keys() {
            assert!(ENVELOPE.contains(&key.as_str()), "{key}");
        }
        assert_eq!(entry["distinct_id"], id.as_str());
        let properties = entry["properties"].as_object().unwrap();
        for key in properties.keys() {
            assert!(PROPERTIES.contains(&key.as_str()), "{key}");
        }
        assert_eq!(properties["$process_person_profile"], false);
        assert_eq!(properties["$geoip_disable"], true);
        assert!(properties["$ip"].is_null() && properties.contains_key("$ip"));
        assert_eq!(properties["surface"], "desktop");
    }
    // What the preview shows is what is posted.
    let posted = recorder.take_due(today()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&posted.body).unwrap(),
        preview
    );
}

#[test]
fn text_of_the_users_cannot_become_a_name() {
    assert_eq!(Name::action("browser_navigate"), None);
    assert_eq!(Name::action("vault.add"), None);
    assert_eq!(Name::command("my-private-skill"), None);
    assert_eq!(Name::page("/Users/someone"), None);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(
        &path,
        r#"{"consent":"agreed","install_id":"someone@example.com","pending":[
            {"day":100,"version":"1.0.0","actor":"person","event":"app_action","action":"/secret/path","count":1},
            {"day":100,"version":"private words","actor":"person","event":"mono_created","count":1},
            {"day":100,"version":"1.0.0","actor":"person","event":"app_opened","count":1}]}"#,
    )
    .unwrap();
    let mut recorder = Recorder::open(path, Ok(Config::for_test("http://127.0.0.1:9")));
    assert_eq!(recorder.state.pending.len(), 1);
    // The id that was not one is replaced, never sent.
    let batch = recorder.take_due(101).unwrap().body;
    assert!(
        !batch.contains("secret") && !batch.contains("example.com"),
        "{batch}"
    );
    assert!(!batch.contains("private words"), "{batch}");
    recorder.set_agreed(true);
    assert!(uuid::Uuid::parse_str(recorder.state.install_id.as_deref().unwrap()).is_ok());
}

#[test]
fn every_counted_action_is_one_the_app_has() {
    for action in ACTIONS {
        let error = crate::mono::api::validate(action, &json!({})).err();
        assert!(
            !error.is_some_and(|e| e.starts_with("Unknown app action")),
            "{action}"
        );
    }
}

#[test]
fn a_failed_send_drops_the_batch() {
    let (refusing, received) = server("500 Internal Server Error");
    // Nothing listens here once the listener is dropped.
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    for host in [refusing, closed] {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = agreed(&dir, &host);
        recorder.record(Actor::Person, Event::AppOpened, 100);
        assert!(!recorder.take_due(101).unwrap().send());
        assert!(recorder.take_due(101).is_none() && recorder.state.pending.is_empty());
    }
    assert!(received.recv_timeout(Duration::from_secs(10)).is_ok());
}

#[test]
fn the_queue_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = agreed(&dir, "http://127.0.0.1:9");
    let mut events = ACTIONS.iter().map(|action| Event::AppAction {
        action: Name::action(action).unwrap(),
    });
    assert!(ACTIONS.len() > MAX_PER_DAY);
    for event in events.by_ref() {
        recorder.record(Actor::Mono, event, 100);
    }
    assert_eq!(recorder.state.pending.len(), MAX_PER_DAY);
    for day in 101..200 {
        recorder.record(Actor::Person, Event::AppOpened, day);
    }
    assert_eq!(recorder.state.pending.len(), MAX_DAYS as usize);
    // Counts too old to send are dropped, not sent.
    assert!(recorder.take_due(500).is_none());
    assert!(recorder.state.pending.is_empty());
}

#[test]
fn the_worker_counts_and_sends_off_the_calling_thread() {
    let (host, received) = server("200 OK");
    let dir = tempfile::tempdir().unwrap();
    let recorder = Arc::new(Mutex::new(agreed(&dir, &host)));
    let (queue, events) = mpsc::sync_channel(4);
    let generation = Arc::new(AtomicU64::new(1));
    // The first was queued before an opt-out and is dropped.
    queue
        .send((0, Actor::Person, Event::MonoCreated, today() - 1))
        .unwrap();
    queue
        .send((1, Actor::Person, Event::AppOpened, today() - 1))
        .unwrap();
    let running = recorder.clone();
    let thread =
        std::thread::spawn(move || worker(running, generation, events, Duration::from_millis(50)));
    let request = received.recv_timeout(Duration::from_secs(10)).unwrap();
    let batch = body(&request)["batch"].as_array().unwrap().clone();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0]["event"], "app_opened");
    drop(queue);
    thread.join().unwrap();
}

#[test]
fn a_run_after_do_not_track_sends_under_a_new_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let first = agreed(&dir, "http://127.0.0.1:9").state.install_id.unwrap();
    Recorder::open(path.clone(), Err(Inactive::DoNotTrack));
    let mut recorder = Recorder::open(path, Ok(Config::for_test("http://127.0.0.1:9")));
    assert!(recorder.on());
    recorder.record(Actor::Person, Event::AppOpened, 100);
    let id = recorder.state.install_id.clone().unwrap();
    assert!(id != first && uuid::Uuid::parse_str(&id).is_ok());
    assert!(recorder.take_due(101).unwrap().body.contains(&id));
}

#[test]
fn a_second_running_app_obeys_the_opt_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut one = agreed(&dir, "http://127.0.0.1:9");
    let mut two = recorder(&dir, "http://127.0.0.1:9");
    two.record(Actor::Person, Event::MonoCreated, 100);
    one.set_agreed(false);
    two.record(Actor::Person, Event::MonoCreated, 100);
    assert!(two.take_due(101).is_none() && !two.on());
    let file = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(
        !file.contains("mono_created") && !file.contains("install_id"),
        "{file}"
    );
}

#[test]
fn a_choice_to_stop_that_cannot_be_written_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = agreed(&dir, "http://127.0.0.1:9");
    // A folder where the new file goes makes the write fail on every system.
    std::fs::create_dir(dir.path().join(FILE).with_extension("json.tmp")).unwrap();
    assert!(recorder.set_agreed(false));
    assert!(!dir.path().join(FILE).exists());
}
