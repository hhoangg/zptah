//! The Socket Mode listener: one thread, alive while the app runs, that keeps a WebSocket to Slack
//! open (reconnecting with backoff), acknowledges every envelope, and routes messages in watched
//! threads into the persisted pending queue, telling the app which owner has something new.
use super::events::{self, Kind};
use super::watch::{Owner, Shared};
use crate::mono::vault::Vault;
use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

/// The first and the longest wait between reconnects.
pub const BACKOFF_START: Duration = Duration::from_secs(1);
pub const BACKOFF_MAX: Duration = Duration::from_secs(120);
/// How often the read loop wakes to check for a stop or a disabled switch.
const TICK: Duration = Duration::from_secs(2);
const OWNER_RETRY_START: Duration = Duration::from_secs(10);
const OWNER_RETRY_MAX: Duration = Duration::from_secs(300);

/// What the listener tells the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The connection state changed.
    Status(Status),
    /// A message for this owner was queued.
    Routed(Owner),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Stopped,
    Disabled,
    Connecting,
    Connected,
    /// Waiting before the next attempt, with why the last one failed.
    Retrying(String),
}

impl Status {
    pub fn label(&self) -> String {
        match self {
            Status::Stopped => "Stopped".into(),
            Status::Disabled => "Off".into(),
            Status::Connecting => "Connecting…".into(),
            Status::Connected => "Connected".into(),
            Status::Retrying(why) => format!("Reconnecting: {why}"),
        }
    }
}

/// The state of the listener running in this process (Settings shows it).
pub fn current_status() -> Status {
    LAST.lock().map(|s| s.clone()).unwrap_or_default()
}

static LAST: Mutex<Status> = Mutex::new(Status::Stopped);

/// The next wait after a failure.
pub fn next_backoff(current: Duration) -> Duration {
    (current * 2).min(BACKOFF_MAX)
}

/// The running listener; dropping it stops the thread at its next tick.
pub struct Listener {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl Listener {
    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts the listener thread.
pub fn spawn(vault: Vault, shared: Shared, events: async_channel::Sender<Event>) -> Listener {
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(Status::Stopped));
    let (s, st) = (stop.clone(), status.clone());
    let spawned = std::thread::Builder::new()
        .name("slack-socket".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(run(vault, shared, events, s, st, Setup::default()));
        });
    if spawned.is_err() {
        *status.lock().unwrap_or_else(|e| e.into_inner()) =
            Status::Retrying("could not start the listener".into());
    }
    Listener { stop, status }
}

/// What tests set otherwise.
struct Setup {
    /// Where Slack's Web API is, if not at Slack.
    base: Option<String>,
    backoff: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            base: None,
            backoff: BACKOFF_START,
        }
    }
}

/// Which bot and app token there are, to see when one is added, changed or removed.
struct Tokens<'a> {
    vault: &'a Vault,
    seen: Result<Vec<Option<(String, i64)>>, String>,
}

impl<'a> Tokens<'a> {
    fn now(vault: &'a Vault) -> Self {
        Self {
            vault,
            seen: super::listener_stamp(vault),
        }
    }

    /// A vault that can not be read says nothing of a change.
    fn changed(&self) -> bool {
        super::listener_stamp(self.vault)
            .is_ok_and(|now| self.seen.as_ref().is_ok_and(|seen| *seen != now))
    }
}

async fn run(
    vault: Vault,
    shared: Shared,
    events: async_channel::Sender<Event>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    setup: Setup,
) {
    let set = |next: Status| {
        let mut current = status.lock().unwrap_or_else(|e| e.into_inner());
        if *current != next {
            *current = next.clone();
            if let Ok(mut last) = LAST.lock() {
                *last = next.clone();
            }
            let _ = events.try_send(Event::Status(next));
        }
    };
    let mut backoff = setup.backoff;
    while !stop.load(Ordering::SeqCst) {
        if !shared.snapshot().enabled {
            set(Status::Disabled);
            tokio::time::sleep(TICK).await;
            continue;
        }
        set(Status::Connecting);
        // Before they are read: one changed meanwhile is seen at the next tick.
        let tokens = Tokens::now(&vault);
        match session(&tokens, &shared, &events, &stop, &set, &setup.base).await {
            Ok(()) => backoff = setup.backoff,
            Err(why) => {
                set(Status::Retrying(super::redact(&why)));
                let mut waited = Duration::ZERO;
                let mut changed = tokens.changed();
                while !changed && waited < backoff && !stop.load(Ordering::SeqCst) {
                    tokio::time::sleep(TICK).await;
                    waited += TICK;
                    changed = tokens.changed();
                }
                // What failed with the old tokens says nothing of the new ones.
                backoff = if changed {
                    setup.backoff
                } else {
                    next_backoff(backoff)
                };
            }
        }
    }
    set(Status::Stopped);
}

/// When the owner's identity is read again after `auth.test` failed on the user token.
#[derive(Debug)]
struct OwnerRetry {
    next: Option<Instant>,
    delay: Duration,
}

impl Default for OwnerRetry {
    fn default() -> Self {
        Self {
            next: None,
            delay: OWNER_RETRY_START,
        }
    }
}

impl OwnerRetry {
    /// Records the result of a read: nothing is due after a success, a retry after a failure.
    fn note(&mut self, known: bool, at: Instant) {
        if known {
            *self = Self::default();
        } else {
            self.next = Some(at + self.delay);
            self.delay = (self.delay * 2).min(OWNER_RETRY_MAX);
        }
    }

    fn due(&self, at: Instant) -> bool {
        self.next.is_some_and(|next| at >= next)
    }
}

/// One connection, until Slack asks to reconnect or a token changes (`Ok`), or it fails (`Err`).
async fn session(
    tokens: &Tokens<'_>,
    shared: &Shared,
    events: &async_channel::Sender<Event>,
    stop: &AtomicBool,
    set: &impl Fn(Status),
    base: &Option<String>,
) -> Result<(), String> {
    let vault = tokens.vault;
    let base = base.clone();
    let client = move |token| match &base {
        Some(base) => super::api::Client::with_base(token, base.clone()),
        None => super::api::Client::new(token),
    };
    let (vault2, shared2) = (vault.clone(), shared.clone());
    // Blocking HTTP stays off the async loop.
    let url = tokio::task::spawn_blocking(move || {
        let identity = client(super::bot_token(&vault2)?).auth_test()?;
        shared2.update(|s| s.identity = Some(identity))?;
        // The stamp first: a token changed while the owner is being read is seen on the next tick.
        let stamp = super::owner_stamp(&vault2);
        let owner_known = super::refresh_owner(&vault2, &shared2).is_ok();
        let url = client(super::app_token(&vault2)?).connections_open()?;
        Ok::<_, String>((url, stamp, owner_known))
    })
    .await
    .map_err(|_| "the listener stopped".to_owned())??;
    let (url, mut owner_stamp, owner_known) = url;
    let mut owner_retry = OwnerRetry::default();
    owner_retry.note(owner_known || owner_stamp.is_none(), Instant::now());
    let (mut socket, _) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|e| format!("could not connect to Slack ({})", short(&e.to_string())))?;
    drop(url);
    loop {
        if stop.load(Ordering::SeqCst) || !shared.snapshot().enabled {
            let _ = socket.close(None).await;
            return Ok(());
        }
        // The connection belongs to the app of the old tokens.
        if tokens.changed() {
            let _ = socket.close(None).await;
            return Ok(());
        }
        // A changed or removed user token must not keep the old owner trusted until a reconnect.
        let now = super::owner_stamp(vault);
        // A token that is set but whose `auth.test` failed (Slack hiccup) is tried again with
        // backoff, so the owner's replies are not dropped until the next reconnect.
        let changed = now != owner_stamp;
        if changed || (now.is_some() && owner_retry.due(Instant::now())) {
            owner_stamp = now;
            let (vault2, shared2) = (vault.clone(), shared.clone());
            let known = tokio::task::spawn_blocking(move || {
                super::refresh_owner(&vault2, &shared2).is_ok()
            })
            .await
            .unwrap_or(false);
            if changed {
                owner_retry = OwnerRetry::default();
            }
            owner_retry.note(known || now.is_none(), Instant::now());
        }
        let frame = match tokio::time::timeout(TICK, socket.next()).await {
            Err(_) => continue,
            Ok(None) => return Err("Slack closed the connection".into()),
            Ok(Some(Err(e))) => return Err(format!("connection lost ({})", short(&e.to_string()))),
            Ok(Some(Ok(frame))) => frame,
        };
        let text = match frame {
            Message::Text(text) => text.as_str().to_owned(),
            Message::Close(_) => return Err("Slack closed the connection".into()),
            _ => continue,
        };
        let Some(envelope) = events::parse(&text) else {
            continue;
        };
        if let Some(ack) = envelope.ack() {
            socket
                .send(Message::text(ack))
                .await
                .map_err(|e| format!("could not acknowledge ({})", short(&e.to_string())))?;
        }
        if let Kind::Message(message) = &envelope.kind {
            super::setup::heard(message);
        }
        match envelope.kind {
            Kind::Hello => set(Status::Connected),
            Kind::Disconnect(_) => return Ok(()),
            Kind::Message(message) if super::browser_send::take_own(&message) => {
                // The owner's own browser send coming back: not a reply.
                let _ = shared.update(|s| {
                    s.mark_seen(message.key());
                });
            }
            Kind::Message(message) => {
                if let Ok(Some(owner)) = shared.update(|s| {
                    s.expire((crate::time::now_ms() / 1000) as i64);
                    s.route(message)
                }) {
                    let _ = events.try_send(Event::Routed(owner));
                }
            }
            Kind::Other => (),
        }
    }
}

/// An error text cut short, without any URL (the Socket Mode URL carries a ticket).
fn short(text: &str) -> String {
    let text: String = text
        .split_whitespace()
        .filter(|w| !w.contains("://"))
        .collect::<Vec<_>>()
        .join(" ");
    super::redact(&text.chars().take(120).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_owner_read_is_retried_with_backoff_until_it_works() {
        let t0 = Instant::now();
        let mut retry = OwnerRetry::default();
        assert!(!retry.due(t0), "nothing is due before a failure");
        retry.note(false, t0);
        assert!(!retry.due(t0 + Duration::from_secs(9)));
        assert!(retry.due(t0 + Duration::from_secs(10)));
        let t1 = t0 + Duration::from_secs(10);
        retry.note(false, t1);
        assert!(!retry.due(t1 + Duration::from_secs(19)));
        assert!(retry.due(t1 + Duration::from_secs(20)));
        for _ in 0..20 {
            retry.note(false, t1);
        }
        assert!(retry.due(t1 + OWNER_RETRY_MAX));
        assert!(!retry.due(t1 + OWNER_RETRY_MAX - Duration::from_secs(1)));
        retry.note(true, t1);
        assert!(!retry.due(t1 + Duration::from_secs(3600)));
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let mut wait = BACKOFF_START;
        let mut seen = vec![wait];
        for _ in 0..10 {
            wait = next_backoff(wait);
            seen.push(wait);
        }
        assert_eq!(seen[1], Duration::from_secs(2));
        assert_eq!(seen[6], Duration::from_secs(64));
        assert_eq!(*seen.last().unwrap(), BACKOFF_MAX);
    }

    #[test]
    fn errors_drop_urls_and_tokens() {
        let fake = concat!("xa", "pp-", "1-FAKE");
        let text = format!("failed wss://wss-primary.slack.com/link/?ticket=abc with {fake}");
        assert_eq!(short(&text), "failed with [slack token]");
    }

    fn save(vault: &Vault, entry: &str, prefix: &str, value: &str) {
        let token = crate::git_credentials::Secret::new(format!("{prefix}{value}"));
        super::super::oauth::save_token(vault, entry, prefix, token).unwrap();
    }

    /// Socket Mode on a local port: says hello to each connection, and tells of each that opens
    /// (`true`) and ends (`false`).
    fn socket_server() -> (String, std::sync::mpsc::Receiver<bool>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                while let Ok((stream, _)) = listener.accept().await {
                    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                    let _ = socket.send(Message::text(r#"{"type":"hello"}"#)).await;
                    if tx.send(true).is_err() {
                        return;
                    }
                    while let Some(Ok(_)) = socket.next().await {}
                    let _ = tx.send(false);
                }
            });
        });
        (url, rx)
    }

    /// A running listener whose Slack is local. Its first wait after a failure is the longest.
    fn listen(vault: &Vault, dir: &std::path::Path) -> (Listener, std::sync::mpsc::Receiver<bool>) {
        let (url, connections) = socket_server();
        let (base, _) = super::super::test_server::serve(vec![
            (
                "auth.test",
                serde_json::json!({"ok": true, "user_id": "UBOT", "bot_id": "BBOT"}),
            ),
            (
                "apps.connections.open",
                serde_json::json!({"ok": true, "url": url}),
            ),
        ]);
        let shared = Shared::open(super::super::watch::path_in(dir));
        let (events, _) = async_channel::unbounded();
        let (stop, status) = (Arc::default(), Arc::default());
        let listener = Listener {
            stop: Arc::clone(&stop),
            status: Arc::clone(&status),
        };
        let vault = vault.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let setup = Setup {
                base: Some(base),
                backoff: BACKOFF_MAX,
            };
            runtime.block_on(run(vault, shared, events, stop, status, setup));
        });
        (listener, connections)
    }

    /// Well under the longest wait, and under what the test message of the setup waits.
    const SOON: Duration = Duration::from_secs(9);

    #[test]
    fn a_changed_bot_or_app_token_reconnects_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().join("native.db"));
        save(&vault, super::super::BOT_TOKEN_ENTRY, "xoxb-", "FAKE-1");
        save(&vault, super::super::APP_TOKEN_ENTRY, "xapp-", "FAKE-1");
        let (_listener, connections) = listen(&vault, dir.path());
        assert_eq!(connections.recv_timeout(SOON), Ok(true));
        for (entry, prefix) in [
            (super::super::APP_TOKEN_ENTRY, "xapp-"),
            (super::super::BOT_TOKEN_ENTRY, "xoxb-"),
        ] {
            save(&vault, entry, prefix, "FAKE-2");
            assert_eq!(connections.recv_timeout(SOON), Ok(false), "{entry}");
            assert_eq!(connections.recv_timeout(SOON), Ok(true), "{entry}");
        }
        // Nothing changed: it stays.
        assert!(connections.recv_timeout(TICK * 2).is_err());
    }

    #[test]
    fn a_new_token_ends_the_wait_after_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().join("native.db"));
        let (listener, connections) = listen(&vault, dir.path());
        let started = Instant::now();
        while !matches!(listener.status(), Status::Retrying(_)) {
            assert!(started.elapsed() < SOON, "{:?}", listener.status());
            std::thread::sleep(Duration::from_millis(20));
        }
        save(&vault, super::super::BOT_TOKEN_ENTRY, "xoxb-", "FAKE-1");
        save(&vault, super::super::APP_TOKEN_ENTRY, "xapp-", "FAKE-1");
        // The first look may see only the bot token.
        assert_eq!(connections.recv_timeout(SOON), Ok(true));
    }

    #[test]
    fn a_listener_without_tokens_retries_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().join("native.db"));
        let shared = Shared::open(super::super::watch::path_in(dir.path()));
        let (tx, rx) = async_channel::unbounded();
        let listener = spawn(vault, shared, tx);
        let mut statuses = Vec::new();
        while let Ok(Event::Status(status)) = rx.recv_blocking() {
            let retrying = matches!(status, Status::Retrying(_));
            statuses.push(status);
            if retrying {
                break;
            }
        }
        assert_eq!(statuses[0], Status::Connecting);
        let Status::Retrying(why) = statuses.last().unwrap() else {
            panic!("{statuses:?}")
        };
        assert!(why.contains("slack-bot-token"), "{why}");
        drop(listener);
    }
}
