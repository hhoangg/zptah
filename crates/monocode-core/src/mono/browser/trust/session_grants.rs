//! "Always allow in this session" (spec 5.1): a narrow, short-lived grant that lives in memory only.
//!
//! * It is never written to the store (unlike [`super::grants::GrantBook`]), never shared between
//!   conversations, and ends with the conversation, with Stop and with the take-back of a site
//!   ([`super::TrustState::end_conversation`], [`super::TrustState::take_back`],
//!   [`super::TrustState::clear_session_grants`]).
//! * A grant is keyed by [`SessionKey`]: the class of the call, the registrable domain of the tab
//!   and a canonical scope. Phase 1 has one class, [`SessionClass::BlindPointer`], keyed by the
//!   frame or canvas a click landed in, never by coordinates.
//! * [`offers_session`] decides whether a card carries the box; [`super::TrustState::session_grant_covers`]
//!   re-checks the same conditions at use time, so a grant is ignored while an injection is flagged
//!   or a foreign read exists.
//!
//! **Run origin is not wired yet.** Condition 4 of spec 5.1 needs to know that the run was started
//! by the local user's own message. [`super::TrustState::begin_run`] never marks a run
//! [`RunOrigin::Local`] on its own: only [`super::TrustState::begin_run_origin`] does. Until the
//! place that starts runs calls it, [`SessionContext::run_origin_local`] is false, the box is not
//! offered and no grant is honored (fail closed).

use super::super::copy::{clean, Lang};
use super::super::risk::signals::SiteCategory;
use super::super::risk::Category;
use super::Evaluation;
use std::collections::BTreeSet;

/// What a session grant is for. Keep it extensible: later phases add classes (resize, route,
/// unknown commands, zoom chords), each with its own scope rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionClass {
    /// Clicks and drags the gate could not resolve, inside one frame or canvas of a site.
    BlindPointer,
}

impl SessionClass {
    pub fn id(self) -> &'static str {
        match self {
            Self::BlindPointer => "blind_pointer",
        }
    }

    /// Whether the class is one whose cards may carry the box at all (condition 1 of spec 5.1).
    pub fn offerable(self) -> bool {
        match self {
            Self::BlindPointer => true,
        }
    }
}

/// The kind of place a blind pointer grant covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FrameKind {
    Iframe,
    Canvas,
    Shadow,
}

impl FrameKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Iframe => "iframe",
            Self::Canvas => "canvas",
            Self::Shadow => "shadow",
        }
    }
}

/// The key of one session grant.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionKey {
    pub class: SessionClass,
    /// The registrable domain of the tab (empty when the effect is not tied to a site).
    pub site: String,
    /// Canonical per class; for `blind_pointer`: `<frame origin>+<kind>`.
    pub scope: String,
}

impl SessionKey {
    /// The key of clicks and drags inside one frame, canvas or shadow root of `site`.
    pub fn blind_pointer(site: &str, frame_origin: &str, kind: FrameKind) -> Self {
        Self {
            class: SessionClass::BlindPointer,
            site: site.to_owned(),
            scope: format!("{}+{}", frame_origin.trim(), kind.as_str()),
        }
    }
}

/// The session grants of one conversation. Memory only.
#[derive(Debug, Default, Clone)]
pub struct SessionGrants {
    keys: BTreeSet<SessionKey>,
}

impl SessionGrants {
    pub fn grant(&mut self, key: SessionKey) {
        self.keys.insert(key);
    }

    pub fn contains(&self, key: &SessionKey) -> bool {
        self.keys.contains(key)
    }

    /// Removes one grant (the Browser tab's Revoke). True when it existed.
    pub fn revoke(&mut self, key: &SessionKey) -> bool {
        self.keys.remove(key)
    }

    pub fn clear(&mut self) {
        self.keys.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The live grants, in a stable order (for the Browser tab).
    pub fn list(&self) -> Vec<SessionKey> {
        self.keys.iter().cloned().collect()
    }
}

/// Where a run came from (spec 5.1, condition 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOrigin {
    /// Started by a message the local user typed, with no content from another member or a
    /// remote sender in it.
    Local,
    /// Started by anything else: a remote sender, another member, an automation, another Mono.
    Relayed,
}

/// What [`offers_session`] reads besides the evaluation. Build it with
/// [`super::TrustState::session_context`] so it is always computed fresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionContext {
    /// An injection was flagged in this run.
    pub injection_flagged: bool,
    /// The run read a page of a domain other than the tab's.
    pub foreign_read: bool,
    /// The run is the local user's own turn (never true until the run origin is wired).
    pub run_origin_local: bool,
    /// The kind of site of the tab, when it is a sensitive one.
    pub site_kind: Option<SiteCategory>,
}

impl SessionContext {
    /// A context in which every condition holds (for tests and callers that have checked).
    pub fn clean() -> Self {
        Self {
            injection_flagged: false,
            foreign_read: false,
            run_origin_local: true,
            site_kind: None,
        }
    }
}

/// Categories that never allow the box (condition 2 of spec 5.1).
fn blocks_session(c: Category) -> bool {
    matches!(
        c,
        Category::Injection
            | Category::Tainted
            | Category::Payment
            | Category::CredentialEntry
            | Category::AccountSecurity
            | Category::SoulRule
            | Category::SensitiveSite
    )
}

/// Whether a card of `class` carries "Always allow in this session": conditions 1 to 4 of spec 5.1
/// (condition 5 and the route glob are phase 3).
pub fn offers_session(class: SessionClass, ev: &Evaluation, ctx: &SessionContext) -> bool {
    class.offerable()
        && !ev.categories.iter().any(|c| blocks_session(*c))
        && ctx.site_kind.is_none()
        && !ctx.injection_flagged
        && !ctx.foreign_read
        && ctx.run_origin_local
}

/// What a card offers when the box is shown: the key it would record and the scope in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOffer {
    pub key: SessionKey,
    pub site: String,
    pub frame_origin: String,
    pub kind: FrameKind,
}

impl SessionOffer {
    /// The offer for clicks and drags inside one frame, canvas or shadow root of `site`.
    pub fn blind_pointer(site: &str, frame_origin: &str, kind: FrameKind) -> Self {
        Self {
            key: SessionKey::blind_pointer(site, frame_origin, kind),
            site: site.to_owned(),
            frame_origin: frame_origin.to_owned(),
            kind,
        }
    }

    /// The scope in words, for example "clicks inside this frame of example.com".
    pub fn scope_text(&self, lang: Lang) -> String {
        let site = clean(&self.site, 80);
        match (lang, self.kind) {
            (Lang::En, FrameKind::Iframe) => format!("clicks inside this frame of {site}"),
            (Lang::En, FrameKind::Canvas) => format!("clicks inside this canvas of {site}"),
            (Lang::En, FrameKind::Shadow) => {
                format!("clicks inside this embedded component of {site}")
            }
            (Lang::Vi, FrameKind::Iframe) => format!("các lần bấm trong khung này của {site}"),
            (Lang::Vi, FrameKind::Canvas) => format!("các lần bấm trong canvas này của {site}"),
            (Lang::Vi, FrameKind::Shadow) => {
                format!("các lần bấm trong thành phần nhúng này của {site}")
            }
        }
    }

    /// The label of the box: "Always allow clicks inside this frame of example.com in this session".
    pub fn label(&self, lang: Lang) -> String {
        match lang {
            Lang::En => format!("Always allow {} in this session", self.scope_text(lang)),
            Lang::Vi => format!("Luôn cho phép {} trong phiên này", self.scope_text(lang)),
        }
    }
}
