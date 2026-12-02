//! The decision function (spec 7.6).
//!
//! ```text
//! effective = gate_categories ∪ declared_risk ∪ ext_risk ∪ soul_rule_matches
//! blocked rule or invariant                 -> deny with reason
//! level == read and the tool is not read-ok -> deny ("read only")
//! effective is empty                        -> allow
//! every category covered by a live grant    -> allow (grant noted in the audit)
//! otherwise                                 -> ask, all categories in one prompt
//! ```
//!
//! The union means a declared purpose can only add categories, never remove one. Payments and
//! credential entry are never covered by a grant. Turning an ask into a deny when nobody can
//! answer is the caller's job (`can_answer`).

use super::Category;
use std::collections::BTreeSet;

/// The result of [`decide`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Every category is covered by a live "allow for this task" grant.
    AllowByGrant(Vec<Category>),
    /// Ask once, listing every category.
    Ask(Vec<Category>),
    Deny(String),
}

/// What the decision reads.
#[derive(Debug, Clone)]
pub struct DecisionInput<'a> {
    /// A blocked rule or invariant fired (blocked origin, password entry, soul `block`).
    pub blocked: Option<&'a str>,
    /// The Mono's level is read-only.
    pub read_only_level: bool,
    /// The tool is marked "yes" for read-only in 7.1.
    pub tool_read_ok: bool,
    pub gate: &'a BTreeSet<Category>,
    pub declared: &'a BTreeSet<Category>,
    pub ext: &'a BTreeSet<Category>,
    pub soul: &'a BTreeSet<Category>,
    /// Categories covered by live grants for this site (conversation-long, answer 9).
    pub grants: &'a BTreeSet<Category>,
}

/// Categories a grant can never cover: money and credentials (spec 7.6), plus the ones that are
/// not about the task at all: an injection warning, data that would leave for another site, and a
/// rule the user wrote (an `ask` rule asks every time).
pub fn never_granted(c: Category) -> bool {
    matches!(
        c,
        Category::Payment
            | Category::CredentialEntry
            | Category::Injection
            | Category::Tainted
            | Category::Unclear
            | Category::SoulRule
            | Category::PowerTool
            | Category::UserBrowser
            | Category::UnknownCommand
            | Category::BlindPointer
    )
}

/// Categories that still ask at the Full auto level: money (a payment, a card number typed into a
/// field, which the classifier files as credential entry, and an act on a banking or payment
/// site), a change to the account's security (password, two-step verification, recovery), a rule
/// the user wrote to be asked, and a step the page itself is steering: a prompt injection was
/// found, or the step would carry data read on another site (taint). Those two are the signs that
/// page text, not the user, asked for the act, so the level never answers them.
pub fn full_auto_asks(c: Category) -> bool {
    matches!(
        c,
        Category::Payment
            | Category::CredentialEntry
            | Category::SensitiveSite
            | Category::AccountSecurity
            | Category::SoulRule
            | Category::Injection
            | Category::Tainted
            | Category::PowerTool
            | Category::UserBrowser
            | Category::UnknownCommand
            | Category::BlindPointer
    )
}

/// Whether a category is a risky act in itself (money, deleting, sending, posting, sharing,
/// uploading, credentials, account security, a rule of the user). The warnings that follow the
/// act around (taint, injection) and the gaps in what could be read (unclear) are not.
///
/// `PowerTool`, `UserBrowser`, `UnknownCommand` and `BlindPointer` are deliberately not risky acts
/// here: they come from tools that are `Tier::Always` (or from a pointer the gate could not
/// resolve), which ask by themselves. Keeping them out means a Mono that lists one in
/// `declared_risk` (which only adds categories) does not make taint or injection fire on an
/// otherwise harmless step, and it cannot turn a plain click into a risky act by naming them.
pub fn is_risky_act(c: Category) -> bool {
    matches!(
        c,
        Category::Payment
            | Category::Destructive
            | Category::AccountSecurity
            | Category::Sharing
            | Category::SendUnnamed
            | Category::PostPublic
            | Category::Upload
            | Category::CredentialEntry
            | Category::Terms
            | Category::SoulRule
    )
}

/// The union of every source of categories.
pub fn effective(input: &DecisionInput<'_>) -> BTreeSet<Category> {
    input
        .gate
        .iter()
        .chain(input.declared)
        .chain(input.ext)
        .chain(input.soul)
        .copied()
        .collect()
}

pub fn decide(input: &DecisionInput<'_>) -> Decision {
    if let Some(reason) = input.blocked {
        return Decision::Deny(reason.to_owned());
    }
    if input.read_only_level && !input.tool_read_ok {
        return Decision::Deny("read only".to_owned());
    }
    let effective = effective(input);
    if effective.is_empty() {
        return Decision::Allow;
    }
    let covered = |c: &Category| input.grants.contains(c) && !never_granted(*c);
    let list: Vec<Category> = effective.iter().copied().collect();
    if effective.iter().all(covered) {
        Decision::AllowByGrant(list)
    } else {
        Decision::Ask(list)
    }
}
