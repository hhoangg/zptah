//! The Slack app's first two steps, done for the owner: creating the app from a manifest and
//! getting its tokens when the owner clicks Allow.
//!
//! - The **configuration token** the owner pastes is used for one call and dropped. It is never
//!   stored, logged or shown.
//! - The app's **client secret** stays in memory ([`NewApp`]) until the code of one Allow was traded
//!   for the tokens; it is never saved.
//! - Slack sends the browser back to `http://localhost:<PORT>` with a one-time code. Only an address
//!   carrying the random `state` of this Allow is accepted, so a page the owner happens to have
//!   open can not finish it with a code of its own.
use super::api::{self, Client};
use super::{watch::Shared, APP_TOKEN_ENTRY, BOT_TOKEN_ENTRY};
use crate::git_credentials::Secret;
use crate::mono::vault::{EntryChange, NewEntry, Vault};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The port Slack sends the browser back to. It is written in the app's manifest, so it is fixed.
const PORT: u16 = 47_823;
const PATH: &str = "/slack";
/// How long the owner has to click Allow.
pub const ALLOW_WAIT: Duration = Duration::from_secs(5 * 60);
/// The page that makes a configuration token, and the list of the owner's apps.
pub const APPS_PAGE: &str = "https://api.slack.com/apps";
const AUTHORIZE: &str = "https://slack.com/oauth/v2/authorize";

/// What the bot may do. The last three are for making a channel and inviting Dot to it.
pub const BOT_SCOPES: [&str; 11] = [
    "chat:write",
    "channels:history",
    "groups:history",
    "im:history",
    "im:write",
    "users:read",
    "app_mentions:read",
    "channels:read",
    "channels:manage",
    "groups:write",
    "groups:read",
];
/// Without these a channel can not be made or filled from zptah; everything else works.
const CHANNEL_SCOPES: [&str; 3] = ["channels:manage", "groups:write", "groups:read"];

fn redirect(port: u16) -> String {
    format!("http://localhost:{port}{PATH}")
}

/// The app's manifest, as Slack takes it.
pub fn manifest() -> Value {
    json!({
        "display_information": {
            "name": "zptah",
            "description": "Lets your zptah Monos and agent sessions talk in Slack.",
        },
        "features": {
            "bot_user": {"display_name": "zptah", "always_online": true},
            "app_home": {"messages_tab_enabled": true, "messages_tab_read_only_enabled": false},
        },
        "oauth_config": {
            "redirect_urls": [redirect(PORT)],
            "scopes": {"bot": BOT_SCOPES},
        },
        "settings": {
            "event_subscriptions": {
                "bot_events": ["message.channels", "message.groups", "message.im", "app_mention"],
            },
            "interactivity": {"is_enabled": false},
            "org_deploy_enabled": false,
            "socket_mode_enabled": true,
            "token_rotation_enabled": false,
        },
    })
}

/// Slack's "new app" page with the manifest filled in, for making it by hand.
pub fn by_hand_url() -> String {
    let mut url = url::Url::parse(APPS_PAGE).expect("a fixed address");
    url.query_pairs_mut()
        .append_pair("new_app", "1")
        .append_pair("manifest_json", &manifest().to_string());
    url.into()
}

/// The page of an app where it is installed and shows its bot token.
pub fn install_page(app_id: &str) -> String {
    if app_id.is_empty() {
        APPS_PAGE.into()
    } else {
        format!("{APPS_PAGE}/{app_id}/install-on-team")
    }
}

/// The scopes the bot token lacks: for everything, and only for making a channel.
pub fn missing_scopes(have: &[String]) -> (Vec<&'static str>, Vec<&'static str>) {
    BOT_SCOPES
        .into_iter()
        .filter(|scope| !have.iter().any(|h| h == scope))
        .partition(|scope| !CHANNEL_SCOPES.contains(scope))
}

/// An app that was just created and waits for Allow. Kept in memory only.
#[derive(Debug)]
pub struct NewApp {
    pub app_id: String,
    client_id: String,
    secret: Secret,
    /// Its app-level token, while the saved bot token is still another app's.
    app_token: Option<Secret>,
}

impl NewApp {
    /// Saves what was held back, once this app's bot token is saved.
    pub fn save_app_token(&self, vault: &Vault, shared: &Shared) -> Result<(), String> {
        let Some(token) = &self.app_token else {
            return Ok(());
        };
        let token = Secret::new(token.as_str().to_owned());
        save_token(vault, APP_TOKEN_ENTRY, "xapp-", token)?;
        shared.update(|s| s.app_id = self.app_id.clone())
    }
}

/// Saves a token under its vault entry. `prefix` is checked first; the error never holds the value.
pub fn save_token(vault: &Vault, entry: &str, prefix: &str, value: Secret) -> Result<(), String> {
    let value = Secret::new(value.as_str().trim().to_owned());
    if !value.as_str().starts_with(prefix) || value.as_str().contains(char::is_whitespace) {
        return Err(format!("That is not a {prefix} token."));
    }
    if vault.find(entry)?.is_some() {
        vault.update(
            entry,
            EntryChange {
                value: Some(value),
                ..EntryChange::default()
            },
        )?;
    } else {
        vault.add(NewEntry {
            name: entry.to_owned(),
            origin: String::new(),
            username: String::new(),
            note: "Added by the Slack setup".into(),
            value,
        })?;
    }
    Ok(())
}

/// Creates the Slack app with the pasted configuration token and saves its `xapp-` token.
pub fn create_app(
    vault: &Vault,
    shared: &Shared,
    config_token: Secret,
    base: Option<&str>,
) -> Result<NewApp, String> {
    let token = config_token.as_str().trim();
    // `xoxe.xoxp-…`; the refresh token next to it starts with `xoxe-`.
    if !token.starts_with("xoxe.") || token.contains(char::is_whitespace) {
        return Err("That is not a configuration token. Copy the Access Token (xoxe.xoxp-…) under \"Your App Configuration Tokens\".".into());
    }
    let token = Secret::new(token.to_owned());
    drop(config_token);
    let client = match base {
        Some(base) => Client::with_base(token, base),
        None => Client::new(token),
    };
    let made = client.create_app(&manifest()).map_err(|e| {
        super::redact(&e.replace(
            " Check the Slack tokens in the vault.",
            " The configuration token may have expired (it lives 12 hours): make a new one.",
        ))
    })?;
    drop(client);
    let text = |pointer: &str| {
        made.pointer(pointer)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let app_id = text("/app_id").ok_or("Slack did not name the new app.")?;
    // Saved with the app's first token, or when the rest is done by hand on its page.
    let remember = || shared.update(|s| s.app_id = app_id.clone());
    let app = (
        text("/credentials/client_id"),
        text("/credentials/client_secret"),
    );
    let (Some(client_id), Some(secret)) = app else {
        remember()?;
        return Err("Slack made the app but did not give its credentials. Install it by hand and paste the bot token.".into());
    };
    let secret = Secret::new(secret);
    let app_token = match text("/app_token").map(Secret::new) {
        // The listener and the bot must be one app: the working pair stays until Allow.
        Some(token) if vault.find(BOT_TOKEN_ENTRY)?.is_some() => Some(token),
        Some(token) => {
            save_token(vault, APP_TOKEN_ENTRY, "xapp-", token)?;
            remember()?;
            None
        }
        // The old one belongs to another app: a listener on it would hear nothing of this one.
        None => {
            remember()?;
            return Err("Slack made the app but did not give its app-level token. Under Basic Information > App-Level Tokens, make one with connections:write and paste it.".into());
        }
    };
    Ok(NewApp {
        app_id,
        client_id,
        secret,
        app_token,
    })
}

fn in_use(port: u16) -> String {
    format!("Port {port} on this computer is in use, so Slack could not answer zptah. Close the app that uses it, or install the app in Slack and paste its bot token.")
}

/// The longest one connection may take to say what it wants.
const REQUEST_WAIT: Duration = Duration::from_secs(3);

/// Waits for the owner's Allow.
pub struct Allow {
    listeners: Vec<TcpListener>,
    redirect: String,
    state: String,
    /// The page to open in the owner's browser.
    pub url: String,
}

impl Allow {
    /// Listens on this computer only. Fails when the port is taken (then the token is pasted).
    pub fn start(app: &NewApp) -> Result<Self, String> {
        Self::start_on(app, PORT)
    }

    fn start_on(app: &NewApp, port: u16) -> Result<Self, String> {
        let first = TcpListener::bind(("127.0.0.1", port)).map_err(|_| in_use(port))?;
        let port = first.local_addr().map_err(|e| e.to_string())?.port();
        let mut listeners = vec![first];
        // `localhost` may mean either address.
        match TcpListener::bind(("::1", port)) {
            Ok(second) => listeners.push(second),
            // Another app would get the browser's answer.
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return Err(in_use(port)),
            // No IPv6 here.
            Err(_) => {}
        }
        for listener in &listeners {
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        let state = format!("{:032x}", rand::random::<u128>());
        let redirect = redirect(port);
        let mut url = url::Url::parse(AUTHORIZE).expect("a fixed address");
        url.query_pairs_mut()
            .append_pair("client_id", &app.client_id)
            .append_pair("scope", &BOT_SCOPES.join(","))
            .append_pair("redirect_uri", &redirect)
            .append_pair("state", &state);
        Ok(Self {
            listeners,
            redirect,
            state,
            url: url.into(),
        })
    }

    /// The code Slack sent the browser back with. Blocks until then, the time is up or `stop`.
    fn code(&self, wait: Duration, stop: &AtomicBool) -> Result<Secret, String> {
        let until = Instant::now() + wait;
        loop {
            for listener in &self.listeners {
                let Ok((stream, _)) = listener.accept() else {
                    continue;
                };
                if let Some(result) = answer(stream, &self.state) {
                    return result;
                }
            }
            if stop.load(Ordering::SeqCst) {
                return Err("Stopped.".into());
            }
            if Instant::now() >= until {
                return Err("Nobody clicked Allow in Slack. Try again.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits for Allow, trades the code for the bot token and saves it. The caller
    /// drops `app`, and the client secret with it, once this worked.
    pub fn finish(
        self,
        app: &NewApp,
        vault: &Vault,
        shared: &Shared,
        stop: &AtomicBool,
        base: Option<&str>,
    ) -> Result<(), String> {
        let code = self.code(ALLOW_WAIT, stop)?;
        let got = api::oauth_access(
            base,
            &app.client_id,
            &app.secret,
            code.as_str(),
            &self.redirect,
        )?;
        if got["app_id"].as_str() != Some(app.app_id.as_str()) {
            return Err("Slack answered for another app, so nothing was saved.".into());
        }
        let token = got["access_token"]
            .as_str()
            .ok_or("Slack did not give a bot token.")?;
        save_token(
            vault,
            BOT_TOKEN_ENTRY,
            "xoxb-",
            Secret::new(token.to_owned()),
        )?;
        app.save_app_token(vault, shared)?;
        let installer = got.pointer("/authed_user/id").and_then(Value::as_str);
        shared.update(|s| {
            // Of the app before this one.
            s.identity = None;
            s.installer = installer.unwrap_or_default().to_owned();
        })
    }
}

/// Answers one request of the browser. `None`: it was not the end of this Allow.
fn answer(mut stream: TcpStream, state: &str) -> Option<Result<Secret, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut head = [0u8; 8192];
    let mut len = 0;
    let until = Instant::now() + REQUEST_WAIT;
    while len < head.len() && !head[..len].windows(2).any(|w| w == b"\r\n") {
        // For the whole request, not for each read.
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match stream.read(&mut head[len..]) {
            Ok(n) if n > 0 => len += n,
            _ => break,
        }
    }
    let line = String::from_utf8_lossy(&head[..len]).into_owned();
    let mut words = line.lines().next().unwrap_or_default().split(' ');
    let target = (words.next() == Some("GET"))
        .then(|| words.next())
        .flatten()
        .and_then(|target| url::Url::parse(&format!("http://localhost{target}")).ok())
        .filter(|url| url.path() == PATH);
    let get = |key: &str| {
        let url = target.as_ref()?;
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let ours = get("state").as_deref() == Some(state);
    let (status, text, result) = match (ours, get("code"), get("error")) {
        (true, Some(code), _) => (
            "200 OK",
            "zptah is connected to Slack. You can close this page.",
            Some(Ok(Secret::new(code))),
        ),
        (true, None, Some(_)) => (
            "200 OK",
            "Slack was not connected. You can close this page and try again in zptah.",
            Some(Err("Slack did not allow the app. Try again.".to_owned())),
        ),
        _ => ("404 Not Found", "Not found", None),
    };
    let page = format!("<!doctype html><meta charset=utf-8><title>zptah</title><p>{text}</p>");
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    result
}

#[cfg(test)]
mod tests;
