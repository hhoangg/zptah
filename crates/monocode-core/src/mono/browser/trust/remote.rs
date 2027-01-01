//! Browser approval cards on a paired web or phone device: the one model every remote surface
//! uses, so a Mono's card can be answered while the user is away from the computer.
//!
//! * [`cards_json`] lists the open cards of one Mono, in the shape of `mono.browserApprovals`.
//! * [`answer`] answers one of them (`mono.answerBrowserApproval`). The mobile policy has already
//!   checked the device (Control access, its Mono selection, and the desktop's "remote approvals"
//!   toggle) before this runs.
//! * A card about money (a payment, a card number, an act on a banking or payment site, a step on
//!   a checkout page the gate could not read, a step that may lead to an address the gate could
//!   not read) is listed read only and is never allowed from a
//!   device: no policy lets a device approve a payment, so the user answers it on the computer
//!   ([`computer_only`]). The rule reads the card's typed facts, never its text.
//! * [`notify`] sends a web push when a card opens.

use super::approval::{existing_queue, PendingApproval, UserAnswer};
use crate::mono::browser::copy::{self, CardFacts, Lang};
use crate::mono::browser::risk::signals::{is_checkout_path, site_category};
use crate::mono::browser::risk::Category;
use serde_json::{json, Value};

/// Lists the open browser cards of a Mono.
pub const LIST_METHOD: &str = "mono.browserApprovals";
/// Answers one of them.
pub const ANSWER_METHOD: &str = "mono.answerBrowserApproval";

/// Shown in place of the buttons on a card a device can not answer.
pub const ON_THE_COMPUTER: &str = "A payment is approved only on the computer.";

/// The same for a step on a banking or payment site that is not known to be a payment.
pub const SITE_ON_THE_COMPUTER: &str =
    "A step on a banking, payment or government site is approved only on the computer.";

/// The same for a step that may lead to an address zptah could not read (so to such a site).
pub const UNREAD_ON_THE_COMPUTER: &str =
    "A step that may lead to an address zptah could not read is approved only on the computer.";

/// The same for a card that would give a Mono another account.
pub const ACCESS_ON_THE_COMPUTER: &str =
    "Access to another browser profile is approved only on the computer.";

/// Whether a category keeps a card off the device's buttons: money and card numbers.
pub fn money(c: Category) -> bool {
    matches!(
        c,
        Category::Payment | Category::CredentialEntry | Category::SensitiveSite
    )
}

/// Why only the computer may allow this card; `None` when a paired device may.
///
/// The categories alone are not enough. The classifier files an act on a banking or payment site
/// under what the act is (deleting, sending, unclear, a blind pointer) and drops
/// [`Category::SensitiveSite`], and a tab takeover carries no category, so the kind of site is
/// read from the addresses the card acts on, as Full auto does with `site_kind`. On a checkout
/// page a step the gate could not read may be the payment itself.
pub fn computer_only(facts: &CardFacts) -> Option<&'static str> {
    let has = |c: Category| facts.categories.contains(&c);
    if facts.access_grant {
        return Some(ACCESS_ON_THE_COMPUTER);
    }
    if has(Category::Payment) || has(Category::CredentialEntry) {
        return Some(ON_THE_COMPUTER);
    }
    let mut urls = std::iter::once(&facts.url).chain(&facts.touched_urls);
    if facts.categories.iter().any(|c| money(*c))
        || facts.site_kind.is_some()
        || urls.clone().any(|url| site_category(url).is_some())
    {
        return Some(SITE_ON_THE_COMPUTER);
    }
    // What the gate itself judged, so a device never allows more than the gate's own rule: an
    // address that is not known (a flow's host with a parameter left out, a link or a form that
    // could not be read) is in none of the facts above.
    if facts.destination_unknown {
        return Some(UNREAD_ON_THE_COMPUTER);
    }
    if facts.sensitive_site {
        return Some(SITE_ON_THE_COMPUTER);
    }
    let unread = has(Category::Unclear) || has(Category::BlindPointer);
    (unread && urls.any(|url| is_checkout_path(url))).then_some(ON_THE_COMPUTER)
}

/// Whether a paired device may allow this card.
pub fn answerable_remotely(card: &PendingApproval) -> bool {
    computer_only(&card.facts).is_none()
}

/// One card for a device: its text in `lang`, the answers it may give, and why not.
pub fn card_json(card: &PendingApproval, lang: Lang) -> Value {
    let text = card.text_in(lang);
    let computer_only = computer_only(&card.facts);
    json!({
        "id": card.id,
        "monoId": card.mono_id,
        "tool": card.tool,
        "site": card.facts.site,
        "createdMs": card.created_ms,
        "expiresMs": card.expires_ms,
        "headline": text.headline,
        "lines": text.lines,
        "purpose": text.purpose,
        "categories": card.facts.categories.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "allowOnce": text.allow_once,
        "allowConversation": text.allow_conversation,
        "deny": text.deny,
        "answerable": computer_only.is_none(),
        "readOnlyReason": computer_only,
        "risk": crate::approval_risk::browser_card(&card.facts).as_str(),
    })
}

/// The `mono.browserApprovals` reply: the open cards of `mono_id`, oldest first, and whether this
/// desktop lets a device answer at all (`remote_approvals`).
pub fn cards_json(mono_id: &str, lang: Lang, remote_approvals: bool) -> Value {
    let cards: Vec<Value> = existing_queue(mono_id)
        .map(|queue| queue.pending())
        .unwrap_or_default()
        .iter()
        .map(|card| card_json(card, lang))
        .collect();
    json!({ "cards": cards, "remoteApprovals": remote_approvals })
}

/// Why a remote answer was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The card is not open any more (answered, timed out or withdrawn), or never was.
    NotFound,
    /// A card about money: answered only on the computer.
    OnTheComputer,
    /// The decision is not one of `allowOnce`, `allowConversation` or `deny`.
    BadDecision,
}

/// The answer a device sends.
pub fn parse_decision(decision: &str) -> Option<UserAnswer> {
    match decision {
        "allowOnce" => Some(UserAnswer::AllowOnce),
        "allowConversation" => Some(UserAnswer::AllowConversation),
        "deny" => Some(UserAnswer::Deny),
        _ => None,
    }
}

/// Answers card `card_id` of `mono_id` from a device. A "deny" is always taken, even on a money
/// card: refusing never costs anything.
pub fn answer(mono_id: &str, card_id: &str, decision: &str) -> Result<(), Refused> {
    let answer = parse_decision(decision).ok_or(Refused::BadDecision)?;
    let queue = existing_queue(mono_id).ok_or(Refused::NotFound)?;
    let card = queue
        .pending()
        .into_iter()
        .find(|c| c.id == card_id)
        .ok_or(Refused::NotFound)?;
    if answer != UserAnswer::Deny && !answerable_remotely(&card) {
        return Err(Refused::OnTheComputer);
    }
    if queue.answer_from(card_id, answer, super::approval::Answerer::Device) {
        Ok(())
    } else {
        Err(Refused::NotFound)
    }
}

/// Tells the paired web devices that a card waits (category `agentInput`, the Mono's chat). The
/// push service filters devices by their Mono selection; the preview is the card's headline.
pub fn notify(card: &PendingApproval) {
    let text = card.text_in(copy::app_language());
    crate::mobile::notify::notify_web(&crate::mobile::notify::WebNotice {
        category: "agentInput",
        session_id: None,
        mono_id: Some(&card.mono_id),
        project: &card.facts.mono,
        title: &card.facts.mono,
        preview: Some(&text.headline),
        control_only: false,
        whole_workspace_only: false,
    });
}

#[cfg(test)]
mod tests;
