//! Whether the user's message asks to stop watching Slack threads: a gate, not a reading of it.
//!
//! It is strict on purpose. A clause has to be the request and nothing else: "remove", and then
//! only known words about the threads ([`ABOUT`], names, numbers). One word that may forbid, leave
//! out, put off, ask or report ([`SHUTS`]) anywhere in the message keeps it shut. A request it does
//! not understand costs one question: the Mono names the threads, and a "yes" is enough. English
//! and Vietnamese, with and without accents.
use crate::mono::owner_words::unquoted;
use regex::Regex;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// The longest answer read as a plain "yes", and the longest message read as a request (a longer
/// one may hold pasted text).
const SHORT_ANSWER: usize = 80;
const SHORT_MESSAGE: usize = 500;

const THREAD: &[&str] = &["thread", "threads", "luồng", "luong"];
/// What may stand with "thread" in a request.
const ABOUT: &[&str] = &[
    "the", "a", "all", "any", "both", "every", "of", "these", "those", "this", "that", "my",
    "mine", "your", "our", "their", "his", "her", "its", "them", "it", "other", "others", "old",
    "older", "oldest", "earlier", "previous", "former", "removed", "con", "finished", "done",
    "answered", "stale", "unused", "idle", "watched", "slack", "dot", "dots", "mono", "monos",
    "quoted", "one", "ones", "two", "three", "four", "five", "only", "up", "out", "away", "too",
    "also", "please", "pls", "now", "for", "me", "are", "is", "which", "thanks", "hết", "het",
    "giúp", "giup", "hộ", "dùm", "em", "anh", "chị", "mình", "minh", "tôi", "toi", "cho", "tất",
    "tat", "cả", "ca", "các", "cac", "những", "nhung", "mấy", "may", "cái", "cai", "cũ", "cu",
    "của", "cua", "đó", "này", "nay", "kia", "khác", "khac", "nó", "chúng", "chung", "đi", "di",
    "luôn", "luon", "nhé", "nhe", "nha", "ạ", "với", "voi", "nữa", "nua", "hai", "ba", "bốn",
    "năm", "xong", "do", "and", "và", "va",
];
/// "Remove them": what was spoken of just before.
const THEM: &[&str] = &[
    "it", "them", "all", "these", "those", "this", "that", "both", "of", "the", "please", "pls",
    "now", "too", "up", "out", "away", "for", "me", "hết", "het", "nó", "chúng", "chung", "đi",
    "di", "luôn", "luon", "nhé", "nhe", "nha", "ạ", "với", "voi", "giúp", "giup", "hộ", "dùm",
    "cho", "em", "anh", "chị", "mình", "minh", "tôi", "toi", "tất", "tat", "cả", "ca", "các",
    "cac", "mấy", "may", "cái", "cai", "đó", "này", "nay", "thanks",
];
/// One of these anywhere, and the Mono has to ask.
const SHUTS: &[&str] = &[
    // It may be forbidden, or something is left out.
    "not",
    "no",
    "none",
    "nothing",
    "neither",
    "nor",
    "never",
    "without",
    "cannot",
    "avoid",
    "refrain",
    "forbid",
    "forbids",
    "forbidden",
    "prohibit",
    "prohibited",
    "disallow",
    "disallowed",
    "nobody",
    "hold",
    "wait",
    "except",
    "excluding",
    "besides",
    "unless",
    "but",
    "instead",
    "rather",
    "than",
    "apart",
    "aside",
    "keep",
    "keeps",
    "keeping",
    "leave",
    "leaving",
    "stay",
    "stays",
    "remain",
    "remains",
    "stop",
    "stopping",
    "quit",
    "cancel",
    "undo",
    "restore",
    "forget",
    "bad",
    "wrong",
    "mistake",
    "against",
    "object",
    "đừng",
    "đưng",
    "dung",
    "chớ",
    "chẳng",
    "chả",
    "cấm",
    "cam",
    "khoan",
    "tránh",
    "trừ",
    "tru",
    "chừa",
    "nghiêm",
    "không",
    "khong",
    "ko",
    "hông",
    "chưa",
    "chua",
    "giữ",
    "giu",
    "nguyên",
    "thay",
    "ngoài",
    "khỏi",
    "khoi",
    "nhưng",
    "dừng",
    "ngừng",
    "ngưng",
    "ngung",
    "thôi",
    "thoi",
    "huỷ",
    "hủy",
    "huy",
    "hoãn",
    "tạm",
    "nhầm",
    "nham",
    // It is for later, or depends on something.
    "until",
    "if",
    "when",
    "once",
    "before",
    "after",
    "later",
    "tomorrow",
    "tonight",
    "next",
    "soon",
    "first",
    "ask",
    "check",
    "confirm",
    "approve",
    "nếu",
    "neu",
    "khi",
    "sau",
    "trước",
    "truoc",
    "mai",
    "lát",
    "đợi",
    "chờ",
    "hỏi",
    "hoi",
    "duyệt",
    "đã",
    // Somebody else's words, or words about words.
    "said",
    "says",
    "say",
    "saying",
    "asked",
    "asks",
    "told",
    "tells",
    "wrote",
    "writes",
    "suggested",
    "suggests",
    "claims",
    "message",
    "translate",
    "summarize",
    "summarise",
    "example",
    "nói",
    "noi",
    "bảo",
    "bao",
    "kêu",
    "nhắn",
    "viết",
    "dịch",
    "cách",
    "tại",
    "sao",
    "why",
    "how",
    "who",
    "did",
    "does",
    "should",
];
const AGREES: &[&str] = &[
    "yes", "yep", "yeah", "yup", "ok", "okay", "oke", "sure", "vâng", "vang", "dạ", "ừ", "ừm",
    "uh", "uhm", "ờ", "đúng", "được", "duoc", "đồng", "có",
];
/// What may follow a yes, besides [`THEM`].
const AGREED: &[&str] = &[
    "go", "ahead", "do", "right", "you", "can", "thread", "threads", "remove", "delete", "unwatch",
    "xoá", "xóa", "xoa", "gỡ", "ý", "y", "rồi", "roi", "cứ",
];
/// These can take an offer back too ("drop it", "bỏ đi"), so they need a yes and "them".
const DROPS: &[&str] = &["drop", "bỏ", "bo"];

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

fn has(list: &[&str], word: &str) -> bool {
    list.contains(&word)
}

/// The user's own words, lower case, with "stop watching" and "don't follow … any more" as
/// "unwatch" and without the denials that only describe a thread ("no longer needed").
fn plain(text: &str) -> String {
    static NOT: OnceLock<Regex> = OnceLock::new();
    static PAIR: OnceLock<Regex> = OnceLock::new();
    static LIST: OnceLock<Regex> = OnceLock::new();
    static STOP: OnceLock<Regex> = OnceLock::new();
    static DROP: OnceLock<Regex> = OnceLock::new();
    static UNNEEDED: OnceLock<Regex> = OnceLock::new();
    static THANKS: OnceLock<Regex> = OnceLock::new();
    let text = unquoted(text, |_| Some("quoted".into()));
    let text = text.nfc().collect::<String>().to_lowercase();
    let text = text.replace(['’', 'ʼ'], "'");
    let text = regex(&NOT, r"n't\b|\bdont\b").replace_all(&text, |m: &regex::Captures| {
        if &m[0] == "dont" {
            "do not"
        } else {
            " not"
        }
    });
    let text = regex(&PAIR, r"\btheo (?:dõi|doi|dỏi)\b").replace_all(&text, "theodoi");
    let text =
        regex(&THANKS, r"\b(?:cảm|cam) (?:ơn|on)\b|\bthank you\b").replace_all(&text, "thanks");
    // "Xoá … khỏi danh sách theo dõi", "remove … from the watch list".
    let text = regex(
        &LIST,
        r"(\w\s+)(?:khỏi|khoi|from)\s+(?:the\s+)?(?:danh sách|danh sach|watch ?list|list)(?:\s+theodoi)?\b",
    )
    .replace_all(&text, "${1}");
    // "Stop watching", "ngừng theo dõi", "bỏ theo dõi".
    let text = regex(
        &STOP,
        r"\b(?:(?:stop|quit)\s+(?:watching|following|listening\s+to)|(?:dừng|ngừng|ngưng|ngung|thôi|thoi|bỏ|bo|huỷ|hủy|huy)\s+theodoi|unfollow)\b",
    )
    .replace_all(&text, "unwatch");
    // "Do not watch it any more", at the start of a clause: "I do not follow" asks for nothing.
    let text = regex(
        &DROP,
        r"(^|[.!;,\n]\s*)(?:(?:please|pls|ok|okay)\s+)?(?:do\s+not|no\s+need\s+to|đừng|dung|khỏi|khoi|không\s+cần|khong\s+can)\s+(?:watch|follow|theodoi)\b",
    )
    .replace_all(&text, "${1}unwatch");
    regex(
        &UNNEEDED,
        r"(?:\b(?:(?:they|it)\s+)?(?:is|are)\s+|\bi\s+)?\b(?:any ?more|no longer (?:needed|used|active|relevant|need (?:it|them))|not (?:needed|used|active|relevant) any ?more|do not need (?:it|them|those|these)(?: any ?more)?|(?:không|khong|ko) (?:còn (?:cần|dùng|xài)|(?:cần|can|dùng|dung|xài|xai)(?: đến| den| tới| toi)? (?:nữa|nua)))\s*([,.;!\n)]|$)",
    )
    .replace_all(&text, "${1}")
    .into_owned()
}

/// What follows a question mark or a colon is not read for who said it: the Mono asks.
fn plainly_asked(text: &str) -> bool {
    static COLON: OnceLock<Regex> = OnceLock::new();
    static ASKS: OnceLock<Regex> = OnceLock::new();
    if text.chars().count() > SHORT_MESSAGE || regex(&COLON, r":(\s|$)").is_match(text) {
        return false;
    }
    // "Can you remove them?" is a request; any other question is a question.
    let asks = regex(
        &ASKS,
        r"^\s*(?:(?:please|ok|okay|hey|hi|and|so)[\s,]+)*(?:can|could|will|would) you\b",
    );
    text.match_indices('?').all(|(at, _)| {
        let from = text[..at]
            .rfind(['.', '!', '?', ';', '\n'])
            .map_or(0, |n| n + 1);
        asks.is_match(&text[from..at])
    })
}

type Clause = Vec<String>;

/// The clauses of the text. `joined`: "and" does not end one ("the Writer and Coder threads").
fn clauses(text: &str, joined: bool) -> Vec<Clause> {
    static WORDS: OnceLock<Regex> = OnceLock::new();
    let mut out = vec![Clause::new()];
    for word in regex(&WORDS, r"\w+(?:[.'/-]+\w+)*|[.!?;,()\n–—]+").find_iter(text) {
        let word = word.as_str();
        let word = word.strip_suffix("'s").unwrap_or(word);
        let ends = !word.starts_with(|c: char| c.is_alphanumeric() || c == '_')
            || matches!(word, "then" | "because" | "since" | "vì" | "vi" | "so")
            || (!joined && matches!(word, "and" | "và" | "va"));
        if ends {
            out.push(Clause::new());
        } else if let Some(clause) = out.last_mut() {
            clause.push(word.to_owned());
        }
    }
    out.retain(|c| !c.is_empty());
    out
}

/// The words of a name that can tell it from another.
pub(super) fn name_words(name: &str) -> Vec<String> {
    clauses(&name.nfc().collect::<String>().to_lowercase(), true)
        .into_iter()
        .flatten()
        .filter(|w| !has(ABOUT, w) && !has(THREAD, w))
        .collect()
}

/// How many words at its start ask for the removal: "can you please remove". 0: none do.
fn request_words(clause: &str) -> usize {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"^(?:(?:please|pls|just|now|ok|okay|yes|sure|hey|hi|also|go ahead|(?:can|could|will|would) you|i want you to|i would like you to|you can|you may|em|bạn|ban|hãy|cứ|(?:giúp|giup|nhờ|nho)(?: (?:anh|chị|em|mình|minh|tôi|toi))?|(?:anh|chị|mình|minh|tôi|toi) (?:muốn|muon)(?: em)?)\s+)*(?:get rid of|clean up|clear out|loại bỏ|xoá bỏ|xóa bỏ|remove|delete|clear|clean|drop|purge|discard|unwatch|xoá|xóa|xoa|gỡ|bỏ|bo|dọn|don)(?:\s|$)",
    )
    .find(clause)
    .map_or(0, |m| m.as_str().split_whitespace().count())
}

/// Which threads a message asks to stop watching.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request {
    /// The words of names it uses (of Monos and Dots, see [`name_words`]): only theirs are meant.
    pub named: Vec<String>,
    /// "The old Dot's threads", "thread của Dot cũ": only those of an earlier Dot are meant.
    pub earlier_dot: bool,
}

/// "Dot cũ", "the earlier Dot", also with a name: "Dot An cũ". In "the old threads of Dot" the
/// threads are old, not the Dot. `dots`: the words of the names of the Dots of now.
fn means_earlier_dot(words: &[String], dots: &[String]) -> bool {
    let dot = |w: &String| matches!(w.as_str(), "dot" | "dots");
    let name = |w: &String| dots.contains(w);
    let old = |w: &String| {
        matches!(
            w.as_str(),
            "old" | "older" | "earlier" | "previous" | "former" | "removed"
        )
    };
    words.iter().enumerate().any(|(at, word)| {
        if matches!(word.as_str(), "cũ" | "cu") {
            words[..at].last().is_some_and(|w| dot(w) || name(w))
        } else if old(word) {
            words.get(at + 1).is_some_and(|w| dot(w) || name(w))
        } else {
            false
        }
    })
}

/// The message asks to stop watching threads. `monos`, `dots`: the words of the names it may use.
pub(super) fn asks_to_unwatch(text: &str, monos: &[String], dots: &[String]) -> Option<Request> {
    let text = plain(text);
    if !plainly_asked(&text) {
        return None;
    }
    let all = clauses(&text, false);
    if all.iter().flatten().any(|w| has(SHUTS, w)) {
        return None;
    }
    let named = |w: &String| monos.contains(w) || dots.contains(w);
    let about = |w: &String| {
        has(ABOUT, w)
            || has(THREAD, w)
            || named(w)
            || w.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    let thread = |c: &[String]| c.iter().any(|w| has(THREAD, w));
    for clauses in [all, clauses(&text, true)] {
        let mut before: &[String] = &[];
        for clause in &clauses {
            let start = request_words(&clause.join(" "));
            let rest = &clause[start..];
            let meant: Option<Vec<&[String]>> = if start == 0 {
                // "Mấy thread cũ thì bỏ đi": the threads come first.
                (1..clause.len())
                    .find(|at| request_words(&clause[*at]) == 1)
                    .filter(|at| {
                        let (first, last) = (&clause[..*at], &clause[at + 1..]);
                        let first = match first.last().map(String::as_str) {
                            Some("thì" | "thi") => &first[..first.len() - 1],
                            // "The thread you removed".
                            Some("em" | "anh" | "chị") => return false,
                            _ => first,
                        };
                        thread(first)
                            && first.iter().all(about)
                            && last.iter().all(|w| has(THEM, w))
                    })
                    .map(|_| vec![clause.as_slice()])
            } else if thread(rest) {
                rest.iter().all(about).then(|| vec![rest])
            } else {
                let them = rest.iter().all(|w| has(THEM, w));
                let unwatch = clause[start - 1] == "unwatch" && !rest.is_empty();
                let spoken_of = thread(before)
                    && before
                        .iter()
                        .all(|w| about(w) || matches!(w.as_str(), "rồi" | "roi" | "here"));
                (them && (spoken_of || unwatch)).then(|| vec![rest, before])
            };
            if let Some(meant) = meant {
                return Some(Request {
                    earlier_dot: meant.iter().any(|words| means_earlier_dot(words, dots)),
                    named: meant
                        .into_iter()
                        .flatten()
                        .filter(|w| named(w))
                        .cloned()
                        .collect(),
                });
            }
            before = clause;
        }
    }
    None
}

/// The message is a yes to what the Mono asked, and nothing else: "yes, remove them".
pub(super) fn is_yes(text: &str) -> bool {
    if text.trim().chars().count() > SHORT_ANSWER || text.contains(['?', ':']) {
        return false;
    }
    let words: Vec<String> = clauses(&plain(text), false).into_iter().flatten().collect();
    let Some(first) = words.first() else {
        return false;
    };
    let agrees = has(AGREES, first);
    let removes = matches!(
        first.as_str(),
        "remove" | "delete" | "unwatch" | "xoá" | "xóa" | "xoa" | "gỡ"
    ) && words.len() > 1;
    let them = words.iter().any(|w| {
        matches!(
            w.as_str(),
            "them" | "all" | "these" | "those" | "hết" | "het"
        )
    });
    (agrees || removes)
        && words.iter().all(|w| {
            has(THEM, w) || has(AGREES, w) || has(AGREED, w) || (has(DROPS, w) && agrees && them)
        })
}
