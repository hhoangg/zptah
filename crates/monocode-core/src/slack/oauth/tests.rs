use super::*;
use crate::slack::test_server::{serve, serve_with_bodies};
use crate::slack::watch::path_in;

const CONFIG: &str = concat!("xo", "xe.xo", "xp-FAKE-config");
const APP: &str = concat!("xa", "pp-1-FAKE");
const BOT: &str = concat!("xo", "xb-FAKE-bot");
const CLIENT_SECRET: &str = "fake-client-secret";

fn place() -> (tempfile::TempDir, Vault, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::at(dir.path().join("native.db"));
    let shared = Shared::open(path_in(dir.path()));
    (dir, vault, shared)
}

fn made() -> Value {
    json!({"ok": true, "app_id": "A1", "app_token": APP,
        "credentials": {"client_id": "1.2", "client_secret": CLIENT_SECRET}})
}

fn new_app() -> NewApp {
    NewApp {
        app_id: "A1".into(),
        client_id: "1.2".into(),
        secret: Secret::new(CLIENT_SECRET.into()),
        app_token: None,
    }
}

/// Every file zptah wrote, as text.
fn on_disk(dir: &std::path::Path) -> String {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| std::fs::read(e.unwrap().path()).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

#[test]
fn one_pasted_token_makes_the_app_and_is_not_kept() {
    let (dir, vault, shared) = place();
    let (base, asked, bodies) = serve_with_bodies(vec![("apps.manifest.create", made())]);
    let app = create_app(
        &vault,
        &shared,
        Secret::new(format!(" {CONFIG}\n")),
        Some(&base),
    )
    .unwrap();
    assert_eq!(*asked.lock().unwrap(), ["apps.manifest.create"]);
    let body = bodies.lock().unwrap()[0].clone();
    assert!(body.contains("generate_app_token") && body.contains("socket_mode_enabled"));
    assert_eq!(super::super::app_token(&vault).unwrap().as_str(), APP);
    assert_eq!(shared.snapshot().app_id, "A1");
    let disk = on_disk(dir.path());
    for secret in [CONFIG, CLIENT_SECRET, APP] {
        assert!(!disk.contains(secret), "a secret is on the disk in clear");
        assert!(!format!("{app:?}").contains(secret));
    }
    assert!(vault
        .list()
        .unwrap()
        .iter()
        .all(|e| e.name == APP_TOKEN_ENTRY));
}

#[test]
fn a_wrong_or_refused_token_is_said_without_showing_it() {
    let (_dir, vault, shared) = place();
    for wrong in [BOT, "", concat!("xo", "xe-1-FAKE-refresh"), "xoxe.a b"] {
        let err = create_app(
            &vault,
            &shared,
            Secret::new(wrong.into()),
            Some("http://127.0.0.1:9"),
        )
        .unwrap_err();
        assert!(err.contains("not a configuration token"), "{err}");
    }
    let (base, _) = serve(vec![(
        "apps.manifest.create",
        json!({"ok": false, "error": "invalid_auth"}),
    )]);
    let err = create_app(&vault, &shared, Secret::new(CONFIG.into()), Some(&base)).unwrap_err();
    assert!(err.contains("12 hours") && !err.contains("FAKE"), "{err}");
    assert!(vault.list().unwrap().is_empty());
}

fn get(port: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    out
}

fn part(url: &str, key: &str) -> String {
    let url = url::Url::parse(url).unwrap();
    let found = url.query_pairs().find(|(k, _)| k == key).unwrap();
    found.1.into_owned()
}

/// Runs an Allow against a fake Slack; `visit` is what the browser does with (port, state).
fn allow(
    access: Value,
    visit: impl FnOnce(&str, &str) + Send + 'static,
) -> (Result<(), String>, tempfile::TempDir, Vault, Shared, String) {
    let (dir, vault, shared) = place();
    let (base, _, bodies) = serve_with_bodies(vec![("oauth.v2.access", access)]);
    let app = new_app();
    let allow = Allow::start_on(&app, 0).unwrap();
    let (redirect, state) = (part(&allow.url, "redirect_uri"), part(&allow.url, "state"));
    let port = url::Url::parse(&redirect)
        .unwrap()
        .port()
        .unwrap()
        .to_string();
    let browser = std::thread::spawn(move || visit(&port, &state));
    let result = allow.finish(&app, &vault, &shared, &AtomicBool::new(false), Some(&base));
    browser.join().unwrap();
    let sent = bodies.lock().unwrap().join("\n");
    (result, dir, vault, shared, sent)
}

fn granted(app: &str) -> Value {
    json!({"ok": true, "app_id": app, "access_token": BOT, "authed_user": {"id": "UOWN"}})
}

#[test]
fn allow_saves_the_bot_token_and_who_clicked() {
    let (result, dir, vault, shared, sent) = allow(granted("A1"), |port, state| {
        // Anything else that reaches the port does not end the Allow.
        assert!(get(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/slack?code=evil&state=guess").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/slack?code=evil").starts_with("HTTP/1.1 404"));
        let page = get(port, &format!("/slack?code=good&state={state}"));
        assert!(page.contains("connected") && !page.contains("good"));
    });
    result.unwrap();
    assert!(sent.contains("code=good") && !sent.contains("evil"));
    assert!(!sent.contains(CLIENT_SECRET), "only in the Basic header");
    assert_eq!(super::super::bot_token(&vault).unwrap().as_str(), BOT);
    let state = shared.snapshot();
    assert_eq!(state.installer, "UOWN");
    assert_eq!(state.owner_user_id, "", "clicking Allow trusts nobody yet");
    let disk = on_disk(dir.path());
    assert!(!disk.contains(BOT) && !disk.contains(CLIENT_SECRET));
}

#[test]
fn a_refusal_or_another_app_saves_nothing() {
    let (result, _dir, vault, ..) = allow(granted("A1"), |port, state| {
        get(port, &format!("/slack?error=access_denied&state={state}"));
    });
    assert!(result.unwrap_err().contains("did not allow"));
    assert!(vault.list().unwrap().is_empty());
    let (result, _dir, vault, ..) = allow(granted("A2"), |port, state| {
        get(port, &format!("/slack?code=x&state={state}"));
    });
    assert!(result.unwrap_err().contains("another app"));
    assert!(vault.list().unwrap().is_empty());
}

#[test]
fn a_stopped_or_late_allow_ends() {
    let app = new_app();
    let allow = Allow::start_on(&app, 0).unwrap();
    let err = allow.code(ALLOW_WAIT, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(err, "Stopped.");
    let err = allow
        .code(Duration::ZERO, &AtomicBool::new(false))
        .unwrap_err();
    assert!(err.contains("Nobody clicked"), "{err}");
}

#[test]
fn a_pasted_token_replaces_the_saved_one_and_its_kind_is_checked() {
    let (_dir, vault, _) = place();
    let save =
        |value: &str| save_token(&vault, BOT_TOKEN_ENTRY, "xoxb-", Secret::new(value.into()));
    save(BOT).unwrap();
    let next = format!("{BOT}-2");
    save(&format!("  {next}\n")).unwrap();
    assert_eq!(super::super::bot_token(&vault).unwrap().as_str(), next);
    let err = save(APP).unwrap_err();
    assert!(err.contains("xoxb-") && !err.contains("FAKE"), "{err}");
    assert_eq!(vault.list().unwrap().len(), 1);
}

#[test]
fn the_manifest_asks_for_what_the_checks_need() {
    let (all, channel) = missing_scopes(&[]);
    assert_eq!(all.len() + channel.len(), BOT_SCOPES.len());
    let have: Vec<String> = all.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(missing_scopes(&have), (vec![], channel));
    assert!(by_hand_url().starts_with("https://api.slack.com/apps?new_app=1&manifest_json="));
    assert_eq!(
        manifest()["oauth_config"]["redirect_urls"][0],
        "http://localhost:47823/slack"
    );
}

#[test]
fn a_second_app_replaces_a_working_one_only_after_allow() {
    let (_dir, vault, shared) = place();
    const OLD: &str = concat!("xa", "pp-1-FAKE-old");
    save_token(&vault, APP_TOKEN_ENTRY, "xapp-", Secret::new(OLD.into())).unwrap();
    save_token(&vault, BOT_TOKEN_ENTRY, "xoxb-", Secret::new(BOT.into())).unwrap();
    let (base, _) = serve(vec![("apps.manifest.create", made())]);
    let app = create_app(&vault, &shared, Secret::new(CONFIG.into()), Some(&base)).unwrap();
    assert_eq!(super::super::app_token(&vault).unwrap().as_str(), OLD);
    assert!(!format!("{app:?}").contains(APP));
    assert_eq!(shared.snapshot().app_id, "");
    app.save_app_token(&vault, &shared).unwrap();
    assert_eq!(shared.snapshot().app_id, "A1");
    assert_eq!(super::super::app_token(&vault).unwrap().as_str(), APP);
}

#[test]
fn a_slow_client_does_not_hold_the_allow() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut slow = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let drip = std::thread::spawn(move || {
        for _ in 0..40 {
            if slow.write_all(b"G").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let started = Instant::now();
    assert!(answer(stream, "state").is_none());
    assert!(started.elapsed() < REQUEST_WAIT + Duration::from_secs(4));
    drip.join().unwrap();
}
