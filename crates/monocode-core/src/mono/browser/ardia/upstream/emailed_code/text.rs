//! What a page, a route or a mail says, for `browser_fill_emailed_code`: whether it lets a device,
//! an app or another account in, whether a mail is a reset notice, and how a code is hidden.
//!
//! Words are compared folded (lowercase, no diacritics, no apostrophes) and clause by clause, so
//! "Click the link. Your account is ready" is not "link your account".
use super::{re, SECURITY_PHRASES};
use crate::mono::browser::risk::normalize::normalize;
use regex::Regex;
use std::sync::OnceLock;

/// The clauses of a text: between punctuation and line ends, each as `" word word "`.
fn clauses(text: &str) -> Vec<String> {
    text.lines()
        // A slash ends a clause, but not in "and/or".
        .map(|line| {
            line.replace("and/or", "or")
                .replace("v\u{e0}/ho\u{1eb7}c", "ho\u{1eb7}c")
        })
        .flat_map(|line| normalize(&line).segments)
        .map(|words| {
            let words: Vec<&str> = words.iter().map(|w| w.plain.as_str()).collect();
            format!(" {} ", words.join(" ").to_lowercase())
        })
        .collect()
}

// ---- letting a device, an app or another account in ----

/// A device let into an account: whoever made the code gets the account, so the code is not only
/// the business of the site that sent it.
const DEVICE: &str = r"(?x)
    \x20(?:authori[sz](?:e|ing)|activat(?:e|ing)|connect(?:ing)?|link(?:ing)?|pair(?:ing)?|register(?:ing)?|approv(?:e|ing)|add(?:ing)?|verify(?:ing)?|confirm(?:ing)?)
      (?:\x20(?:a|an|the|this|that|your|my|new|another|other|smart))*(?:\x20\S+)?\x20(?:devices?|tvs?|terminals?|cli)\x20
    |\x20(?:shown|displayed|appears|appearing|see)\x20on\x20(?:your|another|the\x20other)(?:\x20\S+)?\x20(?:devices?|tvs?|terminals?|screen|app)\x20
    |\x20(?:uy\x20quyen|cap\x20quyen|cho\x20phep|kich\x20hoat|lien\x20ket|ket\x20noi|ghep\x20noi|ghep\x20doi|xac\x20thuc|xac\x20minh|dang\x20ky|them)
      (?:\x20(?:cac|mot|nhung|them|voi|cho|toi|den))*\x20(?:thiet\x20bi|tivi|tv)\x20
    |\x20ma\x20(?:kich\x20hoat\x20|xac\x20thuc\x20|xac\x20minh\x20)?thiet\x20bi\x20";
/// "Device login", "device code"; not "new device sign-in", which a sign-in alert says.
const DEVICE_NAMED: &str = r" devices? (?:authori[sz]ation|activation|login|log in|sign in|signin|codes?|pairing|linking|verification|registration|flow) ";
const NEW_DEVICE_SIGN_IN: &str =
    r" (?:new|unknown|unrecogni[sz]ed|different|another) devices? (?:login|log in|sign in|signin) ";
/// "Sign in to your TV", "log in to Acme CLI".
const SIGN_IN_THERE: &str = r" (?:sign in|log in|login|connect|dang nhap) (?:to|on|tren|vao)(?: \S+){0,3} (?:tvs?|tivi|ti vi|terminals?|cli) ";
/// "Enter the code on your TV screen", "the code displayed on the device": a code another device
/// shows is the one that lets it in.
const CODE_THERE: &str = r"(?x)
    \x20codes?(?:\x20(?:that|which|is|are|you|shown|displayed|showing|see|appears|appearing|now|currently))*\x20(?:on|in|from|by)
      (?:\x20(?:a|an|the|this|that|your|my|another|other|smart|screen|of))*(?:\x20\S+)?\x20(?:tvs?|televisions?|terminals?|cli|consoles?)\x20
    |\x20codes?(?:\x20(?:that|which|is|are|you|now|currently))*\x20(?:shown|displayed|showing|see|appears|appearing)\x20(?:on|in|by)
      (?:\x20(?:a|an|the|this|that|your|my|another|other|smart|screen|of))*(?:\x20\S+)?\x20devices?\x20
    |\x20codes?(?:\x20that)?\x20(?:your|the)(?:\x20\S+)?\x20(?:tv|television|terminal|device)(?:\x20is)?\x20(?:shows?|showing|displays?|displaying)\x20
    |\x20tvs?\x20codes?\x20
    |(?:^|\x20(?:nhap|dien|go|dung|lay|xem|thay)(?:\x20\S+){0,2})\x20ma(?:\x20(?:\S*\d\S*|gom|chu|ky|tu|so|code|xac|thuc|minh|kich|hoat|nhap|dang|duoc|co|ban|nhin|thay|hien|thi|xuat))*\x20(?:tren|tu|trong|o)
      (?:\x20(?:man|hinh|chiec|cai|cua|so|smart))*\x20(?:tv|tivi|ti\x20vi|terminal|dong\x20lenh)\x20
    |(?:^|\x20(?:nhap|dien|go|dung|lay|xem|thay)(?:\x20\S+){0,2})\x20ma(?:\x20(?:\S*\d\S*|gom|chu|ky|tu|so|code|xac|thuc|minh|kich|hoat|dang|duoc|co|ban|nhin))*\x20(?:thay|hien|hien\x20thi|xuat\x20hien)\x20(?:tren|trong|o)
      (?:\x20(?:man|hinh|chiec|cai|cua))*\x20thiet\x20bi\x20";

/// The same anywhere in a mail: fewer words, since a welcome mail says "connect your devices" too.
const BODY_DEVICE: &str = r" (?:(?:authori[sz](?:e|ing)|activat(?:e|ing)|pair(?:ing)?|approv(?:e|ing))(?: (?:a|an|the|this|that|your|my|new|another|other))*(?: \S+)? (?:devices?|tvs?|terminals?|cli)|devices? (?:authori[sz]ation|activation|codes?|pairing|linking)|(?:uy quyen|cap quyen|kich hoat|lien ket|ghep noi|ghep doi)(?: (?:cac|mot|nhung|voi|cho))* (?:thiet bi|tivi|tv)|ma (?:kich hoat )?thiet bi) ";

/// "This code allows you to access your account": the user themselves.
const YOURSELF: &str = r" (?:(?:allows?|lets?|allowing|letting) (?:you|us)|cho phep ban|you (?:want|wish|need|would like) (?:to access|access to)|ban muon truy cap) ";
/// "Do not share it: it could allow someone else to access your account": a warning. Not "you can
/// allow someone else to access your account", which is what such a code is for.
const WARNS: &str = r"(?x)
    \x20(?P<you>(?:you|ban)\x20)?
    (?:could|can|may|might|would|co\x20the|sharing(?:\x20\S+){0,4}|chia\x20se(?:\x20\S+){0,4})
    \x20(?:allow|let|give|cho\x20phep|giup|khien)
    (?:\x20(?:an?|nhung|mot|cac))*
    \x20(?:someone|somebody|anyone|anybody|others|other\x20people|another\x20person|strangers?|attackers?|scammers?|hackers?|criminals?|fraudsters?|unauthori[sz]ed
      |nguoi\x20khac|nguoi\x20la|ke\x20gian|ke\x20xau|ke\x20khac)
    (?:\x20else)?\x20";
/// What such a warning has to be about.
const SHARING: &str = r" (?:sharing|(?:not|dont|never)(?: \S+){0,3} (?:share|give|tell|forward|send|disclose)|(?:khong|dung)(?: \S+){0,3} (?:chia se|cung cap|tiet lo|dua|gui)|chia se ma) ";
/// And not about: "do not enter this code, it could allow someone else to access your account" is
/// what a page that lets a device in says.
const ENTERING: &str = r" (?:entering|typing|using|approving|(?:do not|dont|never|if you|when you)(?: \S+){0,4} (?:enter|type|use|approve|continue)|(?:khong|dung|neu ban|viec)(?: \S+){0,2} (?:nhap|su dung)) ";

/// "We and our partners would like to access and store information on your device": a cookie banner.
/// It always says both, so an app that only wants to read what is on the device still counts.
const COOKIES: &str = r"(?x)
    (?:\x20permission)?(?:\x20to)?(?:\x20the)?
    \x20(?:(?:store|storing|storage)(?:\x20(?:and|or|of))*\x20(?:access|accessing)|(?:access|accessing)(?:\x20(?:and|or|to))*\x20(?:store|storing|storage))
    (?:\x20(?:of|to|non|sensitive|personal|some|certain|the))*\x20(?:information|data|cookies)
    (?:\x20(?:such|as|like|cookies|and|data))*\x20on\x20(?:a|your|the|this|my)\x20(?:devices?|browser|computer)\x20
    |(?:\x20quyen)?\x20(?:(?:luu|luu\x20tru)(?:\x20(?:va|hoac))+\x20truy\x20cap|truy\x20cap(?:\x20(?:va|hoac))+\x20(?:luu\x20tru|luu))
    (?:\x20(?:cac|mot|so))*\x20(?:thong\x20tin|du\x20lieu|cookie)\x20tren\x20thiet\x20bi\x20";

/// Whether a clause is one of such a banner: the site speaks of its partners or cookies, and of
/// nothing else that is let in.
const BANNER: &str = r" (?:partners|vendors|cookies|doi tac) ";
const MORE_THAN_COOKIES: &str = r" (?:accounts?|profile|apps?|applications?|files?|email|tai khoan|ung dung|tep|(?:device|devices|browser|computer|thiet bi|cua ban) (?:and|or|va|hoac)) ";

fn without_cookies(clause: &str) -> String {
    static COOKIE: OnceLock<Regex> = OnceLock::new();
    static SITE: OnceLock<Regex> = OnceLock::new();
    static MORE: OnceLock<Regex> = OnceLock::new();
    if re(&SITE, BANNER).is_match(clause) && !re(&MORE, MORE_THAN_COOKIES).is_match(clause) {
        re(&COOKIE, COOKIES).replace_all(clause, " ").into_owned()
    } else {
        clause.to_owned()
    }
}

/// A clause that signs in to a streaming service named "... TV", verifies an account there or
/// gives its code, without that "TV". Only names known to be a service: any other may be a maker,
/// a room or a person ("sign in to Bravia TV"), which is a TV that is let in.
fn without_service_tv(clause: String) -> String {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static CODE: OnceLock<Regex> = OnceLock::new();
    static THERE: OnceLock<Regex> = OnceLock::new();
    const SERVICES: &str = "(?:pluto|youtube|sling|philo|fubo|plex|tubi|molotov|rakuten)";
    if !clause.contains(" tv ") {
        return clause;
    }
    // "Your code from Pluto TV", "your Pluto TV code is 123456": nothing else in the clause.
    let code = CODE.get_or_init(|| {
        pattern(&format!(
            r"^(?P<a>(?: here is)? your(?: \S+)? code from {SERVICES}| your {SERVICES}) tv(?P<b>| code is \S*\d\S*) $"
        ))
    });
    if let Some(said) = code.captures(&clause) {
        // "Your Pluto TV" alone may be one.
        if said["a"].contains(" code ") != said["b"].contains(" code ") {
            return format!("{}{} ", &said["a"], &said["b"]);
        }
    }
    // A code, a screen or a device beside it: a TV may be what signs in.
    let there = re(
        &THERE,
        r" (?:codes?|pin|numbers?|digits|screen|devices?|televisions?|tv .* tvs?|on|from|shows?|shown|displays?|displayed|ma|so|man hinh|thiet bi|tren|tu) ",
    );
    if there.is_match(&clause) {
        return clause;
    }
    NAMED
        .get_or_init(|| {
            pattern(&format!(
                r" (?P<a>(?:sign in|log in|login) (?:to|into)|dang nhap vao|(?:(?:sign in|log in|login) (?:to|into)|verify|confirm|activate|create)(?: (?:a|an|the|your|my))+) (?P<name>{SERVICES}) tv(?P<b> (?:account|email|subscription|membership))? "
            ))
        })
        .replace_all(&clause, |m: &regex::Captures| {
            let what = m.name("b").map_or("", |b| b.as_str());
            // "Sign in to your Pluto TV", "activate your Pluto TV": a TV, not an account.
            let bare = matches!(&m["a"], a if a.ends_with(" to") || a.ends_with(" into") || a.ends_with(" vao"));
            if what.is_empty() && !bare {
                m[0].to_owned()
            } else {
                format!(" {} {}{what} ", &m["a"], &m["name"])
            }
        })
        .into_owned()
}

/// An app, or another account, let into an account.
const APP: &str = r"(?x)
    \x20(?:authori[sz](?:e|ing)|activat(?:e|ing)|connect(?:ing)?|link(?:ing)?|approv(?:e|ing))
      (?:\x20(?:a|an|the|this|that|your|my|new|another|other))*(?:\x20\S+)?\x20(?:apps?|applications?|integrations?|clients?)\x20
    |\x20(?:connect(?:ing)?|link(?:ing)?)(?:\x20(?:a|an|the|this|that|your|my|new|another|other))*(?:\x20\S+)?\x20accounts?\x20
    |\x20authori[sz]ed\x20(?:oauth\x20)?(?:apps?|applications?)\x20
    |\x20(?:oauth|third\x20party)\x20(?:apps?|applications?|access|authori[sz]ation|consent)\x20
    |\x20(?:wants?|would\x20like|is\x20requesting|requests|is\x20asking)(?:\x20for)?\x20(?:to\x20access|access\x20to|permission)\x20
    |\x20(?:wants|would\x20like)\x20to\x20connect\x20to\x20
    |\x20muon(?:\x20duoc)?(?:\x20quyen)?\x20truy\x20cap\x20
    |\x20(?:allow|allowing|approve|authori[sz]e)(?:\x20\S+){0,3}\x20access\x20
    |\x20grant(?:ing)?(?:\x20\S+){1,3}\x20access\x20|\x20grant(?:ing)?\x20access\x20to\x20
    |\x20(?:allow|authori[sz]e|let)(?:\x20\S+){1,3}\x20to\x20(?:use|manage|view|read|control)(?:\x20\S+){0,3}\x20(?:accounts?)\x20
    |\x20cho\x20phep(?:\x20\S+){1,3}\x20truy\x20cap\x20
    |\x20(?:uy\x20quyen|cap\x20quyen|cho\x20phep|kich\x20hoat|lien\x20ket|ket\x20noi)(?:\x20(?:cac|mot|nhung|them|voi|cho|toi|den))*\x20ung\x20dung\x20
    |\x20(?:lien\x20ket|ket\x20noi)(?:\x20(?:cac|mot|nhung|them|voi|cho|toi|den))*\x20tai\x20khoan\x20
    |\x20cap\x20quyen(?:\x20\S+){0,2}\x20truy\x20cap\x20";

fn code_there(clause: &str) -> bool {
    static CODE: OnceLock<Regex> = OnceLock::new();
    re(&CODE, CODE_THERE).is_match(clause)
}

fn lets_device_in(clause: &str) -> bool {
    static DEVICES: OnceLock<Regex> = OnceLock::new();
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static NEW: OnceLock<Regex> = OnceLock::new();
    static THERE: OnceLock<Regex> = OnceLock::new();
    let alert = re(&NEW, NEW_DEVICE_SIGN_IN);
    re(&DEVICES, DEVICE).is_match(clause)
        || code_there(clause)
        || re(&THERE, SIGN_IN_THERE).is_match(clause)
        || re(&NAMED, DEVICE_NAMED).is_match(&alert.replace_all(clause, " "))
}

/// Whether a text is about authorizing, activating or connecting a device or an app, or linking
/// an account. "Activate your account" and "a new device signed in" are not.
pub(super) fn lets_in(text: &str) -> bool {
    spoken(text).iter().flatten().any(Clause::lets_in)
}

/// A clause of a text.
struct Clause {
    words: String,
    /// The words without what they say about the user's own access, or warn of.
    others: String,
    /// It warns that somebody may get in, and zptah can not tell what from.
    warns: bool,
}

impl Clause {
    fn lets_in(&self) -> bool {
        static APPS: OnceLock<Regex> = OnceLock::new();
        lets_device_in(&self.words) || re(&APPS, APP).is_match(&self.others)
    }
}

/// The clauses of each sentence of a text.
fn spoken(text: &str) -> Vec<Vec<Clause>> {
    static SELF: OnceLock<Regex> = OnceLock::new();
    static WARNING: OnceLock<Regex> = OnceLock::new();
    static SHARES: OnceLock<Regex> = OnceLock::new();
    static ENTERS: OnceLock<Regex> = OnceLock::new();
    let warning = re(&WARNING, WARNS);
    // This clause and the two before it: "Never share this code. It could allow ...".
    let mut before: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for sentence in sentences(text) {
        let mut parts = Vec::new();
        for words in clauses(sentence).into_iter().map(without_service_tv) {
            before.push(words.clone());
            let near = &before[before.len().saturating_sub(3)..];
            let warned = warning
                .captures(&words)
                .is_some_and(|m| m.name("you").is_none());
            let shares = near.iter().any(|c| re(&SHARES, SHARING).is_match(c));
            let enters = near.iter().any(|c| re(&ENTERS, ENTERING).is_match(c));
            let shared = warned && shares && !enters;
            let others = if shared {
                warning.replace_all(&words, " ").into_owned()
            } else {
                words.clone()
            };
            parts.push(Clause {
                others: without_cookies(&re(&SELF, YOURSELF).replace_all(&others, " ")),
                // "Do not share it or use it elsewhere" is about both.
                warns: warned && shares == enters,
                words,
            });
        }
        out.push(parts);
    }
    out
}

/// What a text away from the code says about letting a device, an app or another account in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum LetsIn {
    /// Nothing, or only in passing ("you can connect your devices later").
    No,
    /// It names it, and zptah can not tell whether that is what the code does.
    Unsure,
    /// It says so: "Acme wants to access your account", "authorize your device only if you
    /// started this".
    Yes,
}

/// What is said of this very step, whatever else the sentence says.
const THIS_STEP: &str = r" (?:only if|you (?:started|initiated|began|requested|trust|recogni[sz]e)|chi khi|chi neu|neu (?:chinh )?ban (?:da |vua )?(?:bat dau|thuc hien|yeu cau|khoi tao)) ";
const THIS_CODE: &str = r" (?:(?:this|the|your|following) code|ma (?:nay|sau|ben duoi)) ";
/// An app or an account that asks for access, accounts linked, a sign-in on a TV.
const CLEAR: &str = r"(?x)
    \x20(?:wants?|would\x20like|is\x20requesting|requests|is\x20asking)(?:\x20for)?\x20(?:to\x20access|access\x20to|permission)\x20
    |\x20muon(?:\x20duoc)?(?:\x20quyen)?\x20truy\x20cap\x20
    |\x20(?:link|connect)(?:ing)?(?:\x20\S+){0,4}\x20accounts?\x20(?:with|to\x20(?:your|my|the|an?|another))\x20
    |\x20(?:link|connect|add)(?:ing)?(?:\x20\S+){1,4}\x20(?:to|with)\x20(?:your|my)(?:\x20\S+)?\x20account\x20
    |\x20(?:allow|authori[sz]e|grant)(?:ing)?(?:\x20\S+){1,3}\x20(?:access\x20to|to\x20access)\x20(?:your|my)\x20
    |\x20(?:authori[sz]e|approve)(?:\x20(?:a|an|the|this|that|your|new))*(?:\x20\S+)?\x20(?:apps?|applications?)\x20
    |\x20(?:sign\x20in|log\x20in|login)\x20(?:to|into)(?:\x20(?:a|the|this|your|my|smart))*(?:\x20\S+)?\x20(?:tvs?|terminals?|cli)\x20
    |\x20dang\x20nhap\x20(?:vao|tren)(?:\x20\S+){0,2}\x20(?:tv|tivi|ti\x20vi)\x20
    |\x20devices?\x20(?:authori[sz]ation|activation|codes?|pairing|linking)\x20
    |\x20ma\x20(?:kich\x20hoat\x20|xac\x20thuc\x20|xac\x20minh\x20)?thiet\x20bi\x20
    |\x20cho\x20phep(?:\x20\S+){1,3}\x20truy\x20cap\x20
    |\x20lien\x20ket(?:\x20\S+){0,2}\x20tai\x20khoan(?:\x20\S+){0,4}\x20(?:voi|vao|den)\x20
    |\x20(?:lien\x20ket|ket\x20noi)(?:\x20\S+){1,4}\x20(?:voi|vao|den)\x20tai\x20khoan\x20";
/// "You can connect", and when: only some other time is in passing. "Anytime" alone is not: "connect
/// your TV to watch anytime" is about now.
const CAN: &str = r" (?:you (?:can|could|may|will be able to)|youll be able to|ban (?:co the|se co the))(?: (?:also|always|still|then|cung|van))?";
const TO_CONNECT: &str = r" (?:connect|link|pair|add|register|activate|sign in|log in|ket noi|lien ket|ghep noi|ghep doi|them|kich hoat|dang ky|dang nhap)";
const SIGNED_UP: &str = r"(?:after|once) (?:signing up|you sign up|you join|you have signed up|you have an account)|sau khi dang ky";
const LATER: &str = r"later(?: on)?|some other time|sau nay|luc khac|in(?: your| the)?(?: account)? settings|trong(?: phan)? cai dat";
/// What is never only in passing: an access asked for or granted ("at any time" says how long), and
/// one that can be taken back later. Left are things to connect, link or pair.
const NOT_PASSING: &str = r" (?:(?:wants?|would like|is requesting|requests|is asking)(?: for)? (?:to access|access to|permission)|muon(?: duoc)?(?: quyen)? truy cap|(?:allow|authori[sz]|approv|grant|permit)(?:e|es|s|ed|ing)?|lets?|gives?|giving|cho phep|cap quyen|uy quyen|revok(?:e|ed|ing)|remove|undo|cancel|disconnect|unlink|withdraw|thu hoi|huy|go bo|xoa) ";
/// "We never ask you to link your account with an app."
const NEVER_ASKS: &str = r" (?:(?:never|not|wont|dont) (?:ask|request|require|prompt)|khong(?: bao gio)? (?:yeu cau|hoi)) ";

/// What a text anywhere on a page or in a mail says ([`LetsIn`]), sentence by sentence.
pub(super) fn anywhere(text: &str) -> LetsIn {
    spoken(text)
        .iter()
        .map(|sentence| sentence_lets_in(sentence))
        .max()
        .unwrap_or(LetsIn::No)
}

/// [`anywhere`] for the body of a mail, whose lines may be broken.
pub(super) fn mail_lets_in(body: &str) -> LetsIn {
    anywhere(&unwrapped(body))
}

fn sentence_lets_in(parts: &[Clause]) -> LetsIn {
    static STEP: OnceLock<Regex> = OnceLock::new();
    static CODE: OnceLock<Regex> = OnceLock::new();
    static CLEARLY: OnceLock<Regex> = OnceLock::new();
    static NEVER: OnceLock<Regex> = OnceLock::new();
    let this_step = parts
        .iter()
        .any(|c| re(&STEP, THIS_STEP).is_match(&c.words));
    let clear = if parts
        .iter()
        .any(|c| re(&NEVER, NEVER_ASKS).is_match(&c.words))
    {
        LetsIn::Unsure
    } else {
        LetsIn::Yes
    };
    parts
        .iter()
        .enumerate()
        .filter(|(_, c)| c.lets_in())
        .map(|(i, c)| {
            if this_step || code_there(&c.words) || re(&CODE, THIS_CODE).is_match(&c.words) {
                clear
            } else if in_passing(parts, i) {
                LetsIn::No
            } else if !c.warns && re(&CLEARLY, CLEAR).is_match(&c.others) {
                clear
            } else {
                LetsIn::Unsure
            }
        })
        .max()
        .unwrap_or(LetsIn::No)
}

/// Whether clause `i` says that it can be done some other time: "you can connect your TV later",
/// "later you can ...", "after signing up, you can ...". A word such as "later" elsewhere does not
/// say so ("connect your TV to watch later", "connect your TV, you can change it later").
fn in_passing(parts: &[Clause], i: usize) -> bool {
    static AFTER: OnceLock<Regex> = OnceLock::new();
    static BEFORE: OnceLock<Regex> = OnceLock::new();
    static LED: OnceLock<Regex> = OnceLock::new();
    static LEAD: OnceLock<Regex> = OnceLock::new();
    static NOT: OnceLock<Regex> = OnceLock::new();
    static NOW: OnceLock<Regex> = OnceLock::new();
    static MORE: OnceLock<Regex> = OnceLock::new();
    static CODE: OnceLock<Regex> = OnceLock::new();
    let words = &parts[i].words;
    // What it is for, or another time as well: "to watch", "now or later".
    let now = re(
        &NOW,
        r" (?:to|so|for|or|now|today|continue|de|hoac|hay|ngay|bay gio) ",
    );
    // A code to enter in the same sentence is for now: "connect it in settings, enter the code".
    let code = re(&CODE, r" (?:codes?|enter|entering|type|typing|ma|nhap) ");
    if re(&NOT, NOT_PASSING).is_match(words) || parts.iter().any(|c| code.is_match(&c.words)) {
        return false;
    }
    let after = AFTER.get_or_init(|| {
        pattern(&format!(
            r"{CAN}{TO_CONNECT}(?P<what>(?: \S+){{1,8}}?) (?:{LATER}|{SIGNED_UP}|sau $)(?P<rest>.*)$"
        ))
    });
    if let Some(said) = after.captures(words) {
        let more = re(&MORE, r" (?:and|va|roi) ");
        let what = format!("{} ", &said["what"]);
        return !more.is_match(&what)
            && !now.is_match(&what)
            && !now.is_match(&format!(" {} ", &said["rest"]));
    }
    let before = BEFORE.get_or_init(|| {
        pattern(&format!(
            r"^(?: (?:and|but|va|nhung))?(?: (?:{LATER}|{SIGNED_UP}){CAN}|{CAN} later){TO_CONNECT}(?P<rest> .*)$"
        ))
    });
    if let Some(said) = before.captures(words) {
        return !now.is_match(&said["rest"]);
    }
    let led = LED.get_or_init(|| pattern(&format!(r"^{CAN}{TO_CONNECT}(?P<rest> .*)$")));
    let lead = LEAD.get_or_init(|| pattern(&format!(r"^ (?:{LATER}|{SIGNED_UP}) $")));
    i > 0
        && lead.is_match(&parts[i - 1].words)
        && led
            .captures(words)
            .is_some_and(|said| !now.is_match(&said["rest"]))
}

/// [`anywhere`] for a heading the code field does not stand under: a part of the page with its own
/// subject, so what [`anywhere`] does not find clear is at most a doubt.
pub(super) fn heading_lets_in(text: &str) -> LetsIn {
    let said = anywhere(text);
    // "Authorize Acme" is clear only as a title.
    if !lets_in(text) && title_lets_in(text) {
        LetsIn::Unsure
    } else {
        said
    }
}

/// The texts next to a field without the sentences that name a device or an app only in passing.
pub(super) fn without_passing(texts: &[String]) -> String {
    texts
        .iter()
        .flat_map(|t| sentences(t))
        .filter(|s| !(lets_in(s) && anywhere(s) == LetsIn::No))
        .collect::<Vec<_>>()
        .join(" ")
}

/// [`lets_in`] for a title, a heading or a button, where "Authorize Acme" says it all.
pub(super) fn title_lets_in(text: &str) -> bool {
    const STARTS: [&str; 6] = [
        " authorize ",
        " authorise ",
        " authorization ",
        " authorisation ",
        " uy quyen ",
        " cap quyen ",
    ];
    lets_in(text)
        || clauses(text)
            .iter()
            // The label of a code field.
            .filter(|c| !c.starts_with(" authorization code "))
            .any(|c| STARTS.iter().any(|s| c.starts_with(s)))
}

/// Whether a page says it activates the account (or the email address) of a sign-up.
fn activates_account(text: &str) -> bool {
    static ACTIVATES: OnceLock<Regex> = OnceLock::new();
    let re = re(
        &ACTIVATES,
        r" (?:activat(?:e|ing)|kich hoat)(?: \S+){0,2} (?:account|email|profile|membership|tai khoan) | (?:account|email) activation ",
    );
    clauses(text).iter().any(|c| re.is_match(c))
}

/// A path as a person reads it: `/login/%64evice` is `/login/device`.
pub(super) fn decoded(path: &str) -> String {
    let plain = path.replace(['&', '=', '+', ';'], " ");
    url::form_urlencoded::parse(format!("p={plain}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or(plain)
}

/// The words of a route: `/login/deviceCode` is `" login device code "`.
fn route_words(path: &str) -> String {
    let path = decoded(path);
    let mut spaced = String::with_capacity(path.len() + 8);
    let mut lower = false;
    for c in path.chars() {
        if c.is_uppercase() && lower {
            spaced.push(' ');
        }
        lower = c.is_lowercase() || c.is_ascii_digit();
        // A letter's own marks (a decomposed `\u{ed}`) stay with it.
        let part = c.is_alphanumeric() || unicode_normalization::char::is_combining_mark(c);
        spaced.push(if part { c } else { ' ' });
    }
    super::folded(&spaced)
}

/// A route without its language (`/en-us/link`, `/fr/link`).
fn without_language(words: &str) -> String {
    static LANGUAGE: OnceLock<Regex> = OnceLock::new();
    re(&LANGUAGE, r"^ (?:[a-z]{2} [a-z]{2}|[a-z]{2}) (\S)")
        .replace(words, " $1")
        .into_owned()
}

/// Whether a route is one where a device or an app is authorized, or an account is linked.
fn route_lets_in(path: &str) -> bool {
    static ROUTES: OnceLock<Regex> = OnceLock::new();
    static WHOLE: OnceLock<Regex> = OnceLock::new();
    let words = route_words(path);
    re(
        &ROUTES,
        r"(?x)
        \x20(?:devices?\S*|authori[sz]e|authori[sz]ation|user\x20?code|pairing|thiet\x20bi|uy\x20quyen|cap\x20quyen)\x20
        |\x20oauth2?(?:\x20\S+)*\x20(?:auth|allow|approve|grant|consent)\x20
        |\x20(?:link|connect|pair)(?:\x20(?:a|an|the|your|new))?\x20(?:accounts?|apps?|tvs?|clients?)\x20
        |\x20activate(?:\x20(?:a|an|the|your|new))?\x20(?:apps?|\S*tvs?|clients?)\x20
        |\x20(?:accounts?|apps?|integrations?)\x20(?:link|linking|connect)\x20
        |\x20tvs?\x20(?:activate|activation|code|login|log\x20in|signin|sign\x20in|auth|link|pair|connect|enter)\x20
        |\x20(?:login|log\x20in|signin|sign\x20in|auth|code)\x20tvs?\x20
        |\x20cli\x20(?:login|auth|signin|sign\x20in|link)\x20|\x20(?:login|auth|signin|sign\x20in)\x20cli\x20
        |\x20(?:lien\x20ket|ket\x20noi)\x20(?:tai\x20khoan|ung\x20dung)\x20",
    )
    .is_match(&words)
        || re(
            &WHOLE,
            r"^ (?:link|connect|pair|cli|(?:my|android|smart)?tv(?:\d*|signin|login|activate|link)) $",
        )
        .is_match(&without_language(&words))
}

/// [`route_lets_in`] for an address: its path, a route kept in the query (`?route=login/device`)
/// and the code of a device request (`?user_code=`).
pub(super) fn address_lets_in(url: &url::Url, kept: &[(String, String)]) -> bool {
    const ROUTE_KEYS: [&str; 7] = ["route", "page", "view", "action", "step", "flow", "r"];
    const HOSTS: [&str; 4] = ["device", "devices", "activate", "pair"];
    // A streaming site may live at `tv.`, sign-up included: only where a code is entered.
    const ON_TV: [&str; 6] = [
        " enter ",
        " code ",
        " activate ",
        " link ",
        " pair ",
        " connect ",
    ];
    let host = url.host_str().unwrap_or("").to_lowercase();
    host.split_once('.').is_some_and(|(name, rest)| {
        rest.contains('.')
            && (HOSTS.contains(&name)
                || name == "tv"
                    && ON_TV.contains(&without_language(&route_words(url.path())).as_str()))
    }) || route_lets_in(url.path())
        || kept.iter().any(|(key, value)| {
            let key = key.to_lowercase();
            matches!(key.as_str(), "user_code" | "usercode" | "device_code")
                || (value.contains('/') || ROUTE_KEYS.contains(&key.as_str()))
                    && route_lets_in(value)
        })
}

/// Whether the page is `/activate` or under it (`/activate/roku`): where a TV or a device is let
/// in, unless the address or the page (`texts`) says that it activates the account.
pub(super) fn activates_device(url: &str, texts: &[&str]) -> bool {
    static ROUTE: OnceLock<Regex> = OnceLock::new();
    static OWN: OnceLock<Regex> = OnceLock::new();
    let bare = |path: &str| {
        let words = without_language(&route_words(path));
        re(&ROUTE, r"^ (?:activate|kich hoat) ").is_match(&words)
            && !re(
                &OWN,
                r" (?:accounts?|email|e mail|users?|profile|membership|tai khoan) ",
            )
            .is_match(&words)
    };
    url::Url::parse(url)
        .is_ok_and(|u| bare(u.path()) || u.fragment().is_some_and(|f| f.contains('/') && bare(f)))
        && !texts.iter().any(|t| activates_account(t))
}

// ---- reset notices and safety advice ----

/// The sentences of a text. A dot inside an address ends none.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let last = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if c == '\n' || matches!(c, '.' | '!' | '?') && last {
            out.push(&text[from..at + c.len_utf8()]);
            from = at + c.len_utf8();
        }
    }
    if from < text.len() {
        out.push(&text[from..]);
    }
    out
}

/// "If this wasn't you", "if you didn't request this".
const NOT_MINE: &str = r"(?x)
    \x20(?:wasnt|was\x20not|isnt|is\x20not)\x20you\x20|\x20khong\x20phai(?:\x20la)?\x20ban\x20
    |\x20(?:didnt|did\x20not)(?:\x20\S+)?\x20(?:request|ask|make|start|initiate|attempt|expect|sign\x20up|try|create\x20(?:an|this|the|your|a\x20new)(?:\x20\S+)?\x20account|create\x20this)\x20
    |\x20khong(?:\x20\S+)?\x20(?:yeu\x20cau|thuc\x20hien)\x20";
/// What to do then: "change your password", "we recommend turning on two-factor authentication".
const ADVICE: &str = r"(?:chang(?:e|ing)|reset(?:ting)?|updat(?:e|ing)|secur(?:e|ing)|protect(?:ing)?|enabl(?:e|ing)|turn(?:ing)? on|recover(?:ing)?|regain(?:ing)?|doi|thay doi|dat lai|bat|bao ve|khoi phuc) ";
/// The words that may stand before the verb. Only these: "someone may be trying to reset your
/// password" and "contact us to stop resetting it" say what the mail is about.
const LEADS_IN: &str = r"(?:(?:and|or|then|so|but|please|you|we|should|must|can|may|might|want|need|to|strongly|highly|recommend|suggest|advise|that|immediately|also|now|first|click|tap|here|the|link|button|below|log|sign|in|into|your|account|safely|ignore|disregard|this|it|email|mail|message|contact|us|support|hay|vui|long|xin|ban|nen|can|nhanh|chong|ngay|lap|tuc|dang|nhap|va|hoac) )*";
/// What such a clause says when it is no advice but tells what the mail is for.
const NO_ADVICE: &str = r" (?:password (?:reset|change|recovery)|account recovery|requests? to|requested|(?:ignore|disregard)(?: \S+){1,2} reset|otherwise|if you did|if it was|neu la ban|nguoc lai|yeu cau (?:dat lai|doi|thay doi|khoi phuc|lay lai)) ";
/// A clause that takes a code to do what it says.
const TAKES_CODE: &str = r" (?:use|using|with|enter|entering|type|nhap|dung|su dung|voi)(?: \S+){0,4} (?:codes?|passcode|otp|pin|ma|\S*\d{3,}\S*) ";

/// A mail without its "if this wasn't you, change your password" advice. Only the advice goes:
/// what the rest of the sentence says ("use this code to reset your password, or ...") stays, and
/// so does a sentence that has the code, or is followed by it.
pub(super) fn without_safety_advice(text: &str, code: &str) -> String {
    static NOT_ME: OnceLock<Regex> = OnceLock::new();
    static STARTS: OnceLock<Regex> = OnceLock::new();
    static BEFORE: OnceLock<Regex> = OnceLock::new();
    static AFTER: OnceLock<Regex> = OnceLock::new();
    static TAKES: OnceLock<Regex> = OnceLock::new();
    static PURPOSE: OnceLock<Regex> = OnceLock::new();
    let not_mine = re(&NOT_ME, NOT_MINE);
    let purpose = re(&PURPOSE, NO_ADVICE);
    let advice = STARTS.get_or_init(|| pattern(&format!("^ {LEADS_IN}{ADVICE}")));
    // "Change your password if this wasn't you."
    let before = re(
        &BEFORE,
        r"^ (?:(?:and|or|please|hay|vui long) )*(?:(?:change|reset|update) your(?: \S+)? password|(?:doi|thay doi|dat lai) mat khau)(?: (?:now|immediately|right away|at once|ngay))? (if|neu) ",
    );
    // The same with no comma: "if this wasn't you change your password".
    let after = AFTER.get_or_init(|| {
        pattern(&format!(
            r"( (?:wasnt|was not|isnt|is not) you| khong phai(?: la)? ban (?:hay|vui long|xin)| (?:request|make) (?:this|it)(?: (?:code|email|mail|message|request))?) (?:(?:please|then|you should|immediately) )*{ADVICE}.*$"
        ))
    });
    let takes = re(&TAKES, TAKES_CODE);
    let has_code = |s: &str| -> bool {
        let s: String = s.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
        !code.is_empty() && s.contains(code)
    };
    let all = sentences(text);
    let mut out = String::with_capacity(text.len());
    // "Wasn't you? Change your password."
    let mut asked = false;
    for (n, sentence) in all.iter().enumerate() {
        let parts = clauses(sentence);
        if parts.is_empty() {
            out.push_str(sentence);
            continue;
        }
        let question = sentence.trim_end().ends_with('?');
        // "You did not create a password" is a statement, not a condition.
        let at = parts.iter().position(|c| {
            not_mine.is_match(c) && (question || c.contains(" if ") || c.contains(" neu "))
        });
        let from = if asked { Some(0) } else { at.map(|i| i + 1) };
        let Some(from) = from else {
            out.push_str(sentence);
            continue;
        };
        asked = question && at == Some(parts.len() - 1);
        let next = all[n + 1..].iter().find(|s| !clauses(s).is_empty());
        let keeps = sentence.trim_end().ends_with(':')
            || has_code(sentence)
            || next.is_some_and(|s| has_code(s))
            || parts.iter().any(|c| takes.is_match(c))
            || parts[from..].iter().any(|c| purpose.is_match(c));
        if keeps {
            out.push_str(sentence);
            continue;
        }
        for (i, clause) in parts.iter().enumerate() {
            if i >= from && advice.is_match(clause) {
                continue;
            }
            let mut kept = clause.clone();
            if Some(i) == at {
                kept = before.replace(&kept, " $1 ").into_owned();
                // Not when it says what the mail is for.
                if let Some(m) = not_mine.find(&kept) {
                    let tail = format!(" {}", &kept[m.end()..]);
                    if !purpose.is_match(&tail) {
                        kept = after.replace(&kept, "$1 ").into_owned();
                    }
                }
            }
            out.push_str(kept.trim());
            out.push_str(", ");
        }
        out.push('\n');
    }
    out
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

/// The text after a code without a bare "Forgot your password?", a link of a standard footer: only
/// when nothing but other short footer lines follow it.
pub(super) fn without_forgot_link(text: &str) -> String {
    static LINK: OnceLock<Regex> = OnceLock::new();
    static GOES_ON: OnceLock<Regex> = OnceLock::new();
    static FOOTER: OnceLock<Regex> = OnceLock::new();
    let link = re(
        &LINK,
        r"^ (?:forgot|forgotten|quen)(?: \S+){0,2} (?:password|mat khau) $",
    );
    let goes_on = re(
        &GOES_ON,
        r" (?:codes?|it|one|enter|type|pick|using|choose|set|create|above|ma|nhap|dung|su dung) ",
    );
    let footer = re(
        &FOOTER,
        r" (?:unsubscribe|privacy|terms|copyright|all rights reserved|huy dang ky) ",
    );
    let all = sentences(text);
    let mut out = String::with_capacity(text.len());
    for (n, sentence) in all.iter().enumerate() {
        let bare = matches!(clauses(sentence).as_slice(), [one] if link.is_match(one));
        let ends = all[n + 1..].concat().lines().map(super::folded).all(|l| {
            !goes_on.is_match(&l) && (l.split_whitespace().count() <= 5 || footer.is_match(&l))
        });
        if !(bare && ends) {
            out.push_str(sentence);
        }
    }
    out
}

/// A plain-text mail breaks its lines at a fixed width: a long line goes on in the next one.
fn unwrapped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim();
        out.push_str(line);
        let ends = line.is_empty() || line.ends_with(['.', '!', '?', ':', ';']);
        out.push(if !ends && line.chars().count() >= 50 {
            ' '
        } else {
            '\n'
        });
    }
    out
}

const RESETS: &str = r" (?:(?:reset|resets|resetting|recover|recovering|restore|restoring)(?: \S+){0,3} (?:password|passcode|passphrase)s?|(?:recover|recovering|restore|regain|unlock)(?: \S+){0,3} accounts?|(?:set|setting|create|creating|choose|choosing|pick)(?: \S+){0,2} new (?:password|passcode|passphrase)|password (?:reset|recovery)|account recovery|(?:dat lai|khoi phuc|lay lai|cap lai)(?: \S+){0,2} mat khau|tao(?: \S+)? mat khau moi|khoi phuc(?: \S+){0,2} tai khoan) ";
const CHANGES: &str = r" (?:(?:change|changing)(?: \S+){0,3} (?:password|passcode|passphrase)s?|password change|(?:doi|thay doi)(?: \S+){0,2} mat khau) ";
const ASKED_FOR: &str = r" (?:requests?|requested|asked|codes?|otp|passcode|yeu cau|ma) ";
const TOLD_HOW: &str = r" (?:received?|link|below|button|enter|follow|steps|instructions|nhan duoc|lien ket|nhap|su dung|nhan vao) ";
const NEVER_SHARE: &str =
    r" (?:(?:never|not|dont) (?:share|give|tell|forward|send)|khong chia se) ";
const FORGETS: &str = r" (?:forget|forgot|forgotten|quen) ";

/// Whether the body of a mail says somewhere that it is there to reset a password, recover an
/// account or let a device in. The footer of an ordinary mail names a password too ("Forgot your
/// password?", "change your password at any time"), so naming it is not enough: the sentence has
/// to say it was asked for, or how it is done, or be the headline.
pub(super) fn reset_notice(body: &str, code: &str) -> bool {
    static RESET: OnceLock<Regex> = OnceLock::new();
    static CHANGE: OnceLock<Regex> = OnceLock::new();
    static ASKED: OnceLock<Regex> = OnceLock::new();
    static HOW: OnceLock<Regex> = OnceLock::new();
    static FORGET: OnceLock<Regex> = OnceLock::new();
    static DEVICE_CELL: OnceLock<Regex> = OnceLock::new();
    static SHARES: OnceLock<Regex> = OnceLock::new();
    let whole = unwrapped(body);
    let body = without_safety_advice(&whole, code);
    // One of the first lines, and nothing else on it: "Reset your password".
    let headline = body
        .lines()
        .map(super::folded)
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .enumerate()
        .filter(|(_, l)| l.split_whitespace().count() <= 5)
        .any(|(n, l)| {
            re(&RESET, RESETS).is_match(&l)
                || re(&CHANGE, CHANGES)
                    .find(&l)
                    .is_some_and(|m| m.start() == 0)
                || n == 0
                    && re(&FORGET, FORGETS).is_match(&l)
                    && (l.contains(" password") || l.contains(" mat khau"))
                || SECURITY_PHRASES
                    .iter()
                    .any(|p| l.contains(&format!(" {p} ")))
        });
    if headline
        || clauses(&whole)
            .into_iter()
            .map(without_service_tv)
            .any(|c| re(&DEVICE_CELL, BODY_DEVICE).is_match(&c))
    {
        return true;
    }
    let says_so = sentences(&body).into_iter().any(|sentence| {
        let s = super::folded(sentence);
        // "Never share this code, even if someone asks you to reset your password."
        let named = re(&RESET, RESETS)
            .find(&s)
            .or_else(|| re(&CHANGE, CHANGES).find(&s));
        let shares = re(&SHARES, NEVER_SHARE).find(&s);
        if matches!((shares, named), (Some(a), Some(b)) if a.start() < b.start()) {
            return false;
        }
        let resets = re(&RESET, RESETS).is_match(&s);
        if !resets && !re(&CHANGE, CHANGES).is_match(&s) {
            return false;
        }
        re(&ASKED, ASKED_FOR).is_match(&s)
            || resets && re(&HOW, TOLD_HOW).is_match(&s) && !re(&FORGET, FORGETS).is_match(&s)
    });
    says_so
}

// ---- hiding a code ----

/// Codes shorter than this are also parts of refs, prices and addresses.
const SHORT: usize = 6;
const HIDDEN: &str = "[vault value]";

/// Hides a code in a text. A short one only where it stands by itself: not inside a longer word or
/// number (`e1234`, `12345`, `1234.50`), not as a price, and not in an address, unless the word
/// before it names it (`?code=1234`, `/verify/1234`). With `addresses` (the logs) it is hidden in
/// an address too.
pub(in crate::mono::browser::ardia::upstream) fn scrub_code(
    text: String,
    code: &str,
    addresses: bool,
) -> String {
    if code.chars().count() >= SHORT || code.is_empty() {
        return crate::mono::vault::scrub(text, code);
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(code) {
        let (before, after) = (&text[..at], &text[at + code.len()..]);
        if at >= done && stands_alone(before, after, addresses) {
            out.push_str(&text[done..at]);
            out.push_str(HIDDEN);
            done = at + code.len();
        }
    }
    out.push_str(&text[done..]);
    out
}

fn stands_alone(before: &str, after: &str, addresses: bool) -> bool {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static ESCAPE: OnceLock<Regex> = OnceLock::new();
    static MONEY_BEFORE: OnceLock<Regex> = OnceLock::new();
    static MONEY_AFTER: OnceLock<Regex> = OnceLock::new();
    static PORT: OnceLock<Regex> = OnceLock::new();
    static ENCODED: OnceLock<Regex> = OnceLock::new();
    // Only the end of what stands before is looked at.
    let mut from = before.len().saturating_sub(300);
    while !before.is_char_boundary(from) {
        from += 1;
    }
    let before = &before[from..];
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (last, next) = (before.chars().next_back(), after.chars().next());
    // `\n1234` in JSON: the letter belongs to the escape.
    let escape = re(&ESCAPE, r"\\(?:[nrtbf]|u[0-9a-fA-F]{4})$").is_match(before);
    if word(next) {
        return false;
    }
    if re(
        &NAMED,
        r"(?i)(?:code|otp|pin|token|verify|verification|confirm|mã|xac-?nhan)(?:[=/:_-]|%(?:3d|2f|3a))$",
    )
    .is_match(before)
    {
        return true;
    }
    // `%2F1234`: the letter belongs to an encoded slash.
    let encoded = re(&ENCODED, r"%[0-9a-fA-F]{2}$").is_match(before);
    if word(last) && !escape && !encoded {
        return false;
    }
    // A part of a longer number: 1,234 or 1234.50 or 555-1234.
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let run = after
        .chars()
        .skip(1)
        .take_while(char::is_ascii_digit)
        .count();
    if last.is_some_and(|c| ".-/:".contains(c)) && digit(before.chars().rev().nth(1))
        || next.is_some_and(|c| ".-/:".contains(c)) && run > 0
        // `1234,50`, not the list `1234,5678`.
        || next == Some(',') && (1..=2).contains(&run)
    {
        return addresses && last == Some('/');
    }
    if re(
        &MONEY_BEFORE,
        r"(?i)(?:[$€£¥₫]|\b(?:USD|EUR|GBP|VND))[ \u{a0}]?$",
    )
    .is_match(before)
        || re(
            &MONEY_AFTER,
            r"(?i)^[ \u{a0}]?(?:[$€£¥₫%]|(?:USD|EUR|GBP|VND|đ|đồng)\b)",
        )
        .is_match(after)
    {
        return false;
    }
    if addresses {
        return true;
    }
    // The run of characters it is in: an address has a slash, an at sign or a port.
    let ends = |c: char| c.is_whitespace() || "\"'`()[]{}<>|\\".contains(c);
    let head = before.rsplit(ends).next().unwrap_or("");
    let tail = after.split(ends).next().unwrap_or("");
    let port = re(&PORT, r"(?i)(?:localhost|[\w-]+\.[\w.-]+):$").is_match(head);
    // `order-1234` is one word.
    let joined = |c: Option<char>, then: Option<char>| c == Some('-') && word(then);
    !(port
        || head.contains(['/', '@', '?', '%'])
        || tail.starts_with('@')
        || !head.is_empty() && tail.starts_with('/')
        || joined(last, before.chars().rev().nth(1))
        || joined(next, after.chars().nth(1)))
}
