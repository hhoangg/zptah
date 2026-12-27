//! The desktop's blocking JSON client of the web server's pairing and
//! `/api/desktop/*` routes (architecture 6.4, 6.7 and 7.2).
//!
//! Every call is blocking with a 10 s timeout: callers run them on a worker
//! thread or on `spawn_blocking`, never on an async worker. The desktop token
//! is put in a `Zeroizing` header string and never appears in an error text,
//! a `Debug` output or a URL.
use super::relay::relay_url;
use super::PermissionRequest;
use crate::mobile::policy::Permission;
use crate::mobile::terminal::TicketCheck;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;
use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(10);
/// How long the desktop waits for the server to consume a selection ticket.
const TICKET_TIMEOUT: Duration = Duration::from_secs(5);

/// `POST /api/desktop/grants/:deviceId/selection-ticket`: whether the server
/// accepted the single-use ticket (200) and has now consumed it. Any other
/// answer, an invalid id or no answer in 5 s is `false`.
pub fn verify_selection_ticket(base: &str, token: &str, device_id: &str, ticket: &str) -> bool {
    let Ok(id) = path_id(device_id) else {
        return false;
    };
    let path = format!("/api/desktop/grants/{id}/selection-ticket");
    let body = json!({"ticket": ticket});
    matches!(
        call("POST", base, &path, Some(token), Some(&body), TICKET_TIMEOUT),
        Ok(answer) if answer.status == 200
    )
}

/// `POST /api/desktop/grants/:deviceId/terminal-ticket`: whether the server
/// accepted the single-use passkey ticket for opening a terminal in
/// `project_id` (200, `Accepted`) and has now consumed it. A 404 is `Rejected`;
/// any other answer, an invalid id or no answer in 5 s is `Unreachable`: the
/// terminal fails closed on all of them.
pub fn verify_terminal_ticket(
    base: &str,
    token: &str,
    device_id: &str,
    ticket: &str,
    project_id: &str,
) -> TicketCheck {
    let Ok(id) = path_id(device_id) else {
        return TicketCheck::NoIdentity;
    };
    let path = format!("/api/desktop/grants/{id}/terminal-ticket");
    let body = json!({"ticket": ticket, "projectId": project_id});
    match call(
        "POST",
        base,
        &path,
        Some(token),
        Some(&body),
        TICKET_TIMEOUT,
    ) {
        Ok(answer) if answer.status == 200 => TicketCheck::Accepted,
        Ok(answer) if answer.status == 404 => TicketCheck::Rejected,
        _ => TicketCheck::Unreachable,
    }
}

/// `POST /api/desktop/grants/:deviceId/mono-reset-ticket`: whether the server
/// accepted the single-use passkey ticket for resetting `mono_id` (200,
/// `Accepted`) and has now consumed it. Same answers as
/// [`verify_terminal_ticket`]: 404 is `Rejected`, anything else `Unreachable`.
pub fn verify_mono_reset_ticket(
    base: &str,
    token: &str,
    device_id: &str,
    ticket: &str,
    mono_id: &str,
) -> TicketCheck {
    let Ok(id) = path_id(device_id) else {
        return TicketCheck::NoIdentity;
    };
    let path = format!("/api/desktop/grants/{id}/mono-reset-ticket");
    let body = json!({"ticket": ticket, "monoId": mono_id});
    match call(
        "POST",
        base,
        &path,
        Some(token),
        Some(&body),
        TICKET_TIMEOUT,
    ) {
        Ok(answer) if answer.status == 200 => TicketCheck::Accepted,
        Ok(answer) if answer.status == 404 => TicketCheck::Rejected,
        _ => TicketCheck::Unreachable,
    }
}

/// `POST /api/desktop/grants/:deviceId/approve-ticket`: whether the server
/// accepted the single-use ticket by which the web device `device_id` answers
/// the pending device `target_device_id` with `decision` (`confirm` or `deny`;
/// a ticket is bound to its decision) and has now consumed it. Same answers as
/// [`verify_mono_reset_ticket`]: 404 is `Rejected`, anything else `Unreachable`.
pub fn verify_approve_ticket(
    base: &str,
    token: &str,
    device_id: &str,
    ticket: &str,
    target_device_id: &str,
    decision: &str,
) -> TicketCheck {
    let Ok(id) = path_id(device_id) else {
        return TicketCheck::NoIdentity;
    };
    let path = format!("/api/desktop/grants/{id}/approve-ticket");
    let body = json!({"ticket": ticket, "targetDeviceId": target_device_id, "decision": decision});
    match call(
        "POST",
        base,
        &path,
        Some(token),
        Some(&body),
        TICKET_TIMEOUT,
    ) {
        Ok(answer) if answer.status == 200 => TicketCheck::Accepted,
        Ok(answer) if answer.status == 404 => TicketCheck::Rejected,
        _ => TicketCheck::Unreachable,
    }
}

/// `POST /api/desktop/grants/:deviceId/mono-browser-ticket`: whether the
/// server accepted the single-use passkey ticket for raising `mono_id`'s
/// browser settings (200, `Accepted`) and has now consumed it. Same answers as
/// [`verify_mono_reset_ticket`].
pub fn verify_mono_browser_ticket(
    base: &str,
    token: &str,
    device_id: &str,
    ticket: &str,
    mono_id: &str,
) -> TicketCheck {
    let Ok(id) = path_id(device_id) else {
        return TicketCheck::NoIdentity;
    };
    let path = format!("/api/desktop/grants/{id}/mono-browser-ticket");
    let body = json!({"ticket": ticket, "monoId": mono_id});
    match call(
        "POST",
        base,
        &path,
        Some(token),
        Some(&body),
        TICKET_TIMEOUT,
    ) {
        Ok(answer) if answer.status == 200 => TicketCheck::Accepted,
        Ok(answer) if answer.status == 404 => TicketCheck::Rejected,
        _ => TicketCheck::Unreachable,
    }
}

/// `DELETE /api/desktop/me` runs while the user waits for "Unpair".
pub(crate) const UNPAIR_TIMEOUT: Duration = Duration::from_secs(8);
/// A web server answer is a small JSON document.
const MAX_BODY: u64 = 1024 * 1024;
const RELAY_PATH: &str = "/relay/desktop/";

/// The HTTP base (`https://HOST[:port]`, or `http://` for a local dev host)
/// for a host URL the user typed, or for a stored relay URL (`wss://HOST` or
/// `wss://HOST/relay/desktop/<id>`). `http` and `ws` are accepted only when
/// `allow_insecure_localhost` is set and the host is local.
pub fn base_url(url: &str, allow_insecure_localhost: bool) -> Result<String, String> {
    let url = url.trim();
    let host_part = url.split_once(RELAY_PATH).map_or(url, |(head, _)| head);
    let relay = relay_url(host_part, "x", allow_insecure_localhost)?;
    let base = relay
        .strip_suffix("/relay/desktop/x")
        .ok_or("Invalid web host address")?;
    Ok(if let Some(rest) = base.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = base.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        base.to_owned()
    })
}

/// The id in a `.../relay/desktop/<id>` URL, if it has that form.
pub fn relay_path_id(url: &str) -> Option<&str> {
    url.trim().split_once(RELAY_PATH).map(|(_, id)| id)
}

/// What `POST /api/pair/start` answered.
pub struct PairStarted {
    pub user_code: String,
    pub device_code: Zeroizing<String>,
    pub confirmation_code: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl std::fmt::Debug for PairStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairStarted")
            .field("user_code", &self.user_code)
            .field("device_code", &"<redacted>")
            .field("confirmation_code", &self.confirmation_code)
            .finish()
    }
}

/// The approval of a pairing: returned by the server exactly once.
pub struct Approval {
    pub desktop_id: String,
    pub desktop_token: Zeroizing<String>,
    pub handle: String,
    pub relay_url: String,
}

impl std::fmt::Debug for Approval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approval")
            .field("desktop_id", &self.desktop_id)
            .field("desktop_token", &"<redacted>")
            .field("handle", &self.handle)
            .finish()
    }
}

/// One answer to `POST /api/pair/poll`.
#[derive(Debug)]
pub enum PollOutcome {
    Pending,
    /// `slow_down`, or HTTP 429 with its `Retry-After` seconds.
    SlowDown {
        retry_after: Option<u64>,
    },
    Denied,
    Expired,
    Approved(Approval),
}

/// One grant of `GET /api/desktop/grants`. `device_name` is untrusted text and
/// `fingerprint` is the server's claim: the desktop computes its own from
/// `public_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerGrant {
    pub device_id: String,
    pub device_name: String,
    /// Base64url X25519 public key.
    pub public_key: String,
    pub fingerprint: String,
    /// `pending`, `confirmed` or `revoked`.
    pub state: String,
    pub requested: Option<Permission>,
    /// See `PermissionRequest::requested_at`.
    pub requested_at: Option<u64>,
    pub permission: Option<Permission>,
}

pub(crate) fn permission_name(permission: Permission) -> &'static str {
    match permission {
        Permission::Read => "read",
        Permission::Control => "control",
    }
}

fn parse_permission(value: &Value) -> Option<Permission> {
    match value.as_str() {
        Some("read") => Some(Permission::Read),
        Some("control") => Some(Permission::Control),
        _ => None,
    }
}

const UNREACHABLE: &str = "Cannot reach the web server";

struct Answer {
    status: u16,
    body: Value,
    retry_after: Option<u64>,
}

/// One call. `Ok` for any HTTP answer, `Err` (with a text free of secrets)
/// when there was none. Redirects are never followed, so the bearer header
/// cannot leave the host it was meant for.
fn call(
    method: &str,
    base: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Answer, String> {
    let mut request = ureq::AgentBuilder::new()
        .timeout(timeout)
        .redirects(0)
        .build()
        .request(method, &format!("{base}{path}"));
    if let Some(token) = token {
        let bearer = Zeroizing::new(format!("Bearer {token}"));
        request = request.set("Authorization", &bearer);
    }
    let result = match body {
        Some(body) => request
            .set("Content-Type", "application/json")
            .send_string(&body.to_string()),
        None => request.call(),
    };
    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(_)) => return Err(UNREACHABLE.into()),
    };
    let status = response.status();
    let retry_after = response
        .header("Retry-After")
        .and_then(|value| value.trim().parse::<u64>().ok());
    let mut text = String::new();
    response
        .into_reader()
        .take(MAX_BODY)
        .read_to_string(&mut text)
        .map_err(|_| "The web server sent an unreadable answer".to_owned())?;
    Ok(Answer {
        status,
        body: serde_json::from_str(&text).unwrap_or(Value::Null),
        retry_after,
    })
}

fn failed(status: u16) -> String {
    format!("The web server answered {status}")
}

fn ok_body(answer: Answer) -> Result<Value, String> {
    if (200..300).contains(&answer.status) {
        Ok(answer.body)
    } else {
        Err(failed(answer.status))
    }
}

/// A server device id goes into a URL path: only the characters an id has.
fn path_id(id: &str) -> Result<&str, String> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid
        .then_some(id)
        .ok_or_else(|| "Invalid device id".into())
}

/// `POST /api/pair/start`.
pub fn pair_start(
    base: &str,
    public_key: &str,
    machine_name: &str,
    challenge: &str,
) -> Result<PairStarted, String> {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    };
    let body = json!({
        "publicKey": public_key,
        "machineName": machine_name,
        "os": os,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "challenge": challenge,
    });
    let answer = call("POST", base, "/api/pair/start", None, Some(&body), TIMEOUT)?;
    let body = ok_body(answer)?;
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::to_owned);
    let (Some(user_code), Some(device_code), Some(confirmation_code)) = (
        text("userCode"),
        text("deviceCode"),
        text("confirmationCode"),
    ) else {
        return Err("The web server sent an incomplete pairing".into());
    };
    Ok(PairStarted {
        user_code,
        device_code: Zeroizing::new(device_code),
        confirmation_code,
        expires_in: body["expiresIn"].as_u64().unwrap_or(600).clamp(60, 900),
        interval: body["interval"].as_u64().unwrap_or(3).clamp(1, 60),
    })
}

/// `POST /api/pair/poll`. A 429 counts as `slow_down`.
pub fn pair_poll(base: &str, device_code: &str, verifier: &str) -> Result<PollOutcome, String> {
    let body = json!({"deviceCode": device_code, "verifier": verifier});
    // A blip (no answer, or a 5xx from the edge) must not end a pairing the
    // user may just have approved: keep polling until the code expires.
    let answer = match call("POST", base, "/api/pair/poll", None, Some(&body), TIMEOUT) {
        Ok(answer) => answer,
        Err(error) if error == UNREACHABLE => return Ok(PollOutcome::Pending),
        Err(error) => return Err(error),
    };
    if answer.status >= 500 {
        return Ok(PollOutcome::Pending);
    }
    if answer.status == 429 {
        return Ok(PollOutcome::SlowDown {
            retry_after: answer.retry_after,
        });
    }
    let retry_after = answer.retry_after;
    let body = ok_body(answer)?;
    match body["status"].as_str() {
        Some("pending") => Ok(PollOutcome::Pending),
        Some("slow_down") => Ok(PollOutcome::SlowDown { retry_after }),
        Some("denied") => Ok(PollOutcome::Denied),
        Some("expired") => Ok(PollOutcome::Expired),
        Some("approved") => {
            let text = |value: &Value| value.as_str().map(str::to_owned);
            match (
                text(&body["desktopId"]),
                text(&body["desktopToken"]),
                text(&body["account"]["handle"]),
                text(&body["relayUrl"]),
            ) {
                (Some(desktop_id), Some(token), Some(handle), Some(relay_url)) => {
                    Ok(PollOutcome::Approved(Approval {
                        desktop_id,
                        desktop_token: Zeroizing::new(token),
                        handle,
                        relay_url,
                    }))
                }
                _ => Err("The web server sent an incomplete approval".into()),
            }
        }
        _ => Err("The web server sent an unknown pairing state".into()),
    }
}

/// `GET /api/desktop/grants`: the readable grants, and the device ids of the
/// entries that carried an id but could not be read. A device in the second
/// list is still listed by the server, so its row must not be dropped.
pub fn desktop_grants(base: &str, token: &str) -> Result<(Vec<ServerGrant>, Vec<String>), String> {
    let answer = call(
        "GET",
        base,
        "/api/desktop/grants",
        Some(token),
        None,
        TIMEOUT,
    )?;
    let body = ok_body(answer)?;
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let entries = body["grants"]
        .as_array()
        .ok_or("The web server sent an unreadable grant list")?;
    let grants: Vec<ServerGrant> = entries
        .iter()
        .filter_map(|grant| {
            Some(ServerGrant {
                device_id: text(&grant["deviceId"])?,
                device_name: text(&grant["deviceName"]).unwrap_or_default(),
                public_key: text(&grant["publicKey"])?,
                fingerprint: text(&grant["fingerprint"]).unwrap_or_default(),
                state: text(&grant["state"])?,
                requested: parse_permission(&grant["requestedPermission"]),
                requested_at: grant["requestedAt"].as_u64(),
                permission: parse_permission(&grant["permission"]),
            })
        })
        .collect();
    let unreadable = entries
        .iter()
        .filter_map(|grant| text(&grant["deviceId"]))
        .filter(|id| !grants.iter().any(|g| &g.device_id == id))
        .collect();
    Ok((grants, unreadable))
}

/// How the server took a grant state report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reported {
    Accepted,
    /// 404 (the server has no such grant) or 409 (it revoked it): the grant
    /// is gone on the server and the desktop must not keep a row for it.
    Gone,
}

/// `POST /api/desktop/grants/:deviceId/state`: what the desktop applied. `denied` is the request
/// of the device that the user denied: the server drops that one and never a newer one.
pub fn report_grant_state(
    base: &str,
    token: &str,
    device_id: &str,
    state: &str,
    permission: Option<Permission>,
    denied: Option<&PermissionRequest>,
) -> Result<Reported, String> {
    let mut body = json!({"state": state});
    if let Some(denied) = denied {
        body["deniedPermission"] = json!(permission_name(denied.requested));
        if let Some(at) = denied.requested_at {
            body["deniedRequestAt"] = json!(at);
        }
    }
    if let Some(permission) = permission {
        body["permission"] = json!(permission_name(permission));
    }
    let path = format!("/api/desktop/grants/{}/state", path_id(device_id)?);
    let answer = call("POST", base, &path, Some(token), Some(&body), TIMEOUT)?;
    if matches!(answer.status, 404 | 409) {
        return Ok(Reported::Gone);
    }
    ok_body(answer)?;
    Ok(Reported::Accepted)
}

/// What `DELETE /api/desktop/me` achieved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpaired {
    /// The server deleted the desktop's tokens.
    Deleted,
    /// The server says the token is already dead (unknown or revoked), so the
    /// desktop is unpaired there and only the local state is left.
    AlreadyGone,
}

/// Whether an answer to a token route proves the token is already dead.
///
/// The worker answers 401 `unauthorized` for a missing or unknown token and
/// 403 `forbidden` "Desktop token revoked" for a revoked token or desktop. A
/// 404 means the desktop row is gone. Other 403s are different problems and
/// do NOT count: `blocked` (the account is blocked, the token is still live)
/// and "Token scope not allowed" (the token is live, only this route is
/// refused). Anything else (5xx, 429, 409, network) is transient or unknown.
fn token_is_gone(answer: &Answer) -> bool {
    match answer.status {
        401 | 404 => true,
        403 => {
            let code = answer.body.get("code").and_then(Value::as_str);
            let message = answer.body.get("error").and_then(Value::as_str);
            code == Some("forbidden")
                && message.is_some_and(|m| m.to_ascii_lowercase().contains("revoked"))
        }
        _ => false,
    }
}

/// `DELETE /api/desktop/me`: the desktop unpairs itself.
pub fn delete_me(base: &str, token: &str, timeout: Duration) -> Result<Unpaired, String> {
    let answer = call(
        "DELETE",
        base,
        "/api/desktop/me",
        Some(token),
        None,
        timeout,
    )?;
    if token_is_gone(&answer) {
        return Ok(Unpaired::AlreadyGone);
    }
    ok_body(answer).map(|_| Unpaired::Deleted)
}

// ---- Desktop peers (the claim ticket and the peer rows) ----

/// The relay address a primary dials to join the room of `executor_id` as a peer
/// (`wss://HOST/relay/peer/<executorId>`). Same host rules as [`relay_url`].
pub fn peer_relay_url(
    host_url: &str,
    executor_id: &str,
    allow_insecure_localhost: bool,
) -> Result<String, String> {
    let url = relay_url(host_url, executor_id, allow_insecure_localhost)?;
    let (head, id) = url
        .split_once(RELAY_PATH)
        .ok_or("Invalid web host address")?;
    Ok(format!("{head}/relay/peer/{id}"))
}

/// One row of `GET /api/desktop/peers`: a (primary, executor) pair this desktop is part of, in
/// either role. `name` and `fingerprint` are untrusted: the desktop computes its own fingerprint
/// from `public_key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPeer {
    pub peer_id: String,
    pub primary_desktop_id: String,
    pub executor_desktop_id: String,
    /// `pending`, `confirmed` or `revoked`.
    pub state: String,
    pub requested: Option<Permission>,
    pub permission: Option<Permission>,
    /// Base64url X25519 public key of the primary.
    pub public_key: String,
    pub fingerprint: String,
    /// The primary's name, untrusted text.
    pub name: String,
    /// Base64url X25519 public key of the executor, when the server lists it (a primary pins it).
    pub executor_public_key: Option<String>,
    /// The executor's name, untrusted text.
    pub executor_name: String,
    /// An unused, unexpired claim ticket exists for this row: a primary may claim it.
    pub claimable: bool,
}

/// `GET /api/desktop/peers`: the readable rows, and the peer ids of entries that carried an id but
/// could not be read (a row in the second list is still listed by the server, so it must not be
/// dropped locally).
pub fn desktop_peers(base: &str, token: &str) -> Result<(Vec<ServerPeer>, Vec<String>), String> {
    let answer = call(
        "GET",
        base,
        "/api/desktop/peers",
        Some(token),
        None,
        TIMEOUT,
    )?;
    let body = ok_body(answer)?;
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let entries = body["peers"]
        .as_array()
        .ok_or("The web server sent an unreadable peer list")?;
    let peers: Vec<ServerPeer> = entries
        .iter()
        .filter_map(|peer| {
            Some(ServerPeer {
                peer_id: text(&peer["peerId"])?,
                primary_desktop_id: text(&peer["primaryDesktopId"])?,
                executor_desktop_id: text(&peer["executorDesktopId"])?,
                state: text(&peer["state"])?,
                requested: parse_permission(&peer["requestedPermission"]),
                permission: parse_permission(&peer["permission"]),
                // The server names the primary's fields `primary*`; the short names are older.
                public_key: text(&peer["primaryPublicKey"]).or_else(|| text(&peer["publicKey"]))?,
                fingerprint: text(&peer["primaryFingerprint"])
                    .or_else(|| text(&peer["fingerprint"]))
                    .unwrap_or_default(),
                name: text(&peer["primaryName"])
                    .or_else(|| text(&peer["name"]))
                    .unwrap_or_default(),
                executor_name: text(&peer["executorName"]).unwrap_or_default(),
                executor_public_key: text(&peer["executorPublicKey"]),
                claimable: peer["claimable"] == true,
            })
        })
        .collect();
    let unreadable = entries
        .iter()
        .filter_map(|peer| text(&peer["peerId"]))
        .filter(|id| !peers.iter().any(|p| &p.peer_id == id))
        .collect();
    Ok((peers, unreadable))
}

/// What `POST /api/desktop/peers/:peerId/claim` answered.
pub enum Claim {
    /// The ticket was unused and unexpired: this is the peer token, shown once.
    Claimed {
        peer_id: String,
        executor_desktop_id: String,
        peer_token: Zeroizing<String>,
    },
    /// 404, 409 or 410: no such row, the ticket was already used, or it expired. Nothing to retry.
    Rejected,
}

impl std::fmt::Debug for Claim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Claim::Claimed {
                peer_id,
                executor_desktop_id,
                ..
            } => f
                .debug_struct("Claimed")
                .field("peer_id", peer_id)
                .field("executor_desktop_id", executor_desktop_id)
                .field("peer_token", &"<redacted>")
                .finish(),
            Claim::Rejected => f.write_str("Rejected"),
        }
    }
}

/// `POST /api/desktop/peers/:peerId/claim` with the ordinary desktop token: exchanges the single-use
/// claim ticket for the peer token of this (primary, executor) pair, once.
pub fn claim_peer(
    base: &str,
    token: &str,
    peer_id: &str,
    ticket: Option<&str>,
) -> Result<Claim, String> {
    let path = format!("/api/desktop/peers/{}/claim", path_id(peer_id)?);
    let body = match ticket {
        Some(ticket) => json!({"ticket": ticket}),
        None => json!({}),
    };
    let answer = call("POST", base, &path, Some(token), Some(&body), TIMEOUT)?;
    if matches!(answer.status, 404 | 409 | 410) {
        return Ok(Claim::Rejected);
    }
    let body = ok_body(answer)?;
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let token = text(&body["peerToken"]).or_else(|| text(&body["token"]));
    match (token, text(&body["executorDesktopId"])) {
        (Some(token), Some(executor)) if !token.is_empty() => Ok(Claim::Claimed {
            peer_id: text(&body["peerId"]).unwrap_or_else(|| peer_id.to_owned()),
            executor_desktop_id: executor,
            peer_token: Zeroizing::new(token),
        }),
        _ => Err("The web server sent an incomplete claim".into()),
    }
}

/// `POST /api/desktop/peers/:peerId/state`: what the executor applied (`confirmed` with a
/// permission, or `revoked`). A 404 or 409 means the server no longer has the row, or revoked it
/// for good ([`Reported::Gone`]).
pub fn report_peer_state(
    base: &str,
    token: &str,
    peer_id: &str,
    state: &str,
    permission: Option<Permission>,
) -> Result<Reported, String> {
    let mut body = json!({"state": state});
    if let Some(permission) = permission {
        body["permission"] = json!(permission_name(permission));
    }
    let path = format!("/api/desktop/peers/{}/state", path_id(peer_id)?);
    let answer = call("POST", base, &path, Some(token), Some(&body), TIMEOUT)?;
    if matches!(answer.status, 404 | 409) {
        return Ok(Reported::Gone);
    }
    ok_body(answer).map(|_| Reported::Accepted)
}

/// Why `POST /api/push/notify` failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushError {
    /// No answer: network error or timeout.
    Network,
    /// The server answered with this non-2xx status.
    Http(u16),
}

impl PushError {
    /// Whether trying again can help: a network error, a timeout, a 5xx or a
    /// 429. Other 4xx answers (invalid body, bad token) would only repeat.
    pub fn retryable(self) -> bool {
        match self {
            PushError::Network => true,
            PushError::Http(status) => status == 429 || status >= 500,
        }
    }
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PushError::Network => f.write_str("network"),
            PushError::Http(status) => write!(f, "http {status}"),
        }
    }
}

/// `POST /api/push/notify`. Returns how many pushes the server sent.
pub fn push_notify(base: &str, token: &str, body: &Value) -> Result<u64, PushError> {
    let answer = call(
        "POST",
        base,
        "/api/push/notify",
        Some(token),
        Some(body),
        TIMEOUT,
    )
    .map_err(|_| PushError::Network)?;
    if !(200..300).contains(&answer.status) {
        return Err(PushError::Http(answer.status));
    }
    Ok(answer.body["sent"].as_u64().unwrap_or(0))
}

/// How long an upload of a sealed file may take in all.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(4 * 60);

/// An object name is `<64 hex content hash>.<16 hex key id>`: never a path, and the only text
/// that goes into the URL of the transfer routes.
pub fn valid_object_name(name: &str) -> bool {
    let Some((hash, key_id)) = name.split_once('.') else {
        return false;
    };
    let hex = |text: &str, len: usize| {
        text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    hex(hash, 64) && hex(key_id, 16)
}

fn transfer_agent(timeout: Duration) -> ureq::Agent {
    // Redirects are never followed, so the bearer header cannot leave the host.
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .redirects(0)
        .build()
}

fn transfer_error(error: ureq::Error) -> crate::mobile::file_transfer::StoreError {
    use crate::mobile::file_transfer::StoreError;
    match error {
        ureq::Error::Status(status, _) => StoreError::Http(status),
        ureq::Error::Transport(_) => StoreError::Unreachable,
    }
}

/// `HEAD /api/desktop/transfers/:object`: the size of the stored object, `None` for 404.
pub fn transfer_head(
    base: &str,
    token: &str,
    object: &str,
) -> Result<Option<u64>, crate::mobile::file_transfer::StoreError> {
    use crate::mobile::file_transfer::StoreError;
    if !valid_object_name(object) {
        return Err(StoreError::Failed);
    }
    let bearer = Zeroizing::new(format!("Bearer {token}"));
    let result = transfer_agent(TIMEOUT)
        .request("HEAD", &format!("{base}/api/desktop/transfers/{object}"))
        .set("Authorization", &bearer)
        .call();
    match result {
        Ok(response) => Ok(response
            .header("Content-Length")
            .and_then(|value| value.trim().parse::<u64>().ok())),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(error) => Err(transfer_error(error)),
    }
}

/// `PUT /api/desktop/transfers/:object`: `len` bytes of ciphertext read from `body`. The server
/// keeps an object that already exists and answers 200 either way.
pub fn transfer_put(
    base: &str,
    token: &str,
    object: &str,
    len: u64,
    body: &mut dyn Read,
) -> Result<(), crate::mobile::file_transfer::StoreError> {
    use crate::mobile::file_transfer::StoreError;
    if !valid_object_name(object) {
        return Err(StoreError::Failed);
    }
    let bearer = Zeroizing::new(format!("Bearer {token}"));
    transfer_agent(UPLOAD_TIMEOUT)
        .request("PUT", &format!("{base}/api/desktop/transfers/{object}"))
        .set("Authorization", &bearer)
        .set("Content-Type", "application/octet-stream")
        .set("Content-Length", &len.to_string())
        .send(body)
        .map(|_| ())
        .map_err(transfer_error)
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    use crate::mobile::file_transfer::StoreError;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    const OBJECT: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.0123456789abcdef";

    /// Serves one request with `status` and `headers`, and returns what it received.
    fn serve_once(
        status: &'static str,
        extra: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\n{extra}Connection: close\r\n\r\n"
            );
            (head, body)
        });
        (base, handle)
    }

    #[test]
    fn object_names_are_a_hash_and_a_key_id_and_nothing_else() {
        assert!(valid_object_name(OBJECT));
        for bad in [
            "",
            "../etc/passwd",
            "0123.0123",
            &OBJECT.to_uppercase(),
            &format!("{OBJECT}/x"),
            &format!("{}.{}", &OBJECT[..64], &OBJECT[65..80]),
            &OBJECT.replace('.', "/"),
        ] {
            assert!(!valid_object_name(bad), "{bad}");
        }
    }

    #[test]
    fn head_reads_the_size_and_a_404_is_none() {
        let (base, server) = serve_once("200 OK", "Content-Length: 1234\r\n");
        assert_eq!(transfer_head(&base, "tok", OBJECT), Ok(Some(1234)));
        let (head, _) = server.join().unwrap();
        assert!(head.starts_with(&format!("HEAD /api/desktop/transfers/{OBJECT} HTTP/1.1")));
        assert!(head.contains("Authorization: Bearer tok"));
        let (base, server) = serve_once("404 Not Found", "Content-Length: 0\r\n");
        assert_eq!(transfer_head(&base, "tok", OBJECT), Ok(None));
        server.join().unwrap();
        let (base, server) = serve_once("401 Unauthorized", "Content-Length: 0\r\n");
        assert_eq!(
            transfer_head(&base, "tok", OBJECT),
            Err(StoreError::Http(401))
        );
        server.join().unwrap();
    }

    #[test]
    fn put_sends_exactly_the_announced_bytes_with_the_token() {
        let (base, server) = serve_once("200 OK", "Content-Length: 0\r\n");
        let mut body = std::io::Cursor::new(b"ciphertext".to_vec());
        assert_eq!(transfer_put(&base, "tok", OBJECT, 10, &mut body), Ok(()));
        let (head, received) = server.join().unwrap();
        assert!(head.starts_with(&format!("PUT /api/desktop/transfers/{OBJECT} HTTP/1.1")));
        assert!(head.contains("Authorization: Bearer tok"));
        assert!(head.to_ascii_lowercase().contains("content-length: 10"));
        assert_eq!(received, b"ciphertext");
        let (base, server) = serve_once("413 Payload Too Large", "Content-Length: 0\r\n");
        let mut body = std::io::Cursor::new(b"x".to_vec());
        assert_eq!(
            transfer_put(&base, "tok", OBJECT, 1, &mut body),
            Err(StoreError::Http(413))
        );
        server.join().unwrap();
    }

    #[test]
    fn a_bad_object_name_never_reaches_the_network() {
        let mut body = std::io::Cursor::new(Vec::new());
        assert_eq!(
            transfer_put("http://127.0.0.1:1", "t", "../x", 0, &mut body),
            Err(StoreError::Failed)
        );
        assert_eq!(
            transfer_head("http://127.0.0.1:1", "t", "../x"),
            Err(StoreError::Failed)
        );
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// Serves one request with `status` and a JSON `body`; returns what it received.
    fn serve_json(
        status: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut sent = vec![0u8; length];
            reader.read_exact(&mut sent).unwrap();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            (head, String::from_utf8(sent).unwrap())
        });
        (base, handle)
    }

    #[test]
    fn the_peer_relay_address_is_the_peer_route_of_the_executor() {
        assert_eq!(
            peer_relay_url("https://app.example.com", "exec-1", false).unwrap(),
            "wss://app.example.com/relay/peer/exec-1"
        );
        assert!(peer_relay_url("https://app.example.com", "a/b", false).is_err());
        assert!(peer_relay_url("http://app.example.com", "exec-1", false).is_err());
    }

    #[test]
    fn a_claim_posts_the_ticket_with_the_desktop_token_and_returns_the_peer_token() {
        let (base, server) = serve_json(
            "200 OK",
            r#"{"peerId":"peer-1","executorDesktopId":"exec-1","peerToken":"tok-secret-value"}"#,
        );
        let claim = claim_peer(&base, "desk", "peer-1", Some("tick-1")).unwrap();
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("POST /api/desktop/peers/peer-1/claim HTTP/1.1"));
        assert!(head.contains("Authorization: Bearer desk"));
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({"ticket": "tick-1"})
        );
        let Claim::Claimed {
            peer_id,
            executor_desktop_id,
            peer_token,
        } = &claim
        else {
            panic!("{claim:?}");
        };
        assert_eq!(
            (peer_id.as_str(), executor_desktop_id.as_str()),
            ("peer-1", "exec-1")
        );
        assert_eq!(peer_token.as_str(), "tok-secret-value");
        // The token never shows in a Debug output.
        assert!(!format!("{claim:?}").contains("tok-secret-value"));
    }

    #[test]
    fn a_used_or_expired_ticket_is_rejected_and_a_bad_id_never_reaches_the_network() {
        for status in ["404 Not Found", "409 Conflict", "410 Gone"] {
            let (base, server) = serve_json(status, "{}");
            assert!(matches!(
                claim_peer(&base, "desk", "peer-1", Some("t")).unwrap(),
                Claim::Rejected
            ));
            server.join().unwrap();
        }
        assert!(claim_peer("http://127.0.0.1:1", "t", "../x", None).is_err());
        let (base, server) = serve_json("200 OK", r#"{"peerId":"peer-1"}"#);
        assert!(claim_peer(&base, "desk", "peer-1", None).is_err());
        server.join().unwrap();
    }

    #[test]
    fn the_peer_list_keeps_readable_rows_and_names_the_unreadable_ones() {
        let (base, server) = serve_json(
            "200 OK",
            r#"{"peers":[
              {"peerId":"p1","primaryDesktopId":"a","executorDesktopId":"b","state":"pending","publicKey":"k","name":"Laptop","requestedPermission":"control"},
              {"peerId":"p2","primaryDesktopId":"a"}
            ]}"#,
        );
        let (peers, unreadable) = desktop_peers(&base, "desk").unwrap();
        let (head, _) = server.join().unwrap();
        assert!(head.starts_with("GET /api/desktop/peers HTTP/1.1"));
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0].requested, Some(Permission::Control));
        assert_eq!(peers[0].permission, None);
        assert_eq!(unreadable, vec!["p2".to_owned()]);
    }

    #[test]
    fn a_state_report_sends_the_state_and_maps_gone() {
        let (base, server) = serve_json("200 OK", "{}");
        assert_eq!(
            report_peer_state(&base, "desk", "peer-1", "confirmed", Some(Permission::Read))
                .unwrap(),
            Reported::Accepted
        );
        let (head, body) = server.join().unwrap();
        assert!(head.starts_with("POST /api/desktop/peers/peer-1/state HTTP/1.1"));
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({"state": "confirmed", "permission": "read"})
        );
        let (base, server) = serve_json("409 Conflict", "{}");
        assert_eq!(
            report_peer_state(&base, "desk", "peer-1", "confirmed", None).unwrap(),
            Reported::Gone
        );
        server.join().unwrap();
    }
}
