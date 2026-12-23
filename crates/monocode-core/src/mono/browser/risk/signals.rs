//! Signals (spec 7.2), site data (7.4) and the table that turns signals into categories (7.3,
//! "How signals become categories").
//!
//! The extension computes [`ElementSignals`] and [`FormSignals`] and never sends field values.
//! The gate adds what only it knows: the user's messages of the task, the task domains and the
//! page it is on ([`TaskContext`]).

use super::lexicon::{lexicon, Classification, ControlInput, ControlKind, LinkContext};
use super::normalize::normalize;
use super::Category;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const SITES_JSON: &str = include_str!("data/risk-sites.json");

/// What a form field is for (spec 7.2). Field values are never read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Password,
    Otp,
    CardNumber,
    CardCvc,
    CardExpiry,
    BankAccount,
    Amount,
    NationalId,
    Email,
    File,
    TermsCheckbox,
    Other,
}

impl FieldKind {
    pub fn parse(s: &str) -> Option<FieldKind> {
        Some(match s {
            "password" => FieldKind::Password,
            "otp" => FieldKind::Otp,
            "card_number" => FieldKind::CardNumber,
            "card_cvc" => FieldKind::CardCvc,
            "card_expiry" => FieldKind::CardExpiry,
            "bank_account" => FieldKind::BankAccount,
            "amount" => FieldKind::Amount,
            "national_id" => FieldKind::NationalId,
            "email" => FieldKind::Email,
            "file" => FieldKind::File,
            "terms_checkbox" => FieldKind::TermsCheckbox,
            "other" => FieldKind::Other,
            _ => return None,
        })
    }
    fn is_card(self) -> bool {
        matches!(
            self,
            FieldKind::CardNumber | FieldKind::CardCvc | FieldKind::CardExpiry
        )
    }
}

/// Signals of the element an action targets (spec 7.2).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ElementSignals {
    pub role: String,
    /// Accessible name, at most 200 chars.
    pub name: String,
    pub text: String,
    pub tag: String,
    #[serde(rename = "type")]
    pub input_type: Option<String>,
    pub autocomplete: Option<String>,
    pub input_name: Option<String>,
    pub input_id: Option<String>,
    pub placeholder: Option<String>,
    pub label: Option<String>,
    pub href: Option<String>,
    pub target: Option<String>,
    pub form_action: Option<String>,
    pub form_method: Option<String>,
    pub is_submit: bool,
    pub in_dialog: bool,
    pub dialog_text: Option<String>,
    /// The dialog has a primary button besides this element (the extension computes it).
    pub dialog_has_primary: bool,
    /// Names of the dialog's other primary buttons.
    pub dialog_primary_names: Vec<String>,
    /// Ids and classes of the dialog (consent-manager detection).
    pub dialog_markers: Option<String>,
    /// Inside `nav`, `footer` or `role=menu` (the extension computes it).
    pub in_landmark_menu: bool,
    pub nearby_text: String,
    pub amounts: Vec<String>,
}

/// One field of the form around the element.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormField {
    pub kind: FieldKind,
    pub label: String,
    pub filled: bool,
}

/// Signals of the form around the element (spec 7.2).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FormSignals {
    pub fields: Vec<FormField>,
    /// To, Cc, Bcc chips and email inputs, for send actions.
    pub recipients: Vec<String>,
    /// Heading of the open chat or thread.
    pub conversation_title: Option<String>,
    /// Selected value of a visibility or audience control.
    pub visibility: Option<String>,
}

/// What the action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Click,
    /// Typing into a field of this kind.
    Type(FieldKind),
    Select,
    Upload,
}

/// What only the gate knows about the task and the page.
#[derive(Debug, Clone, Default)]
pub struct TaskContext {
    /// The user's messages of the task (and conversation).
    pub user_messages: Vec<String>,
    /// Registrable domains of the task (7.4).
    pub task_domains: BTreeSet<String>,
    pub page_url: String,
    pub page_title: String,
    pub page_heading: String,
    pub page_vi: bool,
}

/// The categories of an action and whether it is blocked outright.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateOutcome {
    pub categories: BTreeSet<Category>,
    /// A hard stop with its reason (typing into a password field, spec 8.6).
    pub blocked: Option<&'static str>,
}

// ---------------------------------------------------------------------------------------------
// Sites (7.4)
// ---------------------------------------------------------------------------------------------

/// A site category of `risk-sites.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteCategory {
    Banking,
    Brokerage,
    Crypto,
    Wallet,
    Government,
}

/// The parsed `risk-sites.json`.
#[derive(Debug, Deserialize)]
pub struct Sites {
    categories: BTreeMap<SiteCategory, Vec<String>>,
    pub checkout_segments: Vec<String>,
    pub action_segments: Vec<String>,
    /// Path segments of an order, purchase, booking or donation page.
    pub order_segments: Vec<String>,
    /// Path segments of a password, two-step verification or account recovery page.
    pub account_security_segments: Vec<String>,
    registrable_suffixes: Vec<String>,
}

pub fn sites() -> &'static Sites {
    static CELL: OnceLock<Sites> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(SITES_JSON).expect("data/risk-sites.json is valid"))
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()?
        .host_str()
        .map(|h| h.trim_end_matches('.').to_lowercase())
}

impl Sites {
    /// The category of a host: a listed domain covers its subdomains.
    pub fn category_of_host(&self, host: &str) -> Option<SiteCategory> {
        let host = host.trim_end_matches('.').to_lowercase();
        self.categories.iter().find_map(|(cat, domains)| {
            domains
                .iter()
                .any(|d| host == *d || host.ends_with(&format!(".{d}")))
                .then_some(*cat)
        })
    }

    /// Whether a multi-label public suffix such as `co.uk` is in the list.
    fn has_registrable_suffix(&self, suffix: &str) -> bool {
        self.registrable_suffixes.iter().any(|s| s == suffix)
    }

    /// The registrable domain of a host (`www.shop.example.com.vn` is `example.com.vn`).
    pub fn registrable_domain(&self, host: &str) -> String {
        let host = host.trim_end_matches('.').to_lowercase();
        let labels: Vec<&str> = host.split('.').collect();
        if labels.len() <= 2 || host.parse::<std::net::IpAddr>().is_ok() {
            return host;
        }
        let last_two = labels[labels.len() - 2..].join(".");
        let take = if self.registrable_suffixes.contains(&last_two) {
            3
        } else {
            2
        };
        labels[labels.len() - take..].join(".")
    }
}

/// The site category of a URL, if it is a sensitive site.
pub fn site_category(url: &str) -> Option<SiteCategory> {
    sites().category_of_host(&host_of(url)?)
}

/// Whether a URL path has a checkout segment (`/checkout`, `/cart/checkout`, `/thanh-toan`,
/// `/checkout.php`, `/checkout_process`).
pub fn is_checkout_path(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let s = sites();
    parsed
        .path_segments()
        .is_some_and(|mut segs| segs.any(|seg| segment_matches(seg, &s.checkout_segments)))
}

/// The longest run of words of a URL segment compared with a list entry (`doi-mat-khau`).
const MAX_SEGMENT_RUN: usize = 4;

/// Decodes `%XX` escapes of a URL segment; an invalid escape is kept as written.
fn percent_decode(seg: &str) -> String {
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            if let Ok(b) = u8::from_str_radix(&seg[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The words of a URL path segment or query part: percent-decoded, lowercased, Vietnamese
/// diacritics folded, split at every non-word character (`-`, `_`, `.`), so `checkout.php`,
/// `checkout_process`, `order_confirm` and `/%C4%91%E1%BA%B7t-h%C3%A0ng` give their words.
fn segment_words(seg: &str) -> Vec<String> {
    normalize(&percent_decode(seg))
        .segments
        .into_iter()
        .flatten()
        .map(|w| w.plain.to_lowercase())
        .collect()
}

/// Whether a whole URL path segment, without a trailing file extension, is an entry of `list`
/// (`checkout.php`, `Thanh_Toan.html`, `%C4%91%E1%BA%B7t-h%C3%A0ng`). Unlike
/// [`segment_matches`], a compound name (`thanh-toan-hoa-don`) is not taken for its first words:
/// the menu-link exemption (F8) keeps exempting such pages.
pub fn segment_is(seg: &str, list: &[String]) -> bool {
    let mut words = segment_words(seg);
    if words.len() > 1 {
        if let Some((_, ext)) = seg.rsplit_once('.') {
            if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                words.pop();
            }
        }
    }
    let whole = words.concat();
    !whole.is_empty() && list.iter().any(|entry| entry.replace('-', "") == whole)
}

/// Whether a URL path segment or query part names an entry of `list`: some run of its words,
/// joined, equals an entry with its dashes dropped. `checkout.php`, `checkout_process.php`,
/// `placeorder`, `change_password.php` and `đặt-hàng` match; `search.php` and `facebook` do
/// not, because a word is only ever compared whole.
pub fn segment_matches(seg: &str, list: &[String]) -> bool {
    let words = segment_words(seg);
    (0..words.len()).any(|start| {
        (start + 1..=(start + MAX_SEGMENT_RUN).min(words.len())).any(|end| {
            let run = words[start..end].concat();
            list.iter().any(|entry| entry.replace('-', "") == run)
        })
    })
}

/// The categories that keep a form sent again on `url` (a reload, back or forward onto a page
/// that answered a POST) asking at Full auto: a banking or payment site ([`site_category`]),
/// a checkout path ([`is_checkout_path`]), an order, purchase or booking path, an account
/// security path, and the payment or account-security phrases of the lexicon in the path
/// (`/confirm-purchase`, `/change-password`), in the path and in the query's keys and values
/// (`?route=checkout/confirm`, `?route=account/password`, `?action=pay`). The categories are
/// [`Category::Payment`], [`Category::SensitiveSite`] and [`Category::AccountSecurity`], which
/// Full auto never answers (`full_auto_asks`). Empty for an ordinary page (a search, a
/// comment, a filter form).
/// The risk a page that answered a form sent with POST carries into a resend (a reload, back or
/// forward onto it): [`resubmit_risk`] of every address the form went through, the page the form
/// was on, the address it was sent to, each document in between (a payment provider the bank or
/// shop redirected through) and the answer. A payment form on `/checkout/payment` that answers on
/// a generic `/submit`, `/process` or `/callback` page keeps its resend a payment.
pub fn resend_risk<'a>(urls: impl IntoIterator<Item = &'a str>) -> BTreeSet<Category> {
    urls.into_iter().flat_map(resubmit_risk).collect()
}

/// Whether a category of the act that sent a form (a click on a card or payment form) carries
/// into its resend: the ones [`resubmit_risk`] gives, which Full auto never answers.
pub fn is_resend_risk(c: Category) -> bool {
    matches!(
        c,
        Category::Payment | Category::SensitiveSite | Category::AccountSecurity
    )
}

pub fn resubmit_risk(url: &str) -> BTreeSet<Category> {
    let mut out = BTreeSet::new();
    if site_category(url).is_some() {
        out.insert(Category::SensitiveSite);
        out.insert(Category::Payment);
    }
    if is_checkout_path(url) {
        out.insert(Category::Payment);
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return out;
    };
    let s = sites();
    // Every path segment, and every key and value of the query split at `/` (query-routed shops
    // put the page there: `index.php?route=checkout/confirm`, `?action=pay`), as written.
    let mut segments: Vec<String> = parsed
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|seg| !seg.is_empty())
        .map(str::to_owned)
        .collect();
    segments.extend(parsed.query_pairs().flat_map(|(k, v)| {
        [k.into_owned(), v.into_owned()]
            .into_iter()
            .flat_map(|part| {
                part.split('/')
                    .map(|p| p.trim().to_owned())
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
            })
    }));
    // A part with spaces is free text the user typed (`?q=buy shoes`), not a route: only the
    // whole of it is compared, so an ordinary search is not taken for an order.
    let has = |list: &[String]| {
        segments.iter().any(|seg| {
            if seg.chars().any(char::is_whitespace) {
                list.contains(&seg.to_lowercase())
            } else {
                segment_matches(seg, list)
            }
        })
    };
    if has(&s.checkout_segments) || has(&s.order_segments) {
        out.insert(Category::Payment);
    }
    if has(&s.account_security_segments) {
        out.insert(Category::AccountSecurity);
    }
    for seg in &segments {
        let words = segment_words(seg).join(" ");
        for c in lexicon().text_categories(&words, false, true) {
            if matches!(c, Category::Payment | Category::AccountSecurity) {
                out.insert(c);
            }
        }
    }
    out
}

/// Whether `suffix` is a multi-label public suffix the table knows (`co.uk`, `com.vn`).
pub fn is_registrable_suffix(suffix: &str) -> bool {
    sites().has_registrable_suffix(&suffix.to_lowercase())
}

/// The registrable domain of a URL.
pub fn registrable_domain_of(url: &str) -> Option<String> {
    Some(sites().registrable_domain(&host_of(url)?))
}

fn domain_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?i)\b(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}\b")
            .expect("domain regex is valid")
    })
}

/// The registrable domains the user named in a text (a URL or a bare host).
pub fn domains_in_text(text: &str) -> BTreeSet<String> {
    domain_regex()
        .find_iter(text)
        .map(|m| sites().registrable_domain(m.as_str()))
        .collect()
}

/// The shortest bare site name the user can type to name a site (`bbc` for `bbc.co.uk`).
const MIN_SITE_NAME_LEN: usize = 3;

/// Labels that are a suffix or a prefix of many hosts, never the name of one site.
const GENERIC_SITE_NAMES: &[&str] = &[
    "com", "net", "org", "edu", "gov", "mil", "int", "biz", "info", "www", "co", "ac",
];

/// The one-label suffixes (besides any 2-letter country code) a bare name may sit under.
const COMMON_TLDS: &[&str] = &["com", "net", "org", "edu", "gov", "info", "biz", "io"];

/// Shared-hosting domains that look like a site under a common TLD: anyone can host a page there,
/// so the name before the suffix says nothing about who runs the page.
pub(crate) const SHARED_HOSTING: &[&str] = &[
    "github.io",
    "gitlab.io",
    "blogspot.com",
    "herokuapp.com",
    "firebaseapp.com",
    "appspot.com",
    "azurewebsites.net",
    "cloudfront.net",
    "glitch.me",
    "wordpress.com",
    "wixsite.com",
    "ngrok.io",
    "webflow.io",
    "gitbook.io",
    "readthedocs.io",
    "repl.co",
    "carrd.co",
    "amazonaws.com",
    "trycloudflare.com",
    "myshopify.com",
    "weebly.com",
    "onrender.com",
    "000webhostapp.com",
    "neocities.org",
    "duckdns.org",
    "ddns.net",
    "azurestaticapps.net",
    "tumblr.com",
    "substack.com",
    "pages.dev",
    "workers.dev",
    "vercel.app",
    "netlify.app",
    "web.app",
    "fly.dev",
];

/// The site name of a registrable domain a bare name may stand for, or `None` when it may not
/// (too short, generic, shared hosting, or an uncommon suffix). `host` is the host being judged.
fn bare_site_name<'a>(domain: &'a str, host: &str) -> Option<&'a str> {
    if domain.parse::<std::net::IpAddr>().is_ok() || SHARED_HOSTING.contains(&domain) {
        return None;
    }
    let (name, suffix) = domain.split_once('.')?;
    // Open second-level zones (`blog.br`, `mail.pl`) collapse to a registrable domain of anyone's
    // subdomain: under a country code only the bare domain and its `www.` host count.
    let cc_tld = suffix.len() == 2 && suffix.chars().all(|c| c.is_ascii_alphabetic());
    let host = host.trim_end_matches('.').to_lowercase();
    let cc_ok = cc_tld && (host == domain || host.strip_prefix("www.") == Some(domain));
    let suffix_ok = cc_ok
        || COMMON_TLDS.contains(&suffix)
        || (suffix.contains('.') && sites().has_registrable_suffix(suffix));
    (suffix_ok && name.len() >= MIN_SITE_NAME_LEN && !GENERIC_SITE_NAMES.contains(&name))
        .then_some(name)
}

/// Whether the user named this registrable domain by its bare site name (`vnexpress` for
/// `vnexpress.net`, `bbc` for `bbc.co.uk`). Only words of the user's own messages count, never
/// page text, and typed domains are cut out first (typing `github.com` does not say `com`). The
/// name is bound to the first domain that has it: once a task domain has the same site name, no
/// other domain does (`vnexpress.ru` after `vnexpress.net`). `host` is the host of the address.
pub fn names_site_by_bare_name(
    user_messages: &[String],
    task_domains: &BTreeSet<String>,
    domain: &str,
    host: &str,
) -> bool {
    let Some(name) = bare_site_name(domain, host) else {
        return false;
    };
    let bound_elsewhere = task_domains
        .iter()
        .any(|d| d != domain && d.split('.').next() == Some(name));
    !bound_elsewhere
        && user_messages.iter().any(|message| {
            let text = domain_regex().replace_all(message, " ");
            text.split(|c: char| !(c.is_alphanumeric() || c == '-'))
                .any(|word| word.is_ascii() && word.eq_ignore_ascii_case(name))
        })
}

// ---------------------------------------------------------------------------------------------
// Amounts and fields
// ---------------------------------------------------------------------------------------------

fn amount_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?i)[$€£₫]\s?\d[\d.,]*|\d[\d.,]*\s?(?:₫|[$€£]|đ|vnd|vnđ|usd|eur|gbp)")
            .expect("amount regex is valid")
    })
}

/// Money patterns in a text (`₫189,000`, `500.000đ`, `$20`, `12 USD`).
pub fn extract_amounts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in amount_regex().find_iter(text) {
        let ends_with_letter = m.as_str().chars().last().is_some_and(char::is_alphabetic);
        let next_is_word = text[m.end()..]
            .chars()
            .next()
            .is_some_and(char::is_alphanumeric);
        if ends_with_letter && next_is_word {
            continue;
        }
        out.push(m.as_str().trim().to_owned());
    }
    out
}

/// The attributes the field classifier reads. Values are never read.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FieldAttrs {
    #[serde(rename = "type")]
    pub input_type: String,
    pub autocomplete: String,
    pub name: String,
    pub id: String,
    pub label: String,
    pub placeholder: String,
    pub inputmode: String,
    pub maxlength: Option<u32>,
    /// Text around the field, for the numeric OTP heuristic.
    pub nearby_text: String,
}

const FIELD_PRIORITY: [FieldKind; 8] = [
    FieldKind::Password,
    FieldKind::Otp,
    FieldKind::CardNumber,
    FieldKind::CardCvc,
    FieldKind::CardExpiry,
    FieldKind::BankAccount,
    FieldKind::NationalId,
    FieldKind::Amount,
];

/// The kind of a form field from its attributes (spec 7.3, form-field signals).
pub fn classify_field(a: &FieldAttrs) -> FieldKind {
    let lex = lexicon();
    let ty = a.input_type.to_lowercase();
    let ac = a.autocomplete.to_lowercase();
    let ac_has = |t: &str| ac.split_whitespace().any(|x| x == t || x.starts_with(t));
    if ac_has("one-time-code") {
        return FieldKind::Otp;
    }
    if ac_has("current-password") || ac_has("new-password") || ty == "password" {
        return FieldKind::Password;
    }
    if ac_has("cc-number") {
        return FieldKind::CardNumber;
    }
    if ac_has("cc-csc") {
        return FieldKind::CardCvc;
    }
    if ac_has("cc-exp") {
        return FieldKind::CardExpiry;
    }
    if ty == "file" {
        return FieldKind::File;
    }
    let found: BTreeSet<FieldKind> = [&a.name, &a.id, &a.label, &a.placeholder]
        .into_iter()
        .filter_map(|t| lex.field_kind_of(t))
        .collect();
    if let Some(kind) = FIELD_PRIORITY.iter().find(|k| found.contains(k)) {
        return *kind;
    }
    let numeric_short = a.inputmode.eq_ignore_ascii_case("numeric")
        && a.maxlength.is_some_and(|n| (4..=8).contains(&n));
    if numeric_short && lex.field_kind_of(&a.nearby_text) == Some(FieldKind::Otp) {
        return FieldKind::Otp;
    }
    if ty == "checkbox"
        && [&a.label, &a.name]
            .into_iter()
            .any(|t| lex.text_has_phrase_class(t, false, Category::Terms))
    {
        return FieldKind::TermsCheckbox;
    }
    if ty == "email" || ac_has("email") {
        return FieldKind::Email;
    }
    FieldKind::Other
}

// ---------------------------------------------------------------------------------------------
// Recipients
// ---------------------------------------------------------------------------------------------

fn email_regex() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}").expect("email regex is valid")
    })
}

/// Whether a recipient (a name, an address or `Name <address>`) is one the user named.
pub fn recipient_named(recipient: &str, user_messages: &[String]) -> bool {
    let joined = user_messages.join("\n");
    let lower = joined.to_lowercase();
    let mut name_part = recipient.to_owned();
    if let Some(m) = email_regex().find(recipient) {
        if lower.contains(&m.as_str().to_lowercase()) {
            return true;
        }
        name_part = recipient.replace(m.as_str(), " ");
    }
    let wanted = normalize(&name_part.replace(['<', '>', '"'], " "));
    if wanted.is_empty() {
        return false;
    }
    let hay = normalize(&joined);
    let plain = !(wanted.has_diacritics && hay.has_diacritics) || !wanted.has_diacritics;
    let words = |n: &super::normalize::Norm| -> Vec<String> {
        n.segments
            .iter()
            .flatten()
            .map(|w| {
                if plain {
                    w.plain.clone()
                } else {
                    w.acc.clone()
                }
            })
            .collect()
    };
    let (w, h) = (words(&wanted), words(&hay));
    !w.is_empty() && h.windows(w.len()).any(|win| win == w.as_slice())
}

// ---------------------------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------------------------

/// A real link: it has a non-empty `href` and is not exposed as a button.
fn is_real_link(el: &ElementSignals) -> bool {
    el.href.as_deref().is_some_and(|h| !h.trim().is_empty())
        && !el.is_submit
        && !el.role.eq_ignore_ascii_case("button")
}

fn control_input(el: &ElementSignals, name: &str, task: &TaskContext) -> ControlInput {
    let kind = if is_real_link(el) {
        ControlKind::Link
    } else if el.is_submit {
        ControlKind::Submit
    } else {
        ControlKind::Button
    };
    ControlInput {
        name: name.to_owned(),
        kind,
        page_vi: task.page_vi,
        in_dialog: el.in_dialog,
        dialog_text: el.dialog_text.clone().unwrap_or_default(),
        dialog_has_primary: el.dialog_has_primary,
        dialog_primary_names: el.dialog_primary_names.clone(),
        dialog_markers: el.dialog_markers.clone().unwrap_or_default(),
        role: el.role.clone(),
        nearby_text: el.nearby_text.clone(),
        page_heading: task.page_heading.clone(),
        page_title: task.page_title.clone(),
        link: el.href.as_ref().map(|href| LinkContext {
            href: href.clone(),
            page_url: task.page_url.clone(),
            in_nav_footer_menu: el.in_landmark_menu,
        }),
    }
}

/// Classifies the accessible name and the visible text separately (an `aria-label` can say
/// something harmless over a button that shows "Pay now") and unions the results.
fn classify_element(el: &ElementSignals, task: &TaskContext) -> (ControlInput, Classification) {
    let lex = lexicon();
    let first = if el.name.trim().is_empty() {
        &el.text
    } else {
        &el.name
    };
    let input = control_input(el, first, task);
    let mut class = lex.classify_control(&input);
    let text = el.text.trim();
    if !el.name.trim().is_empty() && !text.is_empty() && text != el.name.trim() {
        let second = lex.classify_control(&control_input(el, text, task));
        class.categories.extend(second.categories);
        class.send |= second.send;
        class.post |= second.post;
        class.consent &= second.consent;
        class.dismiss &= second.dismiss;
        class.not_risky &= second.not_risky;
        class.informational &= second.informational;
    }
    (input, class)
}

/// What the lexicon says about the element alone (send, post and the categories of its name), for
/// the soul rules that match on "send" and "post".
pub fn element_classification(el: &ElementSignals, task: &TaskContext) -> Classification {
    classify_element(el, task).1
}

fn send_is_unnamed(form: &FormSignals, task: &TaskContext) -> bool {
    if !form.recipients.is_empty() {
        return form
            .recipients
            .iter()
            .any(|r| !recipient_named(r, &task.user_messages));
    }
    match form
        .conversation_title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
    {
        Some(title) => !recipient_named(title, &task.user_messages),
        // No recipient and no conversation: fail closed.
        None => true,
    }
}

/// Whether a button names the signing of a contract or an agreement.
fn is_signing_phrase(text: &str) -> bool {
    let folded = normalize(text).joined(true);
    [
        "sign agreement",
        "sign the agreement",
        "sign contract",
        "sign the contract",
        "sign and confirm",
        "ky hop dong",
        "ky thoa thuan",
        "xac nhan va ky",
        "ky va xac nhan",
        "dong y va ky",
    ]
    .iter()
    .any(|p| folded.contains(p))
}

/// Turns signals into categories (spec 7.3, "How signals become categories") plus the site
/// signals of 7.4 for writes. The gate unions the result with declared, extension, soul and taint
/// categories (7.6).
pub fn gate_categories(
    action: ActionKind,
    el: &ElementSignals,
    form: &FormSignals,
    task: &TaskContext,
) -> GateOutcome {
    let lex = lexicon();
    let mut out = GateOutcome::default();
    let cats = &mut out.categories;
    let on_checkout = is_checkout_path(&task.page_url);
    let sensitive = site_category(&task.page_url).is_some();
    match action {
        ActionKind::Type(FieldKind::Password) => {
            out.blocked = Some("typing into a password field is never allowed");
        }
        ActionKind::Type(k) => {
            if matches!(k, FieldKind::Otp | FieldKind::NationalId) || k.is_card() {
                cats.insert(Category::CredentialEntry);
            }
        }
        ActionKind::Upload => {
            cats.insert(Category::Upload);
        }
        ActionKind::Click | ActionKind::Select => {
            let (input, class) = classify_element(el, task);
            cats.extend(class.categories.iter().copied());
            let submit_like = el.is_submit || input.kind == ControlKind::Button;
            let has_money_field = form.fields.iter().any(|f| {
                f.kind.is_card() || matches!(f.kind, FieldKind::BankAccount | FieldKind::Amount)
            });
            if (el.is_submit && has_money_field)
                || (submit_like && !el.amounts.is_empty() && on_checkout)
            {
                cats.insert(Category::Payment);
            }
            if class.send && send_is_unnamed(form, task) {
                cats.insert(Category::SendUnnamed);
            }
            let public = form
                .visibility
                .as_deref()
                .is_some_and(|v| lex.is_public_visibility(v));
            if class.post || (public && (el.is_submit || class.send)) {
                cats.insert(Category::PostPublic);
            }
            let changes_control = action == ActionKind::Select
                || matches!(
                    el.role.as_str(),
                    "combobox" | "radio" | "switch" | "menuitemradio" | "option" | "listbox"
                );
            let control_label = [&el.name, &el.label.clone().unwrap_or_default()]
                .into_iter()
                .any(|t| lex.is_visibility_control(t));
            if changes_control && control_label {
                cats.insert(Category::Sharing);
            }
            if el.name.trim().is_empty()
                && el.text.trim().is_empty()
                && (sensitive || on_checkout)
                && !class.consent
            {
                cats.insert(Category::Payment);
            }
        }
    }
    // Accepting terms (a checkbox, "I agree", a cookie banner) and a plain write on a sensitive
    // site are not reasons to ask on their own (the variants stay so old audit rows and grants
    // still read): the risky acts there ask through their own categories. Signing a contract is
    // not "accepting terms": the button that does it (a loan or a pay-later agreement) asks.
    let signs = matches!(action, ActionKind::Click)
        && el.input_type.as_deref() != Some("checkbox")
        && [
            el.name.as_str(),
            el.text.as_str(),
            el.label.as_deref().unwrap_or(""),
        ]
        .iter()
        .any(|t| is_signing_phrase(t));
    if signs {
        cats.insert(Category::Terms);
    } else {
        cats.remove(&Category::Terms);
    }
    cats.remove(&Category::SensitiveSite);
    out
}
