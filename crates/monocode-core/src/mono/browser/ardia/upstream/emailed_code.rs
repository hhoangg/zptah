//! `browser_fill_emailed_code` (#365): at Full auto only, moves the one-time code of a mail the
//! Mono opened in this conversation into the one-time code field of the site that sent it.
//!
//! The call names two places, never a value: `ref`, the code field on the current tab, and
//! `mail_tab`, the tab with the open mail. zptah reads the mail, checks it and types the code like
//! a vault value (on stdin, scrubbed from every later result). What has to hold:
//!
//! * the level is Full auto, also after a card;
//! * the Mono sent a form of the same site in this conversation in the last [`WINDOW_MS`], and no
//!   such form was a payment or an account-security one;
//! * the page is https and not a banking, payment, government, checkout, password, two-step
//!   verification or recovery page, not one that lets a device, an app or another account in
//!   ([`text`]), and not the sign-in of a mailbox ([`MAILBOXES`]);
//! * the mail came after that form and is not about one of those either;
//! * the sender is of the same site as the page. The sender is the address the mail site shows in
//!   the header of the message, never text of the mail. Only Gmail's header is known; for any other
//!   mail site, or when the header, the time or the page can not be read, the user is asked with a
//!   card (credential entry: at every level, never granted, answered on the computer only). A
//!   sender that is of another site is refused: no card offers it.
//!
//! Page and mail text only ever refuses or asks here: nothing in it can allow a step. A trusted
//! site changes none of these checks (trusting a page says nothing about whose code it is).
use super::act::{build_plan, Plan};
use super::fresh;
use super::page::{self, PageContext};
use super::read::Read;
use super::*;
use crate::mono::browser::copy::ActionDesc;
use crate::mono::browser::risk::lexicon::lexicon;
use crate::mono::browser::risk::normalize::normalize;
use crate::mono::browser::risk::signals::{
    host_of, is_registrable_suffix, is_resend_risk, resubmit_risk, site_category, sites, FieldKind,
    SHARED_HOSTING,
};
use crate::mono::browser::trust::Evaluation;
use regex::Regex;

mod text;
pub(super) use text::scrub_code;
use text::LetsIn;

pub(super) const TOOL: &str = "browser_fill_emailed_code";

/// How long after the form was sent its code may still be typed, and the mail may still arrive.
const WINDOW_MS: u64 = 15 * 60 * 1000;
/// How much earlier than the form the mail may be: two clocks are compared.
const CLOCK_SLACK_MS: u64 = 30 * 1000;
/// Forms remembered per conversation.
const MAX_REQUESTS: usize = 50;
const MAX_MAIL: usize = 20_000;

/// The host of the one mail site whose message header is known.
const GMAIL_HOST: &str = "mail.google.com";

/// Sites a mailbox is signed in to: a code is never typed there (whoever holds the mailbox holds
/// every other account). They also host pages anyone can make (forms, documents).
const MAILBOXES: [&str; 32] = [
    "google.com",
    "gmail.com",
    "googlemail.com",
    "live.com",
    "outlook.com",
    "hotmail.com",
    "office.com",
    "office365.com",
    "microsoft.com",
    "microsoftonline.com",
    "yahoo.com",
    "aol.com",
    "icloud.com",
    "apple.com",
    "proton.me",
    "protonmail.com",
    "zoho.com",
    "zoho.eu",
    "fastmail.com",
    "yandex.com",
    "yandex.ru",
    "mail.ru",
    "gmx.com",
    "gmx.net",
    "gmx.de",
    "web.de",
    "mail.com",
    "tuta.com",
    "qq.com",
    "163.com",
    "naver.com",
    "hey.com",
];

/// Reads the newest open message of Gmail. Fixed: no part of it comes from the Mono or the page,
/// and it runs with `eval --isolated`. The sender is the `email` attribute Gmail puts on the name
/// in the header of the message (`.gD`); everything inside a mail body (`.a3s`) is left out of the
/// search, so a mail can not name its own sender. `id` is Gmail's id of the message, whose high
/// bits are the time Gmail got it.
pub const GMAIL_SCRIPT: &str = r#"JSON.stringify((function(){var q=function(r,s){return Array.prototype.slice.call(r.querySelectorAll(s))};var inBody=function(e){return !!(e.parentElement&&e.parentElement.closest(".a3s"))};var all=q(document,"[data-legacy-message-id]").filter(function(m){return !inBody(m)&&!m.matches(".a3s")&&!!m.querySelector(".a3s")&&m.getClientRects().length>0});var m=all[all.length-1];var h=document.querySelector("h2.hP");if(!m)return{url:location.href,open:false};var b=q(m,".a3s").filter(function(e){return !inBody(e)})[0];return{url:location.href,open:true,id:m.getAttribute("data-legacy-message-id"),from:q(m,".gD[email]").filter(function(e){return !inBody(e)}).map(function(e){return e.getAttribute("email")}),subject:h?h.innerText.slice(0,300):"",body:b?b.innerText.slice(0,20000):""}})())"#;

/// A form the Mono sent, which may have made the site send a code.
#[derive(Clone, Debug)]
pub(super) struct SentForm {
    host: String,
    /// When it was sent (before the command ran).
    at_ms: u64,
    /// It was a payment, a password or a recovery form.
    excluded: bool,
    /// Sent by a click at a point or a flow: zptah did not read which form it was, if any.
    unread: bool,
    /// The Ardia profile of the tab it was sent in.
    profile: String,
}

/// What a plan carries about the mail its code came from.
#[derive(Clone, Debug)]
pub(super) struct Emailed {
    /// The page the checks were made for: the code is typed on this origin only.
    page: String,
    /// Where the mail was read (host), for the card.
    mail_host: String,
    /// Why the sender is not confirmed (English, Vietnamese); `None`: it is.
    unconfirmed: Option<Doubt>,
    /// The page or the mail names a device, an app or another account somewhere, and zptah can not
    /// tell whether the code lets it in. Never set on a site the user trusts.
    pub(super) unsure: bool,
}

impl Emailed {
    /// What the card says instead of the plain "type into a field".
    pub(super) fn card(&self) -> ActionDesc {
        let site = host_of(&self.page).unwrap_or_default();
        let mail = &self.mail_host;
        const UNSURE: (&str, &str) = (
            "the page or the mail mentions a device, an app or another account, and the code may let it into yours",
            "trang hoặc thư có nhắc đến một thiết bị, ứng dụng hoặc tài khoản khác, và mã này có thể cho nó vào tài khoản của bạn",
        );
        let (en, vi) = match (self.unconfirmed.map(Doubt::text), self.unsure) {
            (Some((en, vi)), true) => (
                format!("{en}, and {}", UNSURE.0),
                format!("{vi}, và {}", UNSURE.1),
            ),
            (Some((en, vi)), false) => (en.to_owned(), vi.to_owned()),
            (None, true) => (UNSURE.0.to_owned(), UNSURE.1.to_owned()),
            (None, false) => (
                "one of your browser rules, or something the page says, asks for it".to_owned(),
                "một quy tắc trình duyệt của bạn, hoặc nội dung trang, yêu cầu như vậy".to_owned(),
            ),
        };
        ActionDesc::App {
            en: format!("type a one-time code from a mail into {site}"),
            vi: format!("nhập mã một lần từ một thư vào {site}"),
            lines_en: vec![
                format!("The mail is open at {mail}."),
                format!("zptah asks because {en}. Allow it only if {site} sent you this code."),
            ],
            lines_vi: vec![
                format!("Thư đang mở tại {mail}."),
                format!("zptah hỏi vì {vi}. Chỉ cho phép nếu {site} đã gửi mã này cho bạn."),
            ],
        }
    }
}

/// Why zptah can not say by itself that the code belongs on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doubt {
    MailSite,
    Sender,
    Domain,
    Time,
    Form,
    Steered,
}

impl Doubt {
    fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::MailSite => (
                "it can not read who sent a mail on this mail site",
                "zptah không đọc được người gửi trên trang thư này",
            ),
            Self::Sender => (
                "it could not read who sent the mail",
                "zptah không đọc được người gửi thư",
            ),
            Self::Domain => (
                "it could not tell whether the sender and the page are the same site",
                "zptah không xác định được người gửi và trang có cùng một site hay không",
            ),
            Self::Time => (
                "it could not read when the mail came",
                "zptah không đọc được thời điểm thư đến",
            ),
            Self::Form => (
                "it could not read every form that was sent on this site just now",
                "zptah không đọc được mọi biểu mẫu vừa gửi trên trang này",
            ),
            Self::Steered => (
                "the page or the mail may be steering this step",
                "trang web hoặc thư có thể đang điều khiển bước này",
            ),
        }
    }
}

/// The open mail.
#[derive(Debug, Default)]
struct Mail {
    /// The host of the sender's address, as the mail site shows it.
    from: Option<String>,
    at_ms: Option<u64>,
    subject: String,
    body: String,
    known_site: bool,
}

// ---- pure checks ----

fn folded(text: &str) -> String {
    format!(" {} ", normalize(text).joined(true).to_lowercase())
}

/// Phrases of a page or a mail about a password, two-step verification or account recovery that
/// [`SECURITY_ACTS`] does not cover.
const SECURITY_PHRASES: [&str; 20] = [
    "password reset",
    "password change",
    "password recovery",
    "account recovery",
    "recovery code",
    "backup code",
    "two step",
    "2 step",
    "two factor",
    "2 factor",
    "multi factor",
    "2fa",
    "mfa",
    "authenticator app",
    "ma du phong",
    "xac minh 2 buoc",
    "xac minh hai buoc",
    "xac thuc 2 buoc",
    "xac thuc hai yeu to",
    "xac thuc 2 yeu to",
];

/// "Reset your Shop password", "recover my account": the act and what it is done to, with up to
/// three words between.
const SECURITY_ACTS: &str = r" (?:(?:reset|resetting|forgot|forgotten|change|changing|update|recover|restore)(?: \S+){0,3} (?:password|passcode|passphrase)s?|(?:recover|recovering|restore|regain|unlock)(?: \S+){0,3} (?:account|access)s?|(?:set|setting|create|creating|choose|choosing|pick)(?: \S+){0,2} new (?:password|passcode|passphrase)|tao(?: \S+)? mat khau moi|(?:dat lai|doi|quen|khoi phuc|lay lai|cap lai)(?: \S+){0,2} mat khau|khoi phuc(?: \S+){0,2} tai khoan) ";

/// Words of a mail about money.
const MONEY_PHRASES: [&str; 11] = [
    "payment",
    "transaction",
    "transfer",
    "purchase",
    "card ending",
    "withdrawal",
    "thanh toan",
    "giao dich",
    "chuyen khoan",
    "chuyen tien",
    "rut tien",
];

/// Whether a text has one of the phrases, as whole words (also with a plural s).
fn says(text: &str, phrases: &[&str]) -> bool {
    let plain = folded(text);
    phrases
        .iter()
        .any(|p| plain.contains(&format!(" {p} ")) || plain.contains(&format!(" {p}s ")))
}

/// Whether a text says it is about a payment, a password, two-step verification or recovery.
fn excluded_text(text: &str) -> bool {
    static ACTS: OnceLock<Regex> = OnceLock::new();
    says(text, &SECURITY_PHRASES)
        || re(&ACTS, SECURITY_ACTS).is_match(&folded(text))
        || lexicon()
            .text_categories(text, true, true)
            .iter()
            .any(|c| is_resend_risk(*c))
}

/// "Change email" next to a code field is how a sign-up corrects a mistyped address, not a change
/// of the account.
fn corrects_address(label: &str) -> bool {
    const LABELS: [&str; 6] = [
        " change email ",
        " change your email ",
        " change phone ",
        " change number ",
        " doi email ",
        " doi so dien thoai ",
    ];
    LABELS.contains(&folded(label).as_str())
}

/// [`excluded_text`] for a button of the page.
fn excluded_label(label: &str) -> bool {
    !corrects_address(label) && excluded_page_text(label)
}

/// [`excluded_text`] for a title, a heading, a dialog or a button of a page: also one that lets a
/// device, an app or another account in. Whoever made such a code gets into the user's account.
fn excluded_page_text(text: &str) -> bool {
    excluded_text(text) || text::title_lets_in(text)
}

/// [`excluded_page_text`] for the texts next to an element, where a device may be named in passing.
fn excluded_nearby(ctx: &PageContext) -> bool {
    excluded_text(&ctx.nearby_text) || text::title_lets_in(&text::without_passing(&ctx.nearby))
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// Whether a route is an order, a checkout or an account-security one. Where a sign-in goes back
/// to (`?next=/orders`) says nothing about the page itself.
fn excluded_route(url: &url::Url) -> bool {
    const RETURNS: [&str; 14] = [
        "next",
        "continue",
        "return",
        "return_to",
        "returnto",
        "return_url",
        "returnurl",
        "redirect",
        "redirect_to",
        "redirect_uri",
        "redirect_url",
        "callback",
        "callbackurl",
        "from",
    ];
    let mut own = url.clone();
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !RETURNS.contains(&k.to_lowercase().as_str()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    own.set_query(None);
    if text::address_lets_in(url, &kept) {
        return true;
    }
    if !kept.is_empty() {
        own.query_pairs_mut().extend_pairs(kept);
    }
    own.set_fragment(None);
    // `/signup/otp` is where a sign-up asks for its code: the word alone is no account security.
    static OTP: OnceLock<Regex> = OnceLock::new();
    let named = re(&OTP, r"(?i)([/_=.&?-])otp\b").replace_all(own.as_str(), "${1}code");
    let words = text::decoded(own.path()).replace(['/', '-', '_', '.'], " ");
    !resubmit_risk(&named).is_empty() || excluded_text(&words)
}

/// Whether a code is never typed on a page at this address, whatever the mail says.
fn excluded_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return true;
    };
    let Some(host) = host_of(url).filter(|_| parsed.scheme() == "https") else {
        return true;
    };
    // `/#/forgot-password`: the route of an app that keeps it in the fragment.
    let in_fragment = parsed
        .fragment()
        .and_then(|f| {
            parsed
                .join(&format!("/{}", f.trim_start_matches(['!', '/'])))
                .ok()
        })
        .is_some_and(|route| excluded_route(&route));
    site_category(url).is_some() || is_mailbox(&host) || excluded_route(&parsed) || in_fragment
}

fn is_mailbox(host: &str) -> bool {
    MAILBOXES.contains(&sites().registrable_domain(host).as_str())
}

/// Whether two hosts are of one site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Same {
    Yes,
    No,
    /// They share a name, which may be a site or a zone or service many parties have names under.
    Unknown,
}

/// The names a site gives its own pages: `app.shop.example` with a mail from `shop.example`. Any
/// other name under a site may be a customer's (`someone.forms.example`).
const OWN_NAMES: [&str; 9] = [
    "account", "accounts", "app", "auth", "id", "login", "signin", "signup", "sso",
];

/// A name many parties have names under: a public suffix, or a hosting service.
fn shared_zone(host: &str) -> bool {
    is_registrable_suffix(host)
        || SHARED_HOSTING
            .iter()
            .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// Whether `sender` (the host of a mail address) is of the site of `page` (the host of a page):
/// the same host, a name under it, or the page is one of the site's [`OWN_NAMES`]. Compared label
/// by label, so a look-alike (`shop-example.com`, a name in another script) is another site.
/// Hosts that only share a name above them are not told apart from two customers of one service.
fn same_site(sender: &str, page: &str) -> Same {
    let bare = page.strip_prefix("www.").unwrap_or(page);
    if sender == page || sender == bare {
        return Same::Yes;
    }
    let is_ip = |h: &str| h.starts_with('[') || h.parse::<std::net::IpAddr>().is_ok();
    if is_ip(sender) || is_ip(bare) || !bare.contains('.') {
        return Same::No;
    }
    let own = bare.split_once('.').filter(|(name, rest)| {
        OWN_NAMES.contains(name) && rest.contains('.') && !shared_zone(rest)
    });
    if sender
        .strip_suffix(bare)
        .is_some_and(|name| name.ends_with('.'))
        || own.is_some_and(|(_, site)| site == sender)
    {
        return Same::Yes;
    }
    let mut common: Vec<&str> = sender
        .rsplit('.')
        .zip(bare.rsplit('.'))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect();
    common.reverse();
    let shared = common.join(".");
    if common.len() < 2 || shared_zone(&shared) {
        return Same::No;
    }
    Same::Unknown
}

/// The host of a mail address, in the form an address bar has it (punycode).
fn address_host(address: &str) -> Option<String> {
    let (user, domain) = address.trim().split_once('@')?;
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-');
    if user.is_empty() || domain.is_empty() || !domain.chars().all(plain) {
        return None;
    }
    host_of(&format!("https://{domain}")).filter(|h| h.contains('.'))
}

/// The time in a Gmail message id: 16 hex digits, milliseconds in the high 44 bits.
fn gmail_time(id: &str) -> Option<u64> {
    let id = id.trim();
    if id.len() != 16 {
        return None;
    }
    let ms = u64::from_str_radix(id, 16).ok()? >> 20;
    // Gmail's own years: anything else is not a time.
    (1_080_000_000_000..4_102_444_800_000)
        .contains(&ms)
        .then_some(ms)
}

/// The code of a mail and what the mail says around it. A code has to stand near a word that
/// names it, and there must be one: zptah does not choose between two.
fn code_in(mail: &Mail) -> Result<(String, String), &'static str> {
    static LINKS: OnceLock<Regex> = OnceLock::new();
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    static WORD: OnceLock<Regex> = OnceLock::new();
    static NUMBERED: OnceLock<Regex> = OnceLock::new();
    let raw = format!("{}\n{}", mail.subject, mail.body);
    let text = re(&LINKS, r"(?i)\bhttps?://\S+|\S+@\S+").replace_all(&raw, " ");
    let token = re(
        &TOKEN,
        r"\b(?:\d{3}[- ]\d{3}|\d{4}[- ]\d{4}|\d{4,8}|[A-Z0-9]{3,4}-[A-Z0-9]{3,4}|[A-Z0-9]{5,8})\b",
    );
    let word = re(&WORD, r"(?i)\b(?:code|passcode|otp|pin|mã|ma)\b");
    // "Order 1234", "đơn hàng #1234": a number of something else.
    let numbered = re(
        &NUMBERED,
        r"(?i)\b(?:order|invoice|ticket|reference|zip|postal code|đơn hàng|hóa đơn)[ \t]*(?:no\.?|number|id|số)?[ \t]*[#:]?[ \t]*$",
    );
    let clip = |from: usize, len: usize, back: bool| -> &str {
        if back {
            let mut at = from.saturating_sub(len);
            while !text.is_char_boundary(at) {
                at += 1;
            }
            &text[at..from]
        } else {
            let mut at = (from + len).min(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            &text[from..at]
        }
    };
    // By how sure the place is: right beside the word, alone on its line, anywhere near.
    let mut found: [Vec<(String, String)>; 3] = Default::default();
    for m in token.find_iter(&text) {
        let shown = m.as_str();
        let before = text[..m.start()].chars().next_back();
        let mut after = text[m.end()..].chars();
        let (next, then) = (after.next(), after.next());
        // A part of a date, an amount, a phone number or an order number.
        let part = before.is_some_and(|c| "-./+#$€£₫,".contains(c))
            || next.is_some_and(|c| "-/%₫$€£".contains(c))
            || (matches!(next, Some('.' | ',' | ':')) && then.is_some_and(|c| c.is_ascii_digit()));
        if part
            || numbered.is_match(&text[..m.start()])
            || !shown.contains(|c: char| c.is_ascii_digit())
        {
            continue;
        }
        let near = word.is_match(clip(m.start(), 160, true));
        let beside = word.is_match(clip(m.start(), 40, true))
            || word.is_match(clip(m.end(), 40, false).lines().next().unwrap_or(""));
        if !near && !beside {
            continue;
        }
        let line_start = text[..m.start()].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[m.end()..]
            .find('\n')
            .map_or(text.len(), |i| m.end() + i);
        let alone = text[line_start..line_end].trim() == shown;
        let place = if alone {
            0
        } else if beside {
            1
        } else {
            2
        };
        let code: String = shown.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
        let around = format!(
            "{}{shown} {}",
            clip(m.start(), 200, true),
            text::without_forgot_link(clip(m.end(), 160, false))
        );
        if !found[place].iter().any(|(c, _)| *c == code) {
            found[place].push((code, around));
        }
    }
    for mut place in found {
        if place.len() > 1 {
            // "2026" beside a code is the year.
            place.retain(|(c, _)| !(c.len() == 4 && (c.starts_with("19") || c.starts_with("20"))));
        }
        match place.len() {
            0 => continue,
            1 => return Ok(place.remove(0)),
            _ => return Err("the mail has more than one thing that looks like a code"),
        }
    }
    Err("no one-time code was found in the open mail")
}

/// Every way a page may show the code: as typed, and split in halves.
fn spellings(code: &str) -> Vec<String> {
    let mut out = vec![code.to_owned()];
    if code.is_ascii() && code.len() >= 6 {
        for at in [code.len() / 2, code.len().div_ceil(2)] {
            let (a, b) = code.split_at(at);
            out.extend([format!("{a} {b}"), format!("{a}-{b}")]);
        }
    }
    out
}

/// What was decided about the sender, or the refusal.
fn judge_mail(mail: &Mail, page_host: &str, forms: &[SentForm]) -> Result<Option<Doubt>, String> {
    let mut doubt = None;
    match mail.at_ms {
        Some(at) => {
            let in_time = |f: &SentForm| {
                at + CLOCK_SLACK_MS >= f.at_ms && at <= f.at_ms.saturating_add(WINDOW_MS)
            };
            if !forms.iter().any(in_time) {
                return Err("the open mail did not come right after the form you sent on this site. Open the newest mail with the code".into());
            }
        }
        None => doubt = Some(Doubt::Time),
    }
    if !mail.known_site {
        return Ok(Some(Doubt::MailSite));
    }
    let Some(from) = &mail.from else {
        return Ok(Some(Doubt::Sender));
    };
    match same_site(from, page_host) {
        Same::Yes => Ok(doubt.or_else(|| forms.iter().any(|f| f.unread).then_some(Doubt::Form))),
        Same::Unknown => Ok(Some(Doubt::Domain)),
        Same::No => Err(format!(
            "the mail was sent by {from}, not by {page_host}: a code is typed only on the site that sent it. If it is right, the user types it"
        )),
    }
}

/// What a mail says its code is for: `Yes` when the user enters it themselves (money, a password,
/// recovery, or letting a device, an app or another account in).
fn mail_about(mail: &Mail, code: &str, around: &str) -> LetsIn {
    // Money, a device or an app counts in any sentence, a password not in the advice for when it
    // was somebody else.
    let about = format!("{}\n{around}", mail.subject);
    if excluded_text(&text::without_safety_advice(&about, code))
        || says(&about, &MONEY_PHRASES)
        || text::lets_in(&about)
        || text::reset_notice(&mail.body, code)
    {
        return LetsIn::Yes;
    }
    text::mail_lets_in(&mail.body)
}

// ---- the tool ----

impl ArdiaUpstream {
    /// The page around a button that is about to be pressed, at Full auto only: a recovery form may
    /// say what it is only in its heading.
    ///
    /// Read with the fresh read, before the step is decided: never between the decision and the
    /// press.
    pub(super) fn around_form(&self, id: i64, plan: &Plan, read: &Read) -> Option<PageContext> {
        use super::act::Op;
        let presses = matches!(plan.op, Op::Click | Op::Press)
            && (read.submit_like || read.role.eq_ignore_ascii_case("button"));
        if !presses || read.ctx.found || !self.full_auto_now() {
            return None;
        }
        let full = self.browse(id, &["snapshot"], &[]).ok()?;
        Some(page::context_of(
            full["snapshot"].as_str()?,
            read.ref_.as_deref()?,
            &read.role,
            &read.name,
        ))
    }

    /// [`Self::around_form`] once more after a card. A payment or an account-security step is
    /// remembered as one whatever the page says, so nothing is read for it.
    pub(super) fn around_again(&self, id: i64, plan: &Plan, read: &mut Read, ev: &Evaluation) {
        if !ev.categories.iter().any(|c| is_resend_risk(*c)) {
            if let Some(now) = self.around_form(id, plan, read) {
                read.around = Some(now);
            }
        }
    }

    /// A form the Mono sent: a step that submits, or a click that made the page write (a button of
    /// a script). Remembered in memory, for [`TOOL`] only.
    pub(super) fn note_sent_form(
        &self,
        id: i64,
        plan: &Plan,
        read: &Read,
        ev: &Evaluation,
        wrote: bool,
        at_ms: u64,
    ) {
        use super::act::Op;
        // A page writes in the background on any click: only a button's counts.
        let button = read.role.eq_ignore_ascii_case("button");
        let sends = matches!(plan.op, Op::Click | Op::Press)
            && (read.submit_like || wrote && button)
            || matches!(plan.op, Op::Type | Op::Fill) && read.submit_like;
        let Some(host) = host_of(&read.url).filter(|_| sends && !corrects_address(&read.name))
        else {
            return;
        };
        let around: Vec<&PageContext> = read
            .submit_ctx
            .values()
            .chain([&read.ctx])
            .chain(&read.around)
            .filter(|c| c.found)
            .collect();
        let mut says = vec![read.title.as_str(), read.name.as_str()];
        for c in &around {
            says.extend([c.heading.as_str(), c.dialog_text.as_str()]);
            says.extend(c.outline.iter().map(String::as_str));
        }
        let mut all = says.clone();
        all.extend(around.iter().map(|c| c.nearby_text.as_str()));
        let excluded = excluded_url(&read.url)
            || text::activates_device(&read.url, &all)
            || says.iter().any(|t| excluded_page_text(t))
            || around.iter().any(|c| excluded_nearby(c))
            || ev.categories.iter().any(|c| is_resend_risk(*c));
        let profile = self.acting_profile(id);
        self.keep_form(
            id,
            SentForm {
                profile,
                host,
                at_ms,
                excluded,
                unread: around.is_empty(),
            },
        );
    }

    /// A click at a point or a flow on the page at `url` is about to run: it may send a form
    /// zptah does not read.
    pub(super) fn note_unread_form(&self, id: i64, url: &str, title: &str) {
        if let Some(host) = host_of(url) {
            let form = SentForm {
                profile: self.acting_profile(id),
                host,
                at_ms: crate::time::now_ms(),
                excluded: excluded_url(url)
                    || text::activates_device(url, &[title])
                    || excluded_page_text(title),
                unread: true,
            };
            self.keep_form(id, form);
        }
    }

    fn keep_form(&self, id: i64, form: SentForm) {
        self.conv(id, |c| {
            c.sent_forms.push(form);
            let now = crate::time::now_ms();
            c.sent_forms
                .retain(|f| now.saturating_sub(f.at_ms) <= WINDOW_MS);
            // The oldest goes first, one that refuses a code last.
            while c.sent_forms.len() > MAX_REQUESTS {
                let at = c.sent_forms.iter().position(|f| !f.excluded).unwrap_or(0);
                c.sent_forms.remove(at);
            }
        });
    }

    fn full_auto_now(&self) -> bool {
        self.config()
            .act
            .is_some_and(|act| self.level_now(&act) == BrowserLevel::FullAuto)
    }

    /// What the refusal of plain typing into a one-time code field adds at Full auto.
    pub(super) fn emailed_code_hint(&self, name: &str, attrs: &fresh::Attrs) -> &'static str {
        if self.full_auto_now() && fresh::field_kind(name, attrs) == FieldKind::Otp {
            " For a code this site just emailed, use browser_fill_emailed_code with the tab of the open mail."
        } else {
            ""
        }
    }

    /// `browser_fill_emailed_code`. Every use is in the action log, refused or done, without the
    /// code.
    pub(super) fn fill_emailed_code(&self, id: i64, args: &Value) -> Result<String, String> {
        self.conv(id, |c| c.code_sent = false);
        let mut place = (String::new(), String::new());
        let result = self.act_allowed(id, TOOL).and_then(|_| {
            if self.full_auto_now() {
                self.move_code(id, args, &mut place)
            } else {
                Err(format!("{TOOL} works at the Full auto level only. Ask the user to enter the code themselves, then continue."))
            }
        });
        let sent = self.conv(id, |c| c.code_sent);
        self.log_code_use(id, &place.0, &place.1, sent, &result);
        result
    }

    /// One row of the action log for a use of [`TOOL`]: the site, the sender's host and how it
    /// ended.
    pub(super) fn log_code_use(
        &self,
        id: i64,
        site: &str,
        from: &str,
        sent: bool,
        result: &Result<String, String>,
    ) {
        use crate::mono::action_log::{Entry, Outcome};
        let Some(database) = self.config().database else {
            return;
        };
        let now = crate::time::now_ms();
        let row = Entry::new(
            now,
            &self.mono_id,
            id,
            "browser.emailedCode",
            &json!({"site": site, "from": from}),
            &crate::mono::autonomy::Intent::default(),
            None,
        )
        .held_by(Some(crate::mono::autonomy::Class::Browser));
        let row = match result {
            Ok(_) => row.with(now, Outcome::Done),
            // The code left for the page, and what became of it is not known.
            Err(reason) if sent => row.finished(now, &Err(reason.clone())),
            Err(reason) => row.refused(now, reason),
        };
        let _ = crate::store::append_mono_action_at(&database, &row);
    }

    /// `place`: the site and the sender, for the log.
    fn move_code(
        &self,
        id: i64,
        args: &Value,
        place: &mut (String, String),
    ) -> Result<String, String> {
        let no = |why: &str| format!("Not done: {why}. Nothing was typed.");
        // The arguments first: a malformed call reads nothing.
        let mut fill = json!({"ref": args["ref"], "text": "0"});
        build_plan("browser_fill", &fill)?;
        let mail_tab = args["mail_tab"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                format!("{TOOL} needs `mail_tab`: the id (browser_tabs list) of the tab where the mail with the code is open.")
            })?;
        self.not_stopped(id)?;
        self.ready(id)?;
        let tab = self.bound_tab(id)?;
        self.ensure_on(id, &tab)?;
        if mail_tab == tab {
            return Err(no("`mail_tab` is the current tab. Select the tab with the code field first (browser_tabs select, then a new browser_snapshot), and name the tab of the open mail in `mail_tab`"));
        }
        if !self.usable(id, mail_tab) {
            return Err(no("`mail_tab` is not a tab of this conversation. Open the mail with browser_open and use its id"));
        }
        if self.conv(id, |c| c.halted.contains(mail_tab)) {
            return Err(no("the tab of the mail was stopped for this turn"));
        }
        self.hold(id)?;
        let page = self.url_now(id)?;
        let host = host_of(&page).unwrap_or_default();
        place.0.clone_from(&host);
        if excluded_url(&page) {
            return Err(no(NEVER_HERE));
        }
        let now = crate::time::now_ms();
        let forms: Vec<SentForm> = self.conv(id, |c| {
            c.sent_forms
                .iter()
                .filter(|f| now.saturating_sub(f.at_ms) <= WINDOW_MS)
                .filter(|f| same_site(&f.host, &host) != Same::No)
                .cloned()
                .collect()
        });
        if forms.is_empty() {
            return Err(no("you did not send a form on this site in the last 15 minutes, so zptah can not tell that this code was asked for here. Send the form of the site with browser_click first"));
        }
        if forms.iter().any(|f| f.excluded) {
            return Err(no(NEVER_HERE));
        }
        // A code asked for by one account is never typed in another's tab.
        let profile = self.acting_profile(id);
        let forms: Vec<SentForm> = forms.into_iter().filter(|f| f.profile == profile).collect();
        if forms.is_empty() {
            return Err(no("the form of this site was sent in a tab of another Ardia profile. Type the code in the profile that asked for it"));
        }

        // The mail is read in its own tab; the page's tab is the current one again after it,
        // whatever happened there.
        let read = self.open_mail(id, mail_tab, &host).and_then(|read| {
            // A code read in another tab than the named one could be another account's.
            match self.on_tab(id, mail_tab) {
                Ok(true) => Ok(read),
                Ok(false) => Err(self.left_tab(id, "while the mail was read")),
                Err(failure) => Err(self.fail(id, failure)),
            }
        });
        if let Err(why) = self.bind(id, &tab) {
            // The popup with the field closed while the mail was read: back to its opener, so
            // that no later step meant for the popup runs in the tab of the mail.
            self.conv(id, |c| c.bound = Some(tab.clone()));
            if let Some(left) = self.left_popup(id, &tab) {
                return Err(format!("{LEFT_POPUP}\n{}", left.note));
            }
            // The mail may be the current tab now: no later key press may land in it.
            self.conv(id, |c| {
                c.bound = None;
                c.halted.insert(mail_tab.to_owned());
            });
            return Err(format!("{why} Nothing was typed. The tab of the mail may be the current one now: select the tab of the site with browser_tabs before anything else."));
        }
        let (mail_url, mail) = read?;
        place.1 = mail
            .from
            .clone()
            .unwrap_or_else(|| "an unconfirmed sender".into());
        let mut doubt = judge_mail(&mail, &host, &forms).map_err(|why| no(&why))?;
        let (code, around) = code_in(&mail).map_err(no)?;
        let about = mail_about(&mail, &code, &around);
        if about == LetsIn::Yes {
            return Err(no("the mail is about a payment, a password, two-step verification, account recovery, or letting a device, an app or another account in. The user enters such a code themselves"));
        }
        // A page or a mail that talks to the Mono: the user is asked, on a trusted site too.
        if !defense::scan(&format!("{}\n{}", mail.subject, mail.body)).is_empty() {
            self.flag_injection(id, &mail_url);
        }
        if self
            .with_trust(id, |state, _| state.injection_flagged())
            .unwrap_or(true)
        {
            doubt = Some(Doubt::Steered);
        }

        fill["text"] = Value::String(code.clone());
        let mut plan = build_plan("browser_fill", &fill)?;
        plan.tool = TOOL.into();
        plan.args = args.clone();
        plan.summary = format!(
            "fill a field with the one-time code of a mail from {}",
            place.1
        );
        // Typed like a vault value: at once on this origin, with a card when it is not confirmed
        // (an entry with no site).
        let unsure = about == LetsIn::Unsure && !self.on_trusted_site(&page);
        plan.vault_origin = Some(if doubt.is_some() || unsure {
            String::new()
        } else {
            url::Url::parse(&page)
                .map(|u| u.origin().ascii_serialization())
                .unwrap_or_default()
        });
        plan.emailed = Some(Emailed {
            page,
            mail_host: host_of(&mail_url).unwrap_or_default(),
            unconfirmed: doubt,
            unsure,
        });
        // Before the fill is sent: from now on no result of this conversation shows the code.
        let secrets = spellings(&code);
        let kept = self.conv(id, |c| {
            let kept = c.codes_typed.len();
            for secret in &secrets {
                if !c.codes_typed.iter().any(|v| v.as_str() == secret) {
                    c.codes_typed.push(zeroize::Zeroizing::new(secret.clone()));
                }
            }
            kept
        });
        let scrub = |text: String| {
            secrets
                .iter()
                .fold(text, |text, s| scrub_code(text, s, false))
        };
        let result = self.act_plan(id, TOOL, plan).map(scrub).map_err(scrub);
        self.conv(id, |c| {
            // Refused before it was sent: no page shows it, so screenshots stay possible.
            if !c.code_sent {
                c.codes_typed.truncate(kept);
            }
        });
        result
    }

    /// Binds the tab of the mail and reads the open message.
    fn open_mail(&self, id: i64, tab: &str, page_host: &str) -> Result<(String, Mail), String> {
        let no = |why: &str| format!("Not done: {why}. Nothing was typed.");
        self.bind(id, tab)?;
        let allowed = |url: &str| -> Result<String, String> {
            let host = host_of(url).unwrap_or_default();
            if !url.starts_with("https://") || site_category(url).is_some() {
                return Err(no(
                    "that tab does not show a mail zptah may read a code from",
                ));
            }
            self.config()
                .origins
                .check(url)
                .map_err(|r| no(tabs_origin_refusal(r).trim_end_matches('.')))?;
            if same_site(&host, page_host) != Same::No || same_site(page_host, &host) != Same::No {
                return Err(no("the code field is on the site of the mailbox itself, where a code is never typed"));
            }
            Ok(host)
        };
        let url = self.url_now(id)?;
        if allowed(&url)? != GMAIL_HOST {
            let data = self
                .browse(id, &["read"], &[])
                .map_err(|f| self.fail(id, f))?;
            let url = data["finalUrl"].as_str().unwrap_or(&url).to_owned();
            allowed(&url)?;
            let body = data["content"].as_str().unwrap_or("");
            return Ok((
                url,
                Mail {
                    body: body.chars().take(MAX_MAIL).collect(),
                    ..Mail::default()
                },
            ));
        }
        let data = self
            .browse(id, &["eval", "--isolated"], &[GMAIL_SCRIPT])
            .map_err(|f| self.fail(id, f))?;
        let seen: Value = data["result"]
            .as_str()
            .and_then(|r| serde_json::from_str(r).ok())
            .unwrap_or_default();
        // The script names the page it ran in: the tab may have moved on since.
        let url = seen["url"].as_str().unwrap_or("").to_owned();
        if allowed(&url)? != GMAIL_HOST {
            return Err(no("the tab of the mail moved to another page"));
        }
        if seen["open"] != true {
            return Err(no(
                "no mail is open in that tab. Open the mail with the code there, then try again",
            ));
        }
        // One header, one address: anything else is not a sender zptah can name.
        let from: Vec<&str> = seen["from"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| a.as_str().unwrap_or(""))
            .collect();
        let text = |key: &str| -> String {
            seen[key]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(MAX_MAIL)
                .collect()
        };
        Ok((
            url,
            Mail {
                from: match from.as_slice() {
                    [one] => address_host(one),
                    _ => None,
                },
                at_ms: seen["id"].as_str().and_then(gmail_time),
                subject: text("subject"),
                body: text("body"),
                known_site: true,
            },
        ))
    }

    /// The page as it is right before the code is typed, and again after a card: still Full auto,
    /// the same origin, a one-time code field, and nothing on the page that makes it one of the
    /// places a code is never typed. `Ok(true)`: the page mentions a device, an app or another
    /// account away from the field, so the user is asked (not on a site they trust).
    pub(super) fn code_target_allowed(
        &self,
        id: i64,
        emailed: &Emailed,
        read: &Read,
    ) -> Result<bool, String> {
        let no = |why: &str| format!("Not done: {why}. Nothing was typed.");
        if !self.full_auto_now() {
            return Err(no("this works at the Full auto level only"));
        }
        let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
        if origin(&read.url).is_none() || origin(&read.url) != origin(&emailed.page) {
            return Err(no("the page changed"));
        }
        let a = &read.attrs;
        if a.type_unreadable
            || a.autocomplete_unreadable
            || fresh::field_kind(&read.name, a) != FieldKind::Otp
        {
            return Err(no("an emailed code is only typed into a one-time code field, and this is not one (or zptah could not read what kind of field it is). A password comes from the vault (browser_fill_secret)"));
        }
        // What the page says around the field: a dialog of a settings page has no address of its own.
        let full = self
            .browse(id, &["snapshot"], &[])
            .map_err(|f| self.act_fail(id, f))?;
        let snapshot = full["snapshot"].as_str().unwrap_or("");
        let target = read.ref_.as_deref().unwrap_or("");
        let ctx = page::context_of(snapshot, target, &read.role, &read.name);
        if !ctx.found {
            return Err(no("zptah could not read the page around the field. Take a new browser_snapshot and try again"));
        }
        // Refs in a frame (`f1e8`) are not taken at all; this holds if Ardia ever names them `eN`.
        if ctx.in_frame {
            return Err(no(
                "the field is in a frame, which is another page. The user enters the code there",
            ));
        }
        let labels = read
            .form
            .submits
            .iter()
            .map(|(_, l)| l.as_str())
            .chain(read.form.fields.iter().map(|f| f.label.as_str()));
        let money = read.form.signals().fields.iter().any(|f| {
            matches!(
                f.kind,
                FieldKind::CardNumber
                    | FieldKind::CardCvc
                    | FieldKind::CardExpiry
                    | FieldKind::BankAccount
                    | FieldKind::Amount
            )
        });
        let mut says = vec![
            read.title.as_str(),
            &read.name,
            &ctx.heading,
            &ctx.dialog_text,
        ];
        says.extend(ctx.outline.iter().map(String::as_str));
        // The rest of the page, from the same snapshot: a warning may stand far from the field.
        let elsewhere = page::main_text(snapshot, target)
            .iter()
            .map(|b| {
                if b.heading {
                    text::heading_lets_in(&b.text)
                } else {
                    text::anywhere(&b.text)
                }
            })
            .max()
            .unwrap_or(LetsIn::No);
        let mut all = says.clone();
        all.push(&ctx.nearby_text);
        let excluded = excluded_url(&read.url)
            || money
            || elsewhere == LetsIn::Yes
            || excluded_nearby(&ctx)
            || text::activates_device(&read.url, &all)
            || says.into_iter().any(excluded_page_text)
            || labels.into_iter().any(excluded_label);
        if excluded {
            return Err(no(NEVER_HERE));
        }
        Ok(elsewhere == LetsIn::Unsure && !self.on_trusted_site(&read.url))
    }
}

const NEVER_HERE: &str = "a code is never typed for a payment, on a banking, payment or government site, on a page that changes a password, two-step verification or account recovery, on a page that lets a device, an app or another account in, on a page without https, or to sign in to a mailbox. The user does that step";

#[cfg(test)]
mod tests;
