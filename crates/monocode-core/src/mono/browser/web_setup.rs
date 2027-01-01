//! A Mono's browser settings changed from a paired web device (`mono.browserUpdate`).
//!
//! Browser settings are the desktop's by default (security finding H1, H-03). This module is the
//! one place that decides whether a remote change may happen. It compares the setting before and
//! after the change, so the rule holds whatever the request is made of:
//!
//! * **Lowering** (turn the browser off, a lower trust level, a new blocked origin, a narrower
//!   allowed list) needs only Control: it is the remote kill-switch.
//! * **Raising** (turn it on, choose or change the Ardia profile, a higher trust level, remove a
//!   blocked origin, add an allowed origin or empty the allowed list) also needs a fresh passkey
//!   ticket the host has verified with the web server ([`TICKET_VERIFIED`]), so only a web device
//!   can raise. No desktop opt-in is needed (the user's decision of 2026-12-12: a Mono is set up
//!   from the phone alone). Full auto also needs the device to say the user confirmed
//!   [`BrowserLevel::FULL_AUTO_WARNING`]. Every change is audited and shown on the desktop.
//!
//! A profile is named by id only and must be one the desktop already knows; a path never is.
//! `profileId` is the default profile; `allowedProfileIds` is the whole list the Mono may use
//! (capability `monoBrowserProfiles`). A device that sends only `profileId` makes that one the
//! default and keeps the other allowed ones. Allowing a profile or changing the default is a
//! raise; taking a profile off the list is a lowering.
//! Every key not listed in [`PARAM_KEYS`] is refused.

use super::trust::BrowserLevel;
use super::{normalize_origin, valid_ardia_profile, MonoBrowser, ProfileRef};
use serde_json::{json, Value};

/// The keys a device may send.
pub const PARAM_KEYS: [&str; 11] = [
    "monoId",
    "enabled",
    "profileId",
    "allowedProfileIds",
    "trust",
    "addBlocked",
    "removeBlocked",
    "addAllowed",
    "removeAllowed",
    "confirmFullAuto",
    "ticket",
];

/// Set to `true` by the host, never by the device, once the web server accepted (and consumed) a
/// passkey ticket for this Mono. The host removes it from every incoming call first.
pub const TICKET_VERIFIED: &str = "ticketVerified";

/// At most this many origins per list in one call.
const MAX_ORIGINS: usize = 16;
/// A list a device may grow to: lowering needs only Control, so it must not grow without bound.
const MAX_LIST: usize = 64;
/// At most this many profiles in one list.
const MAX_PROFILES: usize = 32;

/// A profile the desktop knows: listed by Ardia, or saved on a Mono.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownProfile {
    pub id: String,
    pub name: String,
}

/// One requested change. Origins are normalized.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub enabled: Option<bool>,
    pub profile: Option<String>,
    /// The whole list of profiles the Mono may use from now on.
    pub allowed_profiles: Option<Vec<String>>,
    pub trust: Option<BrowserLevel>,
    pub add_blocked: Vec<String>,
    pub remove_blocked: Vec<String>,
    pub add_allowed: Vec<String>,
    pub remove_allowed: Vec<String>,
    pub confirm_full_auto: bool,
}

/// What the caller holds when the change is decided.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    /// The host verified a fresh passkey ticket for this Mono.
    pub ticket: bool,
}

/// Why a change is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The request itself is malformed (an unknown key, a bad origin, an unknown level).
    Invalid(&'static str),
    /// The profile id is not one the desktop knows.
    UnknownProfile,
    /// A raise without a verified passkey ticket.
    TicketRequired,
    /// Full auto without the user confirming the warning.
    FullAutoUnconfirmed,
}

impl Refusal {
    /// The stable code a web device gets, or `None` for a plain invalid request.
    pub fn code(&self) -> Option<crate::mobile::policy::Code> {
        use crate::mobile::policy::Code;
        match self {
            Refusal::Invalid(_) => None,
            Refusal::UnknownProfile => Some(Code::NotFound),
            Refusal::TicketRequired => Some(Code::FreshRequired),
            Refusal::FullAutoUnconfirmed => Some(Code::Forbidden),
        }
    }

    /// The text for the device.
    pub fn message(&self) -> &'static str {
        match self {
            Refusal::Invalid(text) => text,
            Refusal::UnknownProfile => "Choose a browser profile the computer knows",
            Refusal::TicketRequired => "Confirm with your passkey again",
            Refusal::FullAutoUnconfirmed => "Confirm the Full auto warning first",
        }
    }
}

/// Reads a `mono.browserUpdate` call. Unknown keys, a bad origin or an unknown level are refused.
pub fn parse(params: &Value) -> Result<Change, Refusal> {
    let map = params
        .as_object()
        .ok_or(Refusal::Invalid("Invalid browser settings"))?;
    if map
        .keys()
        .any(|key| !PARAM_KEYS.contains(&key.as_str()) && key != TICKET_VERIFIED)
    {
        return Err(Refusal::Invalid("Not allowed from a remote device"));
    }
    let origins = |key: &str| -> Result<Vec<String>, Refusal> {
        let Some(value) = map.get(key) else {
            return Ok(Vec::new());
        };
        let list = value
            .as_array()
            .filter(|list| list.len() <= MAX_ORIGINS)
            .ok_or(Refusal::Invalid("Invalid origin list"))?;
        list.iter()
            .map(|item| {
                item.as_str()
                    .filter(|text| text.len() <= 512)
                    .and_then(|text| normalize_origin(text).ok())
                    .ok_or(Refusal::Invalid(
                        "Enter an origin such as https://example.com",
                    ))
            })
            .collect()
    };
    let enabled = match map.get("enabled") {
        None => None,
        Some(value) => Some(
            value
                .as_bool()
                .ok_or(Refusal::Invalid("Invalid browser settings"))?,
        ),
    };
    let profile = match map.get("profileId") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .map(str::trim)
                .filter(|id| valid_ardia_profile(id))
                .ok_or(Refusal::UnknownProfile)?
                .to_owned(),
        ),
    };
    let allowed_profiles = match map.get("allowedProfileIds") {
        None => None,
        Some(value) => {
            let list = value
                .as_array()
                .filter(|list| !list.is_empty() && list.len() <= MAX_PROFILES)
                .ok_or(Refusal::Invalid("Choose at least one browser profile"))?;
            Some(
                list.iter()
                    .map(|item| {
                        item.as_str()
                            .map(str::trim)
                            .filter(|id| valid_ardia_profile(id))
                            .map(str::to_owned)
                            .ok_or(Refusal::UnknownProfile)
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
    };
    let trust = match map.get("trust") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(BrowserLevel::from_id)
                .ok_or(Refusal::Invalid("Unknown trust level"))?,
        ),
    };
    Ok(Change {
        enabled,
        profile,
        allowed_profiles,
        trust,
        add_blocked: origins("addBlocked")?,
        remove_blocked: origins("removeBlocked")?,
        add_allowed: origins("addAllowed")?,
        remove_allowed: origins("removeAllowed")?,
        confirm_full_auto: map
            .get("confirmFullAuto")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// How much a level lets a Mono do.
fn rank(level: BrowserLevel) -> u8 {
    match level {
        BrowserLevel::ReadOnly => 0,
        BrowserLevel::Act => 1,
        BrowserLevel::FullAuto => 2,
    }
}

/// What a raise consists of, in words for the notice and the audit.
fn raises(before: &MonoBrowser, after: &MonoBrowser) -> Vec<&'static str> {
    // `after` is normalized: compare with `before` read the same way, so an entry stored in an
    // older form is not mistaken for a removed one.
    let mut before = before.clone();
    before.normalize();
    let before = &before;
    let mut raised = Vec::new();
    if after.enabled && !before.enabled {
        raised.push("turned the browser on");
    }
    if !after.ardia_profile.is_empty() && after.ardia_profile != before.ardia_profile {
        raised.push("chose a browser profile");
    }
    if after
        .allowed_profiles()
        .iter()
        .any(|p| p.id != after.ardia_profile && !before.allows_profile(&p.id))
    {
        raised.push("allowed a browser profile");
    }
    if rank(after.trust) > rank(before.trust) {
        raised.push("raised the trust level");
    }
    if before
        .blocked_origins
        .iter()
        .any(|origin| !after.blocked_origins.contains(origin))
    {
        raised.push("removed a blocked site");
    }
    // An empty allowed list allows every site: a first entry narrows it, and only a list that
    // already restricts can be widened (a new site) or opened up (emptied).
    let opened = !before.allowed_origins.is_empty()
        && (after.allowed_origins.is_empty()
            || after
                .allowed_origins
                .iter()
                .any(|origin| !before.allowed_origins.contains(origin)));
    if opened {
        raised.push("allowed a site");
    }
    raised
}

/// The setting after `change`, if the caller may make it. `known` is every profile the desktop
/// knows; the chosen one takes its name from there. The result is normalized.
pub fn apply(
    before: &MonoBrowser,
    change: &Change,
    known: &[KnownProfile],
    grant: Grant,
) -> Result<MonoBrowser, Refusal> {
    let mut after = before.clone();
    if let Some(enabled) = change.enabled {
        after.enabled = enabled;
    }
    // One already allowed stays choosable, also when the computer can not list it now.
    let present: Vec<KnownProfile> = before
        .allowed_profiles()
        .into_iter()
        .map(|p| KnownProfile {
            id: p.id,
            name: p.name,
        })
        .collect();
    let find = |id: &String| {
        known
            .iter()
            .chain(present.iter())
            .find(|p| &p.id == id)
            .ok_or(Refusal::UnknownProfile)
    };
    if let Some(ids) = &change.allowed_profiles {
        let list = ids
            .iter()
            .map(|id| {
                find(id).map(|p| ProfileRef {
                    id: p.id.clone(),
                    name: p.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        // The default: the one named, else the present one when it stays, else the first.
        let default = match &change.profile {
            Some(id) => list.iter().find(|p| &p.id == id).ok_or(Refusal::Invalid(
                "The default must be one of the chosen profiles",
            ))?,
            None => list
                .iter()
                .find(|p| p.id == before.ardia_profile)
                .unwrap_or(&list[0]),
        };
        after.ardia_profile = default.id.clone();
        after.ardia_profile_name = default.name.clone();
        after.ardia_profiles = list;
    } else if let Some(id) = &change.profile {
        let profile = find(id)?;
        after.set_default_profile(&profile.id, &profile.name);
    }
    if let Some(trust) = change.trust {
        after.trust = trust;
    }
    after
        .blocked_origins
        .retain(|origin| !change.remove_blocked.contains(origin));
    after
        .blocked_origins
        .extend(change.add_blocked.iter().cloned());
    after
        .allowed_origins
        .retain(|origin| !change.remove_allowed.contains(origin));
    after
        .allowed_origins
        .extend(change.add_allowed.iter().cloned());
    after.normalize();
    for (now, was) in [
        (&after.blocked_origins, &before.blocked_origins),
        (&after.allowed_origins, &before.allowed_origins),
    ] {
        if now.len() > MAX_LIST && now.len() > was.len() {
            return Err(Refusal::Invalid("Too many sites in the list"));
        }
    }
    if !raises(before, &after).is_empty() && !grant.ticket {
        return Err(Refusal::TicketRequired);
    }
    if after.trust == BrowserLevel::FullAuto
        && before.trust != BrowserLevel::FullAuto
        && !change.confirm_full_auto
    {
        return Err(Refusal::FullAutoUnconfirmed);
    }
    Ok(after)
}

/// One line for the notice and the audit: what changed, with no secret and no path.
pub fn describe(before: &MonoBrowser, after: &MonoBrowser) -> String {
    let mut parts: Vec<String> = Vec::new();
    if before.enabled != after.enabled {
        parts.push(if after.enabled { "on" } else { "off" }.into());
    }
    if before.ardia_profile != after.ardia_profile {
        parts.push(format!("profile {}", after.ardia_profile_name));
    }
    let ids = |setting: &MonoBrowser| {
        let mut ids: Vec<String> = setting
            .allowed_profiles()
            .into_iter()
            .map(|p| p.id)
            .collect();
        ids.sort();
        ids
    };
    // With one profile before and after, the line above says it all.
    let several = before.allowed_profiles().len() > 1 || after.allowed_profiles().len() > 1;
    if several && ids(before) != ids(after) {
        let names: Vec<String> = after
            .allowed_profiles()
            .into_iter()
            .map(|p| p.name)
            .collect();
        parts.push(format!("allowed profiles {}", names.join(" and ")));
    }
    if before.trust != after.trust {
        parts.push(format!("level {}", after.trust.label()));
    }
    if before.blocked_origins != after.blocked_origins {
        parts.push("blocked sites".into());
    }
    if before.allowed_origins != after.allowed_origins {
        parts.push("allowed sites".into());
    }
    if parts.is_empty() {
        "no change".into()
    } else {
        parts.join(", ")
    }
}

/// Whether going from `before` to `after` raised anything (for the audit).
pub fn raised(before: &MonoBrowser, after: &MonoBrowser) -> bool {
    !raises(before, after).is_empty()
}

/// The setting as a device sees it: no secret, no path.
pub fn view(setting: &MonoBrowser) -> Value {
    json!({
        "enabled": setting.enabled,
        "profileId": setting.ardia_profile,
        "profileName": setting.ardia_profile_name,
        "allowedProfileIds": setting
            .allowed_profiles()
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        "trust": setting.trust.id(),
        "blockedOrigins": setting.blocked_origins,
        "allowedOrigins": setting.allowed_origins,
    })
}

#[cfg(test)]
#[path = "web_setup_tests.rs"]
mod tests;
