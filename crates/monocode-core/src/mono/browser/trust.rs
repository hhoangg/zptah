//! Two-level trust, task state and the decision for the extension backend (spec 7.4 to 7.6, 8.1,
//! 8.4).
//!
//! * [`BrowserLevel`]: `read-only` and `act`. The ids of the retired levels still read (both
//!   asking levels become `act`); an unknown stored value reads as `read-only`, never as `act`.
//! * [`TrustState`]: what the gate remembers for a conversation: task domains (what the user
//!   named; it never makes a site ask), conversation-long
//!   grants ([`grants::GrantBook`]) and the taint of the run.
//! * [`TrustState::evaluate`]: puts the pieces of 7.6 together (classifier categories, declared
//!   risk, extension risk, soul rules and taint) and calls [`decide`]. Opening, navigating,
//!   reading and typing into a search box never ask by themselves; only a risky act does.
//!
//! Typed values are only read to look for a card number and are never stored: the audit keeps the
//! field kind and the length ([`audit::typed_summary`]).

pub mod approval;
pub mod audit;
pub mod grants;
pub mod remote;
pub mod rules;
pub mod session_grants;

use super::copy::{ActionDesc, CardFacts};
use super::risk::decide::{
    decide, effective, is_risky_act, never_granted, Decision, DecisionInput,
};
use super::risk::signals::SiteCategory;
use super::risk::signals::{
    domains_in_text, element_classification, gate_categories, host_of, names_site_by_bare_name,
    registrable_domain_of, ActionKind, ElementSignals, FormSignals, TaskContext,
};
use super::risk::Category;
use super::soul_rules::{ActionFacts, FactKind, Parsed};
use super::ALWAYS_BLOCKED_TOOLS;
use grants::GrantBook;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use session_grants::{
    offers_session, RunOrigin, SessionContext, SessionGrants, SessionKey, SessionOffer,
};
use std::collections::{BTreeMap, BTreeSet};

// ---- Levels ----

/// How far a Mono may act (spec 8.1). There is no "ask before every action" level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowserLevel {
    /// Reads and navigates; never clicks, types or changes a page.
    ReadOnly,
    /// Acts for the user inside the task; asks only for the risky categories.
    #[default]
    Act,
    /// Acts for the user and approves every risky step itself, except a payment, entering a card
    /// number, an act on a banking or payment site, a change to a password, two-step verification
    /// or recovery, a rule the user wrote as `ask`, taking over the user's own open tab, and a
    /// step a page is steering (a prompt injection or data carried from another site), which still
    /// ask every time. Off unless the user picks it.
    FullAuto,
}

impl BrowserLevel {
    pub const ALL: [BrowserLevel; 3] = [Self::ReadOnly, Self::Act, Self::FullAuto];

    /// Whether the Mono may act at all (click, type, run flows): every level but read only.
    pub fn acts(self) -> bool {
        self != Self::ReadOnly
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::Act => "act",
            Self::FullAuto => "full-auto",
        }
    }

    /// The level with this id. The ids of the retired levels read as `act` (spec 15.3); an unknown
    /// id is `None`.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "read-only" | "readOnly" => Some(Self::ReadOnly),
            "act" | "ask-risky" | "askRisky" | "ask-every" | "askEvery" | "autonomous" => {
                Some(Self::Act)
            }
            "full-auto" | "fullAuto" => Some(Self::FullAuto),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read only",
            Self::Act => "Act for me",
            Self::FullAuto => "Full auto",
        }
    }
}

impl<'de> Deserialize<'de> for BrowserLevel {
    /// A retired asking level reads as `act`; anything else that is not known (also `null` or a
    /// value that is not text) reads as `read-only`: a value this build does not understand never
    /// gives a Mono more power than the least one.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value
            .as_str()
            .and_then(Self::from_id)
            .unwrap_or(Self::ReadOnly))
    }
}

impl BrowserLevel {
    /// The short explanation shown under the level.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::ReadOnly => "Looks only: opens pages, reads them, takes screenshots, reads the console and scrolls. It cannot click, drag, type or submit, including clicking at a point of the page.",
            Self::Act => "Reads, clicks, types, fills forms on its own, and asks you first only before risky steps such as payments, deletions, sending, posting and account changes. It also clicks and drags at points of the page and clicks elements that have no role; when it cannot tell what is at a point, it asks. It never types passwords or one-time codes, and an upload always asks.",
            Self::FullAuto => "Does everything Act for me does, and approves risky steps itself: sending, posting, uploading files, downloading, deleting and saving a new flow run without asking you, and so does sending a form again (reloading, or going back or forward onto the page a form answered) unless that page looks like an order, checkout, payment, booking or purchase, a banking or payment site, or an account-security page. An upload still sends only files from the Mono's project or output folder or a path you wrote in the conversation, never dotfiles, credentials or app data, and within the size limit. A saved flow still never keeps uploads, file paths or hidden secrets, and every save is logged. A payment, a card number, a banking or payment site, a change to a password, two-step verification or account recovery, taking over your own open browser tab, replacing a saved flow, sending a form again on an order, checkout, payment, booking, purchase, banking or account-security page, a click or drag at a point where zptah cannot tell what is there (a blind pointer), a browser rule you wrote to be asked, and any step a web page seems to be steering (a suspected prompt injection, or data taken from another site) still ask you, every time, and it still never types passwords or one-time codes. Every step it approves is written to the activity log.",
        }
    }

    /// The warning shown with [`Self::FullAuto`] and before choosing it.
    pub const FULL_AUTO_WARNING: &'static str = "Text on a web page can trick a Mono into acting (prompt injection). At Full auto it does not ask you first before ordinary sending, posting, uploading, deleting, saving a flow or sending a form again (reload or back onto the answer of a form). Payments, banking sites, password, two-step verification and recovery changes, taking over your own open tab, replacing a saved flow, sending a form again on an order, checkout, payment, booking, purchase, banking or account-security page, clicks at a point where zptah cannot tell what is there (blind pointer), and steps that look page-steered (a suspected prompt injection, or data taken from another site) still ask, but a trick zptah does not recognise could still make it send, post, upload or delete because a page told it to. Use it only with a browser profile kept for this Mono, without your personal or work accounts.";

    /// Whether a card about these categories is answered by the level itself, with no one asked:
    /// at [`Self::FullAuto`] every card except one about money, a change to the account's
    /// security, a rule of the user or a step the page is steering
    /// ([`super::risk::decide::full_auto_asks`]), one on a banking or payment site (whatever
    /// categories the caller found: some cards are built by hand, without the classifier), and
    /// the one about taking over the user's own open tab, which is outside the Mono's profile.
    ///
    /// Sending a form again (a reload, back or forward onto the answer of a POST) is answered
    /// at Full auto unless the target looks like an order, checkout, payment, booking, purchase,
    /// banking or account-security page: the card carries the categories of
    /// [`super::risk::signals::resubmit_risk`] then (`Payment`, `SensitiveSite`,
    /// `AccountSecurity`), which this level never answers.
    ///
    /// A [`Tier::Always`] evaluation is never answered by a level (spec 5, "Always ask is
    /// `Tier::Always`"), so a tab takeover asks at Full auto and a card built without categories
    /// still asks. Two exceptions, both the user's choice of Full auto: an upload
    /// (`browser_upload`, or a drop into a file input or drop zone, both carrying
    /// [`Category::Upload`]), whose file checks (which folders, no dotfiles, credentials or app
    /// data, the size cap, the re-check for a swapped file) run before and after regardless, and
    /// a flow save, whose content checks (no uploads or file paths, no redacted secrets) run
    /// before the card regardless. A grant still never covers either at Act. A flow save that
    /// replaces a flow of the same name and site still asks: it would destroy the user's flow.
    /// A flow save carries the site of what it records (`site_kind`) and the injection, taint and
    /// rule signals of the conversation ([`TrustState::hand_card_signals`]), so it still asks on a
    /// banking or payment site, after a suspected injection, with another site's data or under a
    /// rule of the user.
    pub fn answers_itself(
        self,
        categories: &BTreeSet<Category>,
        facts: &CardFacts,
        tier: Tier,
    ) -> bool {
        self == Self::FullAuto
            && (tier != Tier::Always
                || categories.contains(&Category::Upload)
                || matches!(facts.action, ActionDesc::FlowSave { .. }))
            && facts.site_kind.is_none()
            && !matches!(
                facts.action,
                ActionDesc::TabTransfer { .. } | ActionDesc::FlowSave { replaces: true, .. }
            )
            && !categories
                .iter()
                .any(|c| super::risk::decide::full_auto_asks(*c))
    }

    /// What the app guarantees, shown once under the levels.
    pub const ENFORCEMENT_NOTE: &'static str = "zptah checks every step itself, before it runs and whatever the Mono was told. A payment always asks you, every time.";

    /// The tools a harness must not offer on an Ardia gate at this level: at read only the act
    /// tools and the two gate-only tools (approval request, declared intent), always the tools no
    /// level allows.
    pub fn disabled_tools_ardia(self) -> Vec<&'static str> {
        self.disabled_tools_ardia_for(true)
    }

    /// [`Self::disabled_tools_ardia`] for a system that has (`uploads`) or has not a private
    /// folder for the copies of uploaded files: without one `browser_upload` is disabled at every
    /// level.
    pub fn disabled_tools_ardia_for(self, uploads: bool) -> Vec<&'static str> {
        let mut tools = ALWAYS_BLOCKED_TOOLS.to_vec();
        if !uploads {
            tools.extend(super::ardia::commands::upload_tools());
        }
        if self == Self::ReadOnly {
            tools.extend(super::ardia::commands::denied_at_read_only());
            tools.push(super::defense::DECLARE_TOOL);
        }
        tools
    }
}

/// Whether a risk category needs the user's answer at `level`. At `read-only` nothing that acts is
/// allowed at all (the decision denies it first), so there is nothing to approve; at `act` every
/// category of the classifier asks, unless a live grant covers it (see [`decide`]); at
/// `full-auto` only the categories of [`super::risk::decide::full_auto_asks`] ask (money, a
/// banking or payment site, account security, a user rule, an injection or taint).
pub fn approval_required(level: BrowserLevel, category: Category) -> bool {
    match level {
        BrowserLevel::ReadOnly => false,
        BrowserLevel::Act => true,
        BrowserLevel::FullAuto => super::risk::decide::full_auto_asks(category),
    }
}

// ---- Tiers (spec 7.1) ----

/// What kind of tool a call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Reads; never asks by itself.
    Read,
    /// Acts inside the task unless the classifier finds a risk.
    Act,
    /// Always asks.
    Always,
    /// Not offered and refused by name.
    Refused,
}

impl Tier {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Read => "R",
            Self::Act => "A",
            Self::Always => "K",
            Self::Refused => "X",
        }
    }
}

fn tabs_action(args: &Value) -> &str {
    args["action"].as_str().unwrap_or("list")
}

/// The tier of a tool call (the table of 7.1).
pub fn tier_of(tool: &str, args: &Value) -> Tier {
    match tool {
        "browser_tabs" => match tabs_action(args) {
            "list" | "select" => Tier::Read,
            "new" | "close" | "adopt" | "release" => Tier::Act,
            _ => Tier::Refused,
        },
        "browser_snapshot"
        | "browser_find"
        | "browser_read"
        | "browser_take_screenshot"
        | "browser_wait_for"
        | "browser_mouse_wheel"
        | "browser_declare_intent" => Tier::Read,
        "browser_press_key" => {
            if args["key"].as_str().is_some_and(super::is_scroll_key) {
                Tier::Read
            } else {
                Tier::Act
            }
        }
        "browser_navigate"
        | "browser_navigate_back"
        | "browser_navigate_forward"
        | "browser_click"
        | "browser_type"
        | "browser_fill_form"
        | "browser_select_option"
        | "browser_hover"
        | "browser_drag"
        | "browser_handle_dialog" => Tier::Act,
        "browser_file_upload" | super::gate::APPROVAL_TOOL => Tier::Always,
        _ => Tier::Refused,
    }
}

/// Whether the tool is marked "yes" in the "Read only level" column of 7.1.
pub fn read_only_ok(tool: &str, args: &Value) -> bool {
    match tool {
        "browser_tabs" => matches!(tabs_action(args), "list" | "new" | "select"),
        "browser_navigate" | "browser_navigate_back" | "browser_navigate_forward" => true,
        _ => tier_of(tool, args) == Tier::Read,
    }
}

/// Tools that move through history or only hover: they change no page content, so a broken rules
/// block does not make them ask.
fn is_non_writing(tool: &str) -> bool {
    matches!(
        tool,
        "browser_navigate" | "browser_navigate_back" | "browser_navigate_forward" | "browser_hover"
    )
}

// ---- Typed values ----

/// Whether a typed value is a payment card number. The value is looked at and dropped.
pub fn typed_value_is_card(value: &str) -> bool {
    super::gate::digits_hold_card(value)
}

// ---- The decision ----

/// One action as the gate sees it. Field values are passed only so a card number can be spotted;
/// nothing here is stored.
#[derive(Debug, Clone)]
pub struct Action<'a> {
    pub tool: &'a str,
    /// The tool's arguments (for the tab action, the key and the declared risk).
    pub args: &'a Value,
    /// The element action, for the tools that target one.
    pub kind: Option<ActionKind>,
    pub element: ElementSignals,
    pub form: FormSignals,
    pub page_url: &'a str,
    pub page_title: &'a str,
    pub page_heading: &'a str,
    pub page_vi: bool,
    /// Where a navigation or a new tab goes.
    pub target_url: Option<&'a str>,
    /// The value being typed, if any. Looked at for a card number, never stored.
    pub typed: Option<&'a str>,
    /// `declared_risk` of the call: can only add categories.
    pub declared: BTreeSet<Category>,
    /// Categories the extension found while preparing the action.
    pub ext: BTreeSet<Category>,
}

impl<'a> Action<'a> {
    pub fn new(tool: &'a str, args: &'a Value, page_url: &'a str) -> Self {
        Self {
            tool,
            args,
            kind: None,
            element: ElementSignals::default(),
            form: FormSignals::default(),
            page_url,
            page_title: "",
            page_heading: "",
            page_vi: false,
            target_url: None,
            typed: None,
            declared: declared_risk(tool, args),
            ext: BTreeSet::new(),
        }
    }
}

/// The categories the agent declared in a call. Unknown ids are ignored. For the agent's own
/// `browser_request_approval` the old category names map to the new ones; `other` has no match
/// and becomes `soul_rule` so the call still asks (the card copy is T15's).
pub fn declared_risk(tool: &str, args: &Value) -> BTreeSet<Category> {
    let mut out: BTreeSet<Category> = args["declared_risk"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().and_then(Category::parse))
        .collect();
    if tool == super::gate::APPROVAL_TOOL {
        out.insert(match args["category"].as_str().unwrap_or("") {
            "payment" => Category::Payment,
            "send_message" => Category::SendUnnamed,
            "post_publish" => Category::PostPublic,
            _ => Category::SoulRule,
        });
    }
    out
}

/// The Mono's settings as the gate reads them now.
#[derive(Debug, Clone)]
pub struct Config<'a> {
    pub level: BrowserLevel,
    /// The soul rules in force ([`super::soul_rules::reconcile`]).
    pub rules: &'a Parsed,
}

/// The signals a hand-built card carries ([`TrustState::hand_card_signals`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandSignals {
    /// [`Category::Injection`], [`Category::Tainted`] and [`Category::SoulRule`], as found.
    pub categories: BTreeSet<Category>,
    /// The matching `ask` rule lines (or the rules' error), for the card.
    pub rule: Option<String>,
    /// The first matching `block` rule.
    pub blocked: Option<String>,
}

/// What a hand-built card's act does, for the user's browser rules
/// ([`TrustState::hand_card_signals`]).
#[derive(Debug, Clone)]
pub struct HandAction<'a> {
    pub kind: FactKind,
    /// The element's name or text (empty when there is none).
    pub element_text: &'a str,
    /// The act sends something to the site (a form sent again, a click that submits).
    pub send: bool,
    /// The act sends a POST.
    pub post: bool,
    /// The card's own categories (a resend into a checkout is `Payment`), for category rules.
    pub categories: BTreeSet<Category>,
}

impl HandAction<'_> {
    /// A flow save, matched per address: it acts on no element and sends nothing itself.
    pub fn save() -> Self {
        Self {
            kind: FactKind::Other,
            element_text: "",
            send: false,
            post: false,
            categories: BTreeSet::new(),
        }
    }

    /// A reload, back or forward onto a page that was the answer to a POST: a navigation that
    /// sends the form again.
    pub fn resend(categories: BTreeSet<Category>) -> Self {
        Self {
            kind: FactKind::Navigate,
            element_text: "",
            send: true,
            post: true,
            categories,
        }
    }
}

/// What the gate decided, and what it needs to write the audit row and to apply the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub decision: Decision,
    pub tier: Tier,
    /// Every category found, whether or not a grant covers it.
    pub categories: BTreeSet<Category>,
    /// The registrable domain the action happens on (the key of grants).
    pub site: String,
    /// A short plain reason for the audit row.
    pub reason: String,
}

/// The user's answer to a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    AllowedOnce,
    /// Nobody was asked: the Full auto level approved it ([`BrowserLevel::answers_itself`]).
    /// Never records a grant.
    AutoAllowed,
    /// "Allow in this conversation".
    AllowedTask,
    /// "Always allow in this session": allowed now, and the offer's key is remembered in memory
    /// ([`TrustState::commit_with_session`]). Never touches the grant book.
    AllowedSession,
    Denied,
    Timeout,
}

const MAX_TAINT_TOKENS: usize = 4000;
const MIN_TAINT_TOKEN: usize = 8;

/// What the gate remembers for one conversation of one Mono.
#[derive(Debug)]
pub struct TrustState {
    grants: GrantBook,
    user_messages: Vec<String>,
    /// When each of `user_messages` was written (ms), in step with it.
    user_message_ms: Vec<u64>,
    task_domains: BTreeSet<String>,
    /// Words read from pages in this run, with the domain they came from. Memory only.
    read_tokens: BTreeMap<String, String>,
    injection: bool,
    /// The grant book read once, for a check that evaluates many actions in a row (a flow).
    /// While it is held, [`TrustState::evaluate`] uses it instead of reading the book again.
    grant_snapshot: Option<BTreeMap<String, BTreeSet<Category>>>,
    /// "Always allow in this session" grants. Memory only, never stored, never shared.
    session_grants: SessionGrants,
    /// Where the current run came from. `None` until [`TrustState::begin_run_origin`] sets it:
    /// an unset origin is not the user's own turn (the session box is not offered).
    run_origin: Option<RunOrigin>,
    /// The message that started the current run had text (an empty one is not typed by the user).
    run_has_message: bool,
}

impl TrustState {
    pub fn new(grants: GrantBook) -> Self {
        Self {
            grants,
            user_messages: Vec::new(),
            user_message_ms: Vec::new(),
            task_domains: BTreeSet::new(),
            read_tokens: BTreeMap::new(),
            injection: false,
            grant_snapshot: None,
            session_grants: SessionGrants::default(),
            run_origin: None,
            run_has_message: false,
        }
    }

    /// Reads the grant book once; every [`TrustState::evaluate`] until [`TrustState::release_grants`]
    /// uses that reading.
    pub fn hold_grants(&mut self) {
        self.grant_snapshot = Some(self.grants.snapshot());
    }
    pub fn release_grants(&mut self) {
        self.grant_snapshot = None;
    }

    pub fn grants(&self) -> &GrantBook {
        &self.grants
    }
    pub fn grants_mut(&mut self) -> &mut GrantBook {
        &mut self.grants
    }

    /// A new run of the conversation starts with the user's message. Task domains, user
    /// references and named recipients last for the whole conversation (decision 3); the taint and
    /// injection flag are per run. Grants are not touched: they last across runs.
    ///
    /// This never marks the run as the user's own: the origin resets to unknown, so the session
    /// box of spec 5.1 is not offered and no session grant is honored until the code that starts
    /// the run calls [`TrustState::begin_run_origin`] (fail closed).
    pub fn begin_run(&mut self, user_message: &str) {
        self.read_tokens.clear();
        self.injection = false;
        self.run_origin = None;
        self.run_has_message = !user_message.trim().is_empty();
        // A run that was not started by a message the user typed (an automation, another Mono)
        // brings no words of the user's own.
        if !user_message.trim().is_empty() {
            self.note_user_message(user_message);
        }
    }

    /// [`TrustState::begin_run`], and records where the run came from. A run counts as the local
    /// user's own turn (spec 5.1, condition 4) only when `origin` is [`RunOrigin::Local`] and the
    /// message has text.
    pub fn begin_run_origin(&mut self, user_message: &str, origin: RunOrigin) {
        self.begin_run(user_message);
        self.run_origin = Some(origin);
    }

    /// Whether the current run is the local user's own turn. False until the run origin is set.
    pub fn run_is_local(&self) -> bool {
        self.run_origin == Some(RunOrigin::Local) && self.run_has_message
    }

    /// Whether this run read a page of a domain other than `site` (the tab's registrable domain):
    /// a `read_tokens` entry that came from elsewhere. Computed on demand, never cached; it resets
    /// with `read_tokens` in [`TrustState::begin_run`] and [`TrustState::end_conversation`]. An
    /// empty `site` counts every read as foreign.
    pub fn has_foreign_reads(&self, site: &str) -> bool {
        self.read_tokens.values().any(|from| from != site)
    }

    /// The facts [`offers_session`] reads, computed now.
    pub fn session_context(&self, site: &str, site_kind: Option<SiteCategory>) -> SessionContext {
        SessionContext {
            injection_flagged: self.injection,
            foreign_read: self.has_foreign_reads(site),
            run_origin_local: self.run_is_local(),
            site_kind,
        }
    }

    /// Whether a card of this evaluation carries "Always allow in this session" for `key`.
    pub fn offers_session_for(
        &self,
        key: &SessionKey,
        ev: &Evaluation,
        site_kind: Option<SiteCategory>,
    ) -> bool {
        offers_session(key.class, ev, &self.session_context(&key.site, site_kind))
    }

    /// Whether a live session grant answers this call: the key is held and conditions 2 to 4 of
    /// spec 5.1 hold now (a grant is ignored while an injection is flagged or a foreign read
    /// exists). The caller must have run the address checks first and records a hit as
    /// `AuditDecision::SessionGrant`.
    pub fn session_grant_covers(
        &self,
        key: &SessionKey,
        ev: &Evaluation,
        site_kind: Option<SiteCategory>,
    ) -> bool {
        self.session_grants.contains(key) && self.offers_session_for(key, ev, site_kind)
    }

    pub fn session_grants(&self) -> &SessionGrants {
        &self.session_grants
    }

    /// Ends every session grant (Stop calls this).
    pub fn clear_session_grants(&mut self) {
        self.session_grants.clear();
    }

    /// A message the user typed: its domains become task domains.
    pub fn note_user_message(&mut self, text: &str) {
        self.task_domains.extend(domains_in_text(text));
        self.user_messages.push(text.to_owned());
        self.user_message_ms.push(crate::time::now_ms());
    }

    /// What the user typed in this conversation, for the adopt reference (spec 9.3). With `after`
    /// only messages written after that time (ms) count: a tab the user took back needs words
    /// written after the stop (spec 10a).
    pub fn user_texts(&self, after: Option<u64>) -> Vec<(String, u64)> {
        self.user_messages
            .iter()
            .zip(&self.user_message_ms)
            .filter(|(_, ms)| after.is_none_or(|a| **ms > a))
            .map(|(text, ms)| (text.clone(), *ms))
            .collect()
    }

    /// A domain the user referenced (a tab they dragged into the group, an allowed origin).
    pub fn note_user_domain(&mut self, url_or_domain: &str) {
        let domain = registrable_domain_of(url_or_domain)
            .or_else(|| registrable_domain_of(&format!("https://{url_or_domain}")));
        if let Some(domain) = domain {
            self.task_domains.insert(domain);
        }
    }

    /// A gated open or navigation went through: the gate judged `requested` and the page landed on
    /// `shown`. A site the user named by its bare name is the task and binds that name to it, but
    /// only when the page stayed on the domain the gate judged (a redirect could land anywhere).
    /// This only records what the task names: going to or acting on any other site never asks by
    /// that alone (policy: only risky acts ask). Only the gated navigations call this: a click
    /// that landed somewhere never names a site.
    pub fn note_navigated(&mut self, requested: &str, shown: &str) {
        if let (Some(host), Some(domain), Some(asked)) = (
            host_of(shown),
            registrable_domain_of(shown),
            registrable_domain_of(requested),
        ) {
            if domain == asked
                && !self.task_domains.contains(&domain)
                && names_site_by_bare_name(&self.user_messages, &self.task_domains, &domain, &host)
            {
                self.task_domains.insert(domain);
            }
        }
    }

    /// An injection pattern was found in a page of this run: every risky act and every text typed
    /// into a field asks.
    pub fn flag_injection(&mut self) {
        self.injection = true;
    }

    /// Whether an injection pattern was found in a page of this run.
    pub fn injection_flagged(&self) -> bool {
        self.injection
    }

    /// What a card built by hand (not by [`Self::evaluate`]: a flow save, a form sent again) still
    /// has to carry, so Full auto keeps asking where the classifier would: an injection pattern
    /// found in a page of this run ([`Category::Injection`]), `carried` repeating data read on a
    /// site other than the one of `url` ([`Category::Tainted`]), and the user's browser rules for
    /// `url` ([`Category::SoulRule`], also when the rules have an error). A `block` rule is
    /// returned in [`HandSignals::blocked`].
    ///
    /// `action` is what the act does, so `send`, `post`, `navigate to`, `click "…"` and category
    /// rules match it as they would match the same act through the classifier.
    pub fn hand_card_signals(
        &self,
        rules: &Parsed,
        url: &str,
        carried: &str,
        action: &HandAction<'_>,
    ) -> HandSignals {
        let mut out = HandSignals::default();
        if self.injection {
            out.categories.insert(Category::Injection);
        }
        let site = registrable_domain_of(url).unwrap_or_default();
        if !carried.is_empty() && self.carries_read_data(carried, &site) {
            out.categories.insert(Category::Tainted);
        }
        let mut seen = out.categories.clone();
        seen.extend(action.categories.iter().copied());
        let matched = rules.matching(&ActionFacts {
            kind: action.kind,
            element_text: action.element_text,
            url,
            send: action.send,
            post: action.post,
            categories: &seen,
        });
        out.blocked = matched.blocked;
        if matched.ask {
            out.categories.insert(Category::SoulRule);
            out.rule = Some(matched.lines.join("; "));
        } else if rules.fail_closed() {
            out.categories.insert(Category::SoulRule);
            out.rule = Some("the browser rules have an error".into());
        }
        out
    }

    /// Remembers words of page text read at `url`, to spot them being sent to another site.
    pub fn note_read(&mut self, url: &str, text: &str) {
        let Some(domain) = registrable_domain_of(url) else {
            return;
        };
        for word in text.split(|c: char| c.is_whitespace() || "\"'<>()[],;".contains(c)) {
            if self.read_tokens.len() >= MAX_TAINT_TOKENS {
                break;
            }
            let word = word
                .trim_matches(|c: char| ".:!?".contains(c))
                .to_lowercase();
            let digits = word.chars().filter(char::is_ascii_digit).count();
            if word.chars().count() >= MIN_TAINT_TOKEN || digits >= 6 {
                self.read_tokens
                    .entry(word)
                    .or_insert_with(|| domain.clone());
            }
        }
    }

    /// Whether `text` (typed, or in a URL) repeats something read on a site other than `dest`.
    fn carries_read_data(&self, text: &str, dest: &str) -> bool {
        let text = text.to_lowercase();
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        self.read_tokens.iter().any(|(token, from)| {
            if from == dest {
                return false;
            }
            if text.contains(token.as_str()) {
                return true;
            }
            let token_digits: String = token.chars().filter(char::is_ascii_digit).collect();
            token_digits.len() >= 6 && digits.contains(&token_digits)
        })
    }

    /// What a value the Mono supplies (a flow parameter) would be on `site`, whatever field it
    /// ends up in: a card number is credential entry, and something read on another site is
    /// tainted. The value is looked at and dropped.
    pub fn value_categories(&self, value: &str, site: &str) -> BTreeSet<Category> {
        let mut out = BTreeSet::new();
        if typed_value_is_card(value) {
            out.insert(Category::CredentialEntry);
        }
        if self.carries_read_data(value, site) {
            out.insert(Category::Tainted);
        }
        out
    }

    fn url_carries_read_data(&self, url: &str, dest: &str) -> bool {
        let Ok(parsed) = url::Url::parse(url) else {
            return false;
        };
        let mut carried = String::new();
        carried.push_str(parsed.path());
        for part in [parsed.query(), parsed.fragment()].into_iter().flatten() {
            carried.push(' ');
            carried.push_str(part);
        }
        let decoded: String = url::form_urlencoded::parse(carried.as_bytes())
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(" ");
        self.carries_read_data(&carried, dest) || self.carries_read_data(&decoded, dest)
    }

    fn task_context(&self, a: &Action<'_>) -> TaskContext {
        TaskContext {
            user_messages: self.user_messages.clone(),
            task_domains: self.task_domains.clone(),
            page_url: a.page_url.to_owned(),
            page_title: a.page_title.to_owned(),
            page_heading: a.page_heading.to_owned(),
            page_vi: a.page_vi,
        }
    }

    /// The decision for one call (spec 7.6).
    pub fn evaluate(&self, cfg: &Config<'_>, a: &Action<'_>) -> Evaluation {
        let tier = tier_of(a.tool, a.args);
        let task = self.task_context(a);
        let on_url = a.target_url.unwrap_or(a.page_url);
        let site = registrable_domain_of(on_url).unwrap_or_default();
        if tier == Tier::Refused {
            return Evaluation {
                decision: Decision::Deny(format!("{} is not available in this browser.", a.tool)),
                tier,
                categories: BTreeSet::new(),
                site,
                reason: "tool refused".into(),
            };
        }

        let mut gate: BTreeSet<Category> = BTreeSet::new();
        // The act carries data read on another site.
        let mut taint = false;
        let mut blocked: Option<String> = None;
        let mut kind = FactKind::Other;
        let mut classification = None;

        if let Some(target) = a.target_url {
            kind = FactKind::Navigate;
            // Opening or navigating never asks by itself, whatever the site. Blocked origins are
            // refused before this point. Data read from a page and put in an address goes out to
            // another site: noted here, and it asks only when the act is risky already (below).
            taint |= self.url_carries_read_data(target, &site);
        }

        if let Some(action) = a.kind {
            kind = match action {
                ActionKind::Click => FactKind::Click,
                ActionKind::Type(_) => FactKind::Type,
                ActionKind::Select => FactKind::Select,
                ActionKind::Upload => FactKind::Upload,
            };
            let outcome = gate_categories(action, &a.element, &a.form, &task);
            gate.extend(outcome.categories);
            if let Some(reason) = outcome.blocked {
                blocked = Some(reason.to_owned());
            }
            if matches!(action, ActionKind::Click | ActionKind::Select) {
                classification = Some(element_classification(&a.element, &task));
            }
            if let Some(value) = a.typed {
                if typed_value_is_card(value) {
                    gate.insert(Category::CredentialEntry);
                }
                taint |= self.carries_read_data(value, &site);
            }
        }
        if a.tool == "browser_file_upload" || a.kind == Some(ActionKind::Upload) {
            kind = FactKind::Upload;
            gate.insert(Category::Upload);
        }

        let writes = tier != Tier::Read && !is_non_writing(a.tool);
        // The two warnings that follow an act around ask only where a mistake costs something. Data
        // read on another site, typed into a search box or put in an address, is nothing; it
        // stops a grant only on an act that is risky already (so a grant for it never covers
        // carrying another site's data). After an injection pattern, a risky act and typing text
        // into a field ask (never granted); clicking, scrolling, choosing and paging do not.
        let risky = gate
            .iter()
            .chain(&a.declared)
            .chain(&a.ext)
            .any(|c| is_risky_act(*c));
        // After an injection, an address or a field that carries data read elsewhere is a way to
        // send it out, so it asks too.
        if taint && (risky || self.injection) {
            gate.insert(Category::Tainted);
        }
        if self.injection
            && tier != Tier::Read
            && (risky || matches!(a.kind, Some(ActionKind::Type(_))))
        {
            gate.insert(Category::Injection);
        }

        // Soul rules (7.5).
        let (send, post) = classification
            .as_ref()
            .map_or((false, false), |c| (c.send, c.post));
        let element_text = format!(
            "{} {} {}",
            a.element.name,
            a.element.text,
            a.element.label.as_deref().unwrap_or("")
        );
        let mut soul: BTreeSet<Category> = BTreeSet::new();
        let mut reason = String::new();
        if tier != Tier::Read {
            let facts = ActionFacts {
                kind,
                element_text: &element_text,
                url: on_url,
                send,
                post,
                categories: &gate,
            };
            let matched = cfg.rules.matching(&facts);
            if let Some(line) = matched.blocked {
                blocked.get_or_insert(format!("blocked by your browser rules: {line}"));
            }
            if matched.ask {
                soul.insert(Category::SoulRule);
                reason = format!("soul rule: {}", matched.lines.join("; "));
            }
            if cfg.rules.fail_closed() && writes {
                soul.insert(Category::SoulRule);
                if reason.is_empty() {
                    reason = "the browser rules have an error".into();
                }
            }
        }

        // A tier K action always asks: a grant never covers it.
        let covered = if tier == Tier::Always {
            BTreeSet::new()
        } else if let Some(held) = &self.grant_snapshot {
            held.get(&site).cloned().unwrap_or_default()
        } else {
            self.grants.covered(&site)
        };
        let input = DecisionInput {
            blocked: blocked.as_deref(),
            read_only_level: cfg.level == BrowserLevel::ReadOnly,
            tool_read_ok: read_only_ok(a.tool, a.args),
            gate: &gate,
            declared: &a.declared,
            ext: &a.ext,
            soul: &soul,
            grants: &covered,
        };
        let decision = decide(&input);
        let categories = effective(&input);
        if reason.is_empty() {
            reason = match &decision {
                Decision::Allow => "no risk found".into(),
                Decision::AllowByGrant(_) => "covered by a grant".into(),
                Decision::Ask(_) => "risk found".into(),
                Decision::Deny(why) => why.clone(),
            };
        }
        Evaluation {
            decision,
            tier,
            categories,
            site,
            reason,
        }
    }

    /// Applies the user's answer to an evaluation: "Allow in this conversation" records a grant (never for payment or credential entry, never for a tier K tool). Returns
    /// the categories granted.
    pub fn commit(&mut self, evaluation: &Evaluation, answer: Answer) -> BTreeSet<Category> {
        self.commit_with_session(evaluation, answer, None)
    }

    /// [`TrustState::commit`] for a card that may have carried the session box: `Answer::AllowedSession`
    /// records `offer`'s key in the session grants and nothing else (never the grant book, never
    /// the store). With no offer, or when the conditions of spec 5.1 no longer hold, it records
    /// nothing and the answer acts as "allow once".
    pub fn commit_with_session(
        &mut self,
        evaluation: &Evaluation,
        answer: Answer,
        offer: Option<&SessionOffer>,
    ) -> BTreeSet<Category> {
        if answer == Answer::AllowedSession {
            if let Some(offer) = offer {
                if self.offers_session_for(&offer.key, evaluation, None) {
                    self.session_grants.grant(offer.key.clone());
                }
            }
            return BTreeSet::new();
        }
        if !matches!(answer, Answer::AllowedOnce | Answer::AllowedTask) {
            return BTreeSet::new();
        }
        if answer == Answer::AllowedTask && evaluation.tier != Tier::Always {
            let grantable: BTreeSet<Category> = evaluation
                .categories
                .iter()
                .copied()
                .filter(|c| !never_granted(*c))
                .collect();
            return self.grants.grant(&evaluation.site, &grantable);
        }
        BTreeSet::new()
    }

    /// The overlay's Stop, or the user taking the task back, for one site: the Mono's grants for
    /// it end in every conversation.
    pub fn take_back(&mut self, site: &str) {
        self.grants.end_site_everywhere(site);
        self.session_grants.clear();
    }

    /// The conversation closed or was cleared: every grant of it ends, and so does the memory of
    /// what the user approved.
    pub fn end_conversation(&mut self) {
        self.grants.end_conversation();
        self.session_grants.clear();
        self.run_origin = None;
        self.run_has_message = false;
        self.task_domains.clear();
        self.user_messages.clear();
        self.user_message_ms.clear();
        self.read_tokens.clear();
        self.injection = false;
    }
}

#[cfg(test)]
mod tests;
