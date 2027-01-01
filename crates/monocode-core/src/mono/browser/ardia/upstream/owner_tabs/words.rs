//! What the words of the user's message allow with tabs: a gate, not a reading of the request.
//!
//! A message opens it when it mentions tabs and closing, outside what it quotes, and does not
//! forbid it. What is meant exactly is the Mono's to read and to ask about; the code only makes
//! sure that a person asked. English and Vietnamese, with and without accents.
use regex::Regex;
use std::sync::OnceLock;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// What the user's last message allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in super::super) struct Ask {
    /// It asks about tabs or to close some: the tabs of every Mono may be listed.
    pub list: bool,
    /// It asks to close tabs.
    pub close: bool,
    /// It means the user's own tabs: they may be listed too.
    pub list_own: bool,
    /// It asks to close the user's own tabs.
    pub own: bool,
    /// "All tabs", nobody named: the user's own are not meant, but the Mono may ask about them.
    pub all: bool,
    /// What may name tabs to close, by site or title.
    pub named: Vec<Named>,
    /// Words of what must stay open.
    pub kept: Vec<String>,
    /// A yes to what the Mono asked about tabs.
    pub yes: bool,
    /// It was carried over by a "yes" already, which works once.
    pub carried: bool,
}

/// A name of tabs in the message: "youtube", "my account".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct Named {
    words: Vec<String>,
    /// It stands at "close" and not at "tab": only a site is meant ("close youtube").
    site_only: bool,
}

/// An answer to a question about the tabs is at most this long.
const SHORT_ANSWER: usize = 60;
/// A quoted name of a tab is at most this long; anything longer is somebody else's text.
const SHORT_QUOTE: usize = 40;
/// How many words after (or before) "tab" or "close" may name tabs.
const NAME_REACH: usize = 8;

/// Words that close tabs. In plain letters too, for Vietnamese typed without accents.
const CLOSE: &[&str] = &[
    "close", "closing", "shut", "kill", "dismiss", "clean", "clear", "tidy", "remove", "rid",
    "quit", "đóng", "dong", "tắt", "tat", "dọn", "don", "xoá", "xóa", "xoa", "dẹp", "dep",
];
/// Words that forbid the close that follows them in the same clause.
const NEVER: &[&str] = &[
    "cấm",
    "refrain",
    "nobody",
    "forbid",
    "forbidden",
    "not",
    "never",
    "without",
    "avoid",
    "cannot",
    "đừng",
    "chớ",
    "khỏi",
    "tránh",
    "khoan",
    "ngừng",
    "dừng",
];
/// These forbid only when the close word comes at once, or after [`SMALL`] words: alone they ask,
/// or are another word without its accents ("dùng").
const NEVER_NEAR: &[&str] = &[
    "hold", "wait", "cam", "không", "khong", "ko", "chưa", "chua", "dung", "before", "trước",
    "truoc", "stop", "instead", "rather", "thay", "no",
];
const SMALL: &[&str] = &[
    "cho",
    "ai",
    "bảo",
    "nói",
    "noi",
    "nhờ",
    "nho",
    "hề",
    "he",
    "người",
    "nguoi",
    "one",
    "should",
    "may",
    "must",
    "off",
    "on",
    "from",
    "me",
    "want",
    "ask",
    "asked",
    "told",
    "tell",
    "có",
    "co",
    "mà",
    "ma",
    "bao",
    "giờ",
    "gio",
    "được",
    "duoc",
    "nên",
    "nen",
    "phải",
    "phai",
    "cần",
    "can",
    "muốn",
    "muon",
    "vội",
    "voi",
    "tự",
    "tu",
    "ý",
    "y",
    "khi",
    "vì",
    "vi",
    "em",
    "bạn",
    "ban",
    "mono",
    "anh",
    "chị",
    "chi",
    "mình",
    "minh",
    "tôi",
    "toi",
    "of",
    "than",
    "you",
    "i",
    "we",
    "need",
    "to",
    "way",
    "circumstances",
];
/// Between "do not" and what it forbids: "do not, under any circumstances, close ...".
const FILLER: &[&str] = &[
    "under", "any", "ever", "please", "pls", "for", "reason", "case", "in", "repeat", "lặp", "lại",
    "matter", "what", "whatever", "happens", "then", "yet", "now", "at", "all", "dù", "du", "nhé",
    "nhe",
];
/// Words that leave alone what they are said of: "my tabs stay open", "tab của mình để nguyên".
const HOLD: &[&str] = &[
    "keep",
    "keeping",
    "leave",
    "leaving",
    "stay",
    "stays",
    "remain",
    "untouched",
    "alone",
    "myself",
    "giữ",
    "giu",
    "nguyên",
    "nguyen",
    "đụng",
    "chừa",
    "yên",
    "yen",
];
/// Not the name of a tab either, in the place of one. (They do count in what is left out.)
const COMMON: &[&str] = &[
    "own",
    "my",
    "new",
    "empty",
    "extra",
    "remaining",
    "rest",
    "some",
    "many",
    "few",
    "several",
    "still",
    "running",
    "slow",
    "duplicate",
    "background",
    "done",
    "job",
    "work",
    "here",
    "there",
    "thanks",
    "today",
    "yesterday",
    "again",
    "home",
    "bớt",
    "bot",
    "nhiều",
    "nhieu",
    "quá",
    "qua",
    "chậm",
    "cham",
    "hôm",
    "hom",
    "xong",
    "việc",
    "viec",
    "cảm",
    "cam",
    "ơn",
    "on",
    "giờ",
    "gio",
    "ngay",
    "lại",
    "lai",
    "using",
    "use",
    "need",
    "dùng",
    "dung",
    "cần",
    "can",
    "mệt",
    "met",
    "could",
    "can",
    "would",
];
/// Words that leave tabs out of the request, to the end of the sentence or the next request.
const EXCEPT: &[&str] = &[
    "except",
    "excluding",
    "besides",
    "apart",
    "aside",
    "keep",
    "leave",
    "trừ",
    "tru",
    "ngoài",
    "giữ",
    "giu",
    "chừa",
];
/// Words after which a new clause begins without a comma.
const TURN: &[&str] = &[
    "so", "then", "please", "nên", "thì", "thi", "rồi", "roi", "vậy", "but", "nhưng", "nhung",
    "chứ",
];
/// Words that are not the name of a tab and may stand between such names.
const PLAIN: &[&str] = &[
    "the",
    "a",
    "an",
    "all",
    "any",
    "every",
    "of",
    "on",
    "in",
    "at",
    "from",
    "for",
    "and",
    "or",
    "with",
    "me",
    "you",
    "please",
    "pls",
    "now",
    "my",
    "mine",
    "your",
    "yours",
    "our",
    "other",
    "others",
    "these",
    "those",
    "this",
    "that",
    "it",
    "them",
    "they",
    "which",
    "is",
    "are",
    "old",
    "open",
    "opened",
    "idle",
    "unused",
    "about",
    "named",
    "called",
    "site",
    "page",
    "pages",
    "web",
    "website",
    "browser",
    "ardia",
    "window",
    "tab",
    "tabs",
    "mono",
    "monos",
    "habit",
    "habits",
    "too",
    "also",
    "only",
    "just",
    "i",
    "we",
    "up",
    "down",
    "out",
    "off",
    "well",
    "as",
    "one",
    "ones",
    "two",
    "ve",
    "có",
    "co",
    "của",
    "cua",
    "ở",
    "o",
    "trang",
    "các",
    "cac",
    "những",
    "nhung",
    "mấy",
    "may",
    "cái",
    "cai",
    "này",
    "nay",
    "kia",
    "đó",
    "do",
    "khác",
    "khac",
    "cũ",
    "cu",
    "đang",
    "dang",
    "đã",
    "da",
    "vừa",
    "vua",
    "mới",
    "moi",
    "tự",
    "tu",
    "mở",
    "mo",
    "mình",
    "minh",
    "tôi",
    "toi",
    "tao",
    "tớ",
    "anh",
    "chị",
    "chi",
    "em",
    "bạn",
    "ban",
    "giúp",
    "giup",
    "hộ",
    "ho",
    "dùm",
    "dum",
    "cho",
    "nhé",
    "nhe",
    "nha",
    "ạ",
    "với",
    "voi",
    "đi",
    "di",
    "luôn",
    "luon",
    "hết",
    "het",
    "tất",
    "tat",
    "cả",
    "ca",
    "và",
    "va",
    "hoặc",
    "hoac",
    "là",
    "la",
    "tên",
    "ten",
    "thừa",
    "thua",
    "chỉ",
    "thôi",
    "thoi",
    "nữa",
    "nua",
    "hai",
    "ba",
    "không",
    "khong",
    "gì",
    "gi",
    "nào",
    "nao",
    "chúng",
    "chung",
    "nó",
    "no",
    "vội",
    "yet",
    "ever",
    "anything",
    "everything",
];
/// Words that end a list of names.
const STOP: &[&str] = &[
    "then", "so", "because", "if", "when", "while", "after", "before", "until", "to", "read",
    "check", "tell", "write", "send", "show", "list", "để", "de", "rồi", "roi", "vì", "vi", "nếu",
    "neu", "khi", "sau", "xong", "đọc", "doc", "xem", "kiểm", "kiem", "làm", "lam", "báo", "bao",
];

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

/// Without accents: "đóng" and "dong" are one word.
fn fold(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            c => c,
        })
        .collect::<String>()
        .to_lowercase()
}

/// The message without what it quotes: a diff comment carries a line of the code, and a pasted
/// block is not the user's request. A short quoted name stays ("close the tab \"Inbox\"").
fn own_words(text: &str) -> String {
    static CODE: OnceLock<Regex> = OnceLock::new();
    static QUOTE: OnceLock<Regex> = OnceLock::new();
    let mut fenced = false;
    let text = text
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            if line.starts_with("```") || line.starts_with("~~~") {
                fenced = !fenced;
                return false;
            }
            !fenced && !line.starts_with('>')
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = regex(&CODE, r"`[^`]*`?").replace_all(&text, " , ");
    // A quote that never ends takes the rest with it.
    let quote = regex(
        &QUOTE,
        r#""([^"]*)("|$)|“([^”]*)(”|$)|«([^»]*)(»|$)|(?:^|\s)'([^']*)'(?:[\s.,!?;]|$)|‘([^’]*)(’|$)"#,
    );
    let text = quote.replace_all(&text, |found: &regex::Captures| {
        let inner = [1, 3, 5, 7, 8]
            .iter()
            .find_map(|i| found.get(*i))
            .map_or("", |m| m.as_str());
        let words = words_of(&plain(inner));
        let request = words
            .iter()
            .any(|w| is_tab(w) || CLOSE.contains(&w.as_str()));
        if request || inner.chars().count() > SHORT_QUOTE || inner.contains('\n') {
            " , ".to_owned()
        } else {
            format!(" {inner} ")
        }
    });
    text.into_owned()
}

/// Lower case, one form for each accent, and "don't" as "do not".
fn plain(text: &str) -> String {
    static NOT: OnceLock<Regex> = OnceLock::new();
    // Words that hold a close word when typed without accents: "tat ca", "hoat dong", "đóng góp".
    static OTHER: OnceLock<Regex> = OnceLock::new();
    let text = text.nfc().collect::<String>().to_lowercase();
    let text = text.replace(['’', 'ʼ'], "'");
    let text = regex(&NOT, r"n't\b|\bdont\b").replace_all(&text, |m: &regex::Captures| {
        if &m[0] == "dont" {
            "do not"
        } else {
            " not"
        }
    });
    regex(
        &OTHER,
        r"\btat ca\b|\b(hoat|hanh|khoi|chu|lao|tu) dong\b|\bdong (bo|gop|goi)\b|\bđóng (góp|gói|dấu|vai|phí|tiền|hàng)\b",
    )
    .replace_all(&text, "all")
    .into_owned()
}

/// The words of one sentence; a comma, a bracket or a dash is a word of its own.
fn words_of(sentence: &str) -> Vec<String> {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"[\w]+(?:[.'/:-]+\w+)*|[,()–—]")
        .find_iter(sentence)
        .map(|m| m.as_str().to_owned())
        .collect()
}

/// A dot inside an address ends no sentence.
fn sentences(text: &str) -> Vec<&str> {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(&CELL, r"[.!?;]+(\s+|$)|\n").split(text).collect()
}

fn is_tab(word: &str) -> bool {
    matches!(word, "tab" | "tabs" | "thẻ")
}
fn is_break(word: &str) -> bool {
    matches!(word, "," | "(" | ")" | "–" | "—")
}
fn is_close(word: &str) -> bool {
    CLOSE.contains(&word)
}

/// The message in parts: what it asks for, and what it forbids or leaves out.
#[derive(Default)]
struct Parts {
    /// The words of each sentence; what is kept is cut out (a comma is left).
    asked: Vec<Vec<String>>,
    kept: Vec<Vec<String>>,
    about_tabs: bool,
    /// The last word on it is "do not close", of nothing in particular.
    forbidden: bool,
    /// The same for the user's own tabs.
    own_forbidden: bool,
}

/// Whether the clause from `at` forbids a close, for a word that alone does not. A "no" reaches the
/// whole clause ("không được phép đóng"), the others only what comes next.
fn near_close(words: &[String], at: usize) -> bool {
    let rest = &words[at + 1..];
    if matches!(
        words[at].as_str(),
        "không" | "khong" | "ko" | "chưa" | "chua" | "no"
    ) {
        for (n, word) in rest.iter().enumerate() {
            let word = word.as_str();
            let small = rest[..n].iter().all(|w| SMALL.contains(&w.as_str()));
            if is_break(word) || (TURN.contains(&word) && !small) {
                break;
            }
            if is_close(word) {
                return true;
            }
        }
    }
    rest.iter()
        .find(|w| !SMALL.contains(&w.as_str()))
        .is_some_and(|w| {
            is_close(w) || matches!(w.as_str(), "đụng" | "động" | "dung" | "touch" | "touching")
        })
}

/// Whether the words after `at` ask to close something.
fn close_follows(words: &[String], at: usize) -> bool {
    let rest = words[at + 1..].iter().take(3);
    rest.take_while(|w| !is_break(w)).any(|w| is_close(w))
}

const SOFT_TURN: &[&str] = &["please", "then", "thì", "thi"];

/// Nothing said yet of what is forbidden.
fn only_filler(words: &[String]) -> bool {
    words.iter().all(|w| {
        let word = w.as_str();
        is_break(word) || SMALL.contains(&word) || FILLER.contains(&word)
    })
}

/// What is kept begins at this word: `true` after a "do not", `false` after an "except".
fn starts_kept(words: &[String], at: usize) -> Option<bool> {
    let word = words[at].as_str();
    let besides = word == "ngoài" && words.get(at + 1).is_some_and(|w| w == "ra");
    // "All but the GitHub one"; "…, but close the others".
    let but = matches!(word, "but" | "nhưng" | "nhung" | "chứ") && !close_follows(words, at);
    // "All tabs other than mine", "theirs instead of mine", "thay vì tab của mình".
    let next = words.get(at + 1).map(String::as_str).unwrap_or_default();
    let than = matches!(
        (word, next),
        ("other" | "rather", "than") | ("instead", "of") | ("thay", "vì" | "vi")
    ) && !close_follows(words, at);
    if (EXCEPT.contains(&word) && !besides) || but || than {
        return Some(false);
    }
    // "khong dung nua": "dùng".
    let used = word == "dung"
        && at > 0
        && matches!(words[at - 1].as_str(), "khong" | "ko" | "dang" | "can");
    let forbids = NEVER.contains(&word)
        || (NEVER_NEAR.contains(&word) && !used && near_close(words, at))
        // "không phải tab của mình"
        || (matches!(word, "không" | "khong" | "ko")
            && words.get(at + 1).is_some_and(|w| matches!(w.as_str(), "phải" | "phai")));
    forbids.then_some(true)
}

fn parts_of(text: &str) -> Parts {
    let mut parts = Parts::default();
    for sentence in sentences(text) {
        let words = words_of(sentence);
        parts.about_tabs |= words.iter().any(|w| is_tab(w));
        let mut asked: Vec<String> = Vec::new();
        // What is being kept, and whether a "do not" started it.
        let mut kept: Option<(bool, Vec<String>)> = None;
        for (at, word) in words.iter().enumerate() {
            let next_closes = close_follows(&words, at);
            let joins = matches!(word.as_str(), "and" | "và" | "va");
            let turns = TURN.contains(&word.as_str());
            let ends = match &kept {
                // "Do not, under any circumstances, close": nothing is forbidden yet.
                Some((true, list))
                    if (is_break(word) || SOFT_TURN.contains(&word.as_str()))
                        && only_filler(list) =>
                {
                    false
                }
                // "Không nên đóng": still on its way to the close word.
                Some((true, list)) if turns && SMALL.contains(&word.as_str()) => {
                    !list.iter().all(|w| SMALL.contains(&w.as_str()))
                }
                // "Do not worry, …"; but "do not close A, B" goes on.
                Some((true, list)) => {
                    let names = list.iter().any(|w| is_close(w));
                    turns || (is_break(word) && (next_closes || !names))
                }
                // A list of exceptions has commas.
                Some((false, _)) => turns || ((is_break(word) || joins) && next_closes),
                None => false,
            };
            if ends {
                parts.end_kept(kept.take(), &mut asked);
            }
            if let Some((_, list)) = &mut kept {
                list.push(word.clone());
                continue;
            }
            if let Some(forbids) = starts_kept(&words, at) {
                kept = Some((forbids, Vec::new()));
                continue;
            }
            if is_close(word) {
                parts.forbidden = false;
                parts.own_forbidden = false;
            }
            asked.push(word.clone());
        }
        parts.end_kept(kept, &mut asked);
        parts.asked.push(asked);
    }
    parts
}

impl Parts {
    fn end_kept(&mut self, kept: Option<(bool, Vec<String>)>, asked: &mut Vec<String>) {
        let Some((forbids, words)) = kept else {
            return;
        };
        asked.push(",".into());
        let closes = words.iter().any(|w| is_close(w));
        // "Do not close anything", and nothing that says which.
        let all = words
            .iter()
            .all(|w| is_close(w) || is_break(w) || (PLAIN.contains(&w.as_str()) && !says_which(w)));
        if forbids && closes && all {
            let own = means_own(&words.join(" "));
            self.own_forbidden |= own;
            self.forbidden |= !own;
        }
        self.kept.push(words);
    }
}

/// What the message says of the user's own tabs, clause by clause.
#[derive(Default)]
struct Owned {
    /// A clause asks to close them.
    asked: bool,
    /// A clause leaves them alone, and nothing says which.
    held: bool,
}

/// The clauses of a sentence: "close theirs | my tabs stay open". A reason or an aim is one of its
/// own: "close theirs | because my tabs are slow".
fn clauses(words: &[String]) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    for (at, word) in words.iter().enumerate() {
        let w = word.as_str();
        let next = words.get(at + 1).map(String::as_str).unwrap_or_default();
        let joins = matches!(w, "and" | "và" | "va");
        let splits = match w {
            "but" | "nhưng" | "nhung" | "chứ" | "còn" | "then" | "rồi" | "roi" | "so" | "nên"
            | "without" | "while" | "because" | "since" | "when" | "before" | "after" | "if"
            | "to" | "for" | "vì" | "vi" | "khi" | "nếu" | "neu" | "trước" | "sau" => true,
            "để" | "de" => !LEFT_AS_IS.contains(&next),
            "cho" => is_tab(next),
            _ if joins => words[at + 1..].iter().take(2).any(|w| {
                let w = w.as_str();
                is_close(w) || HOLD.contains(&w) || NEVER.contains(&w)
            }),
            w => is_break(w),
        };
        if splits {
            out.push(Vec::new());
        }
        if !is_break(w) {
            out.last_mut().expect("there is one").push(word.clone());
        }
    }
    out.retain(|c| !c.is_empty());
    out
}

/// After "để": "để nguyên", "để lại".
const LEFT_AS_IS: &[&str] = &[
    "lại", "lai", "đó", "do", "đấy", "im", "mở", "mo", "nguyên", "nguyen", "yên", "yen",
];

/// The clause leaves alone what it is about.
fn holds(words: &[String]) -> bool {
    words.iter().enumerate().any(|(at, word)| {
        let next = words.get(at + 1).map(String::as_str).unwrap_or_default();
        match word.as_str() {
            "để" | "de" => LEFT_AS_IS.contains(&next),
            "thì" | "thi" => matches!(next, "thôi" | "thoi" | "không" | "khong" | "ko"),
            "tự" | "i'll" | "i" if is_close(next) => true,
            w => HOLD.contains(&w) || starts_kept(words, at) == Some(true),
        }
    })
}

/// "Close them", "đóng hết đi": it closes what the clause before was about, and says nothing of
/// which ("close the others", "close only yours").
fn closes_that(words: &[String]) -> bool {
    words.iter().any(|w| is_close(w))
        && !holds(words)
        && words.iter().all(|w| {
            let w = w.as_str();
            !is_tab(w)
                && !says_which(w)
                && !matches!(
                    w,
                    "your"
                        | "yours"
                        | "only"
                        | "just"
                        | "chỉ"
                        | "chi"
                        | "cái"
                        | "cai"
                        | "cũ"
                        | "cu"
                        | "one"
                        | "ones"
                        | "two"
                        | "hai"
                        | "ba"
                        | "kia"
                        | "those"
                        | "these"
                )
                && (is_close(w) || PLAIN.contains(&w) || SMALL.contains(&w) || TURN.contains(&w))
        })
}

/// "Keep it": it leaves alone what the clause before was about.
fn holds_that(words: &[String]) -> bool {
    holds(words) && !words.iter().any(|w| is_tab(w)) && left_names(words).is_empty()
}

/// What a clause that leaves something alone names.
fn left_names(words: &[String]) -> Vec<String> {
    kept_names(words)
        .into_iter()
        .filter(|w| {
            let w = w.as_str();
            !HOLD.contains(&w) && !SMALL.contains(&w) && !TURN.contains(&w) && !NEVER.contains(&w)
        })
        .collect()
}

/// The words of the clauses that ask to close something, and the names in those that leave it.
/// A clause that does neither names nothing: the Mono asks.
fn named_where(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut asked, mut left) = (Vec::new(), Vec::new());
    let all: Vec<(bool, Vec<String>)> = sentences(text)
        .into_iter()
        .flat_map(|s| {
            let list = clauses(&words_of(s)).into_iter().enumerate();
            list.map(|(n, c)| (n > 0, c)).collect::<Vec<_>>()
        })
        .collect();
    let mut before = false;
    for (n, (goes_on, clause)) in all.iter().enumerate() {
        let next = all
            .get(n + 1)
            .map(|(_, c)| c.as_slice())
            .unwrap_or_default();
        let closes = clause.iter().any(|w| is_close(w));
        if holds(clause) || (!closes && holds_that(next)) {
            left.extend(left_names(clause));
            before = false;
            continue;
        }
        // "Close the Jira, Linear and YouTube tabs": the list goes on, and says nothing else.
        let lists = *goes_on
            && before
            && clause.iter().filter(|w| is_name(w)).count() <= 2
            && !clause.iter().any(|w| states(w));
        before = closes || lists || closes_that(next);
        if before {
            asked.extend(clause.iter().cloned());
        }
    }
    (asked, left)
}

/// It says something of the tabs: "the YouTube tab is playing".
fn states(word: &str) -> bool {
    matches!(
        word,
        "is" | "are"
            | "has"
            | "have"
            | "đang"
            | "dang"
            | "thì"
            | "thi"
            | "là"
            | "la"
            | "chạy"
            | "cần"
            | "need"
            | "needs"
            | "because"
            | "since"
            | "when"
            | "before"
            | "after"
            | "if"
            | "to"
            | "for"
            | "while"
            | "vì"
            | "vi"
            | "để"
            | "de"
            | "khi"
            | "nếu"
            | "neu"
    )
}

fn owned(text: &str) -> Owned {
    let mut out = Owned::default();
    let sentences: Vec<Vec<Vec<String>>> = sentences(text)
        .into_iter()
        .map(|s| clauses(&words_of(s)))
        .collect();
    for (n, sentence) in sentences.iter().enumerate() {
        let mine = |from: usize, to: usize| {
            let joined: Vec<String> = sentence[from..=to].iter().map(|c| c.join(" ")).collect();
            means_own(&joined.join(" , "))
        };
        for from in 0..sentence.len() {
            // "My GitHub, Jira and YouTube tabs" goes over commas.
            let Some(to) = (from..sentence.len().min(from + 4)).find(|to| mine(from, *to)) else {
                continue;
            };
            if from < to && mine(from + 1, to) {
                continue;
            }
            let span: Vec<String> = sentence[from..=to].concat();
            if holds(&span) {
                out.held |= !span.iter().any(|w| says_which(w))
                    && kept_names(&span).iter().all(|w| {
                        let w = w.as_str();
                        HOLD.contains(&w) || SMALL.contains(&w) || TURN.contains(&w) || w == "còn"
                    });
                continue;
            }
            let next = sentence
                .get(to + 1)
                .or_else(|| sentences.get(n + 1).and_then(|s| s.first()));
            let also = span.len() <= 4
                && span.iter().any(|w| {
                    matches!(
                        w.as_str(),
                        "too" | "also" | "nữa" | "nua" | "luôn" | "luon" | "cũng" | "cung"
                    )
                });
            // "Close the Monos' tabs, my tabs are slow" without its comma.
            let aside = means_monos(&span.join(" ")) && span.iter().any(|w| states(w));
            if aside {
                continue;
            }
            out.asked |=
                span.iter().any(|w| is_close(w)) || also || next.is_some_and(|c| closes_that(c));
        }
    }
    out
}

/// "Do not close the other tabs" leaves some to close.
fn says_which(word: &str) -> bool {
    matches!(
        word,
        "other"
            | "others"
            | "khác"
            | "khac"
            | "mono"
            | "monos"
            | "old"
            | "this"
            | "that"
            | "này"
            | "nay"
    )
}

/// The words mean the user's own tabs: "my tabs", "the tabs I opened", "tab của mình", "tab mình
/// mở". "My Monos' tabs" are the Monos'.
fn means_own(text: &str) -> bool {
    static MINE: OnceLock<Regex> = OnceLock::new();
    static OPENED: OnceLock<Regex> = OnceLock::new();
    static VI: OnceLock<Regex> = OnceLock::new();
    static VI_OPENED: OnceLock<Regex> = OnceLock::new();
    const ME: &str = "mình|minh|tôi|toi|tao|tớ|tui|anh|chị|chi|em";
    let no_mono = |found: &str| {
        !found.contains("mono")
            && !found.contains("habit")
            && !found.split([' ', ',']).any(is_close)
    };
    let any = |cell: &'static OnceLock<Regex>, pattern: &str| {
        regex(cell, pattern)
            .find_iter(text)
            .any(|m| no_mono(m.as_str()))
    };
    any(&MINE, r"\bmy\s+(?:[^\s,]+[\s,]+){0,5}?tabs?\b|\bmine\b")
        || any(
            &OPENED,
            r"\btabs?\s+(?:(?:that|which)\s+)?i(?:'ve|\s+have|\s+had)?\s+(?:just\s+|already\s+)?(?:open|opened|made|left)\b",
        )
        || any(
            &VI,
            &format!(r"(?:\bmonos?\s+|\bhabits?\s+)?\b(?:của|cua)\s+(?:chính\s+|riêng\s+|rieng\s+)?(?:{ME})\b|\btabs?\s+(?:mình|minh|tôi|toi|tao|tớ|tui)\b"),
        )
        || regex(
            &VI_OPENED,
            &format!(r"\b(?:tabs?|thẻ)\s+((?:[^\s,]+\s+){{0,3}}?)(?:{ME})\s+(?:(?:tự|tu|đã|da|đang|dang|vừa|vua|mới|moi)\s+)*(?:mở|mo|xem)\b"),
        )
        .captures_iter(text)
        // "Đóng tab giúp mình, mở trang khác".
        .any(|m| {
            no_mono(&m[1]) && !["giúp", "giup", "cho", "hộ", "dùm"].iter().any(|w| m[1].contains(w))
        })
}

fn is_name(word: &str) -> bool {
    !is_close(word) && !PLAIN.contains(&word) && !COMMON.contains(&word)
}

/// The names that begin right at a "tab". One further on, after a comma or an "and", is a name
/// only when it is one word: "jira, linear and youtube tabs", but not "close the tabs and read
/// the GitHub issue".
fn names_from<'a>(words: impl Iterator<Item = &'a String>, back: bool) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut name: Vec<String> = Vec::new();
    for word in words.take(NAME_REACH) {
        let w = word.as_str();
        if STOP.contains(&w) || matches!(w, "(" | ")") || is_tab(w) || (back && is_close(w)) {
            break;
        }
        if is_break(w)
            || matches!(
                w,
                "and" | "or" | "và" | "va" | "với" | "voi" | "hoặc" | "hoac"
            )
        {
            if name.is_empty() || (!out.is_empty() && name.len() > 1) {
                return out;
            }
            out.push(std::mem::take(&mut name));
        } else if is_name(w) {
            name.push(word.clone());
        }
    }
    if !name.is_empty() && (out.is_empty() || name.len() == 1) {
        out.push(name);
    }
    out
}

/// What next to "tab" and "close" may name tabs.
fn names_in(words: &[String]) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let (found, site_only) = if is_tab(word) {
            let mut found = names_from(words[at + 1..].iter(), false);
            found.extend(names_from(words[..at].iter().rev(), true));
            (found, false)
        } else if matches!(
            word.as_str(),
            "close" | "closing" | "shut" | "đóng" | "dong" | "tắt" | "tat"
        ) {
            // "Close youtube", and not "close the GitHub issue".
            let mut found = names_from(words[at + 1..].iter(), false);
            found.truncate(1);
            found.retain(|name| name.len() == 1);
            (found, true)
        } else {
            continue;
        };
        out.extend(found.into_iter().map(|words| Named { words, site_only }));
    }
    out
}

/// The names of a site: its host, "youtube", "docs" of docs.google.com.
fn site_names(url: &str) -> Vec<String> {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(fold))
        .unwrap_or_default();
    let site = super::site_of(url);
    let own = site.split('.').next().unwrap_or_default().to_owned();
    let mut sites: Vec<String> = vec![host.clone(), site.clone(), own];
    if let Some(before) = host.strip_suffix(&site) {
        let labels = before
            .split('.')
            .filter(|l| !matches!(*l, "" | "www" | "app"));
        sites.extend(labels.map(str::to_owned));
    }
    sites
}
fn is_site(word: &str, sites: &[String]) -> bool {
    let word = fold(word);
    let word = word.trim_start_matches("www.");
    !word.is_empty() && sites.iter().any(|s| s == word)
}

/// Whether the user named this tab to close it: by its site, or by words that are all in its
/// title. Words typed with accents need the same accents.
pub(in super::super) fn names_tab(names: &[Named], url: &str, title: &str) -> bool {
    if names.is_empty() {
        return false;
    }
    let sites = site_names(url);
    let title = title.nfc().collect::<String>().to_lowercase();
    let (exact, folded) = (words_of(&title), words_of(&fold(&title)));
    names.iter().any(|name| {
        name.words.iter().any(|w| is_site(w, &sites))
            || (!name.site_only
                && name.words.iter().any(|w| w.chars().count() >= 3)
                && name.words.iter().all(|w| {
                    let list = if w.is_ascii() { &folded } else { &exact };
                    list.contains(w)
                }))
    })
}

/// Whether one of `words` is about a tab that is to stay: its site, or any word of its title or of
/// `label`. Looser than [`names_tab`]: a tab too many is kept.
pub(in super::super) fn keeps_tab(words: &[String], url: &str, title: &str, label: &str) -> bool {
    if words.is_empty() {
        return false;
    }
    let sites = site_names(url);
    let titled: Vec<String> = words_of(&fold(&format!("{title} {label}")));
    words.iter().any(|word| {
        is_site(word, &sites) || (word.chars().count() >= 3 && titled.contains(&fold(word)))
    })
}

fn asks_to_list(text: &str, loosely: bool) -> bool {
    static CELL: OnceLock<Regex> = OnceLock::new();
    static LOOSE: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"\b(list|show|which|what|how many|see|check|liệt kê|liet ke|xem|kiểm tra|kiem tra|bao nhiêu|bao nhieu)\b",
    )
    .is_match(text)
        || (loosely && regex(&LOOSE, r"\b(nào|nao|mấy)\b").is_match(text))
}

fn is_yes(text: &str) -> bool {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"^\W*(yes|yep|yeah|yup|ok|okay|oke|sure|do it|go ahead|go on|please do|close (it|them|all|those)|all of them|vâng|vang|dạ|ừ|ừm|uh|uhm|um|u|ờ|đúng|dung roi|được|duoc|đồng ý|dong y|(đóng|dong) (đi|di|hết|het|luôn|luon|cả|ca|nó|no|chúng|chung)|có|co)\b",
    )
    .is_match(text)
}
/// Nothing but a yes: "yes, close them", and not "ok, now write the report", "ok thanks" or "ok,
/// only yours".
fn only_yes(text: &str) -> bool {
    words_of(text).iter().all(|w| {
        is_break(w)
            || is_close(w)
            || is_tab(w)
            || matches!(
                w.as_str(),
                "yes"
                    | "yep"
                    | "yeah"
                    | "yup"
                    | "ok"
                    | "okay"
                    | "oke"
                    | "sure"
                    | "do"
                    | "go"
                    | "ahead"
                    | "please"
                    | "pls"
                    | "right"
                    | "now"
                    | "just"
                    | "them"
                    | "it"
                    | "all"
                    | "those"
                    | "these"
                    | "the"
                    | "of"
                    | "mine"
                    | "too"
                    | "vâng"
                    | "vang"
                    | "dạ"
                    | "da"
                    | "ừ"
                    | "ừm"
                    | "uh"
                    | "uhm"
                    | "um"
                    | "u"
                    | "ờ"
                    | "đúng"
                    | "dung"
                    | "rồi"
                    | "roi"
                    | "được"
                    | "duoc"
                    | "đồng"
                    | "dong"
                    | "ý"
                    | "y"
                    | "có"
                    | "co"
                    | "đi"
                    | "di"
                    | "hết"
                    | "het"
                    | "luôn"
                    | "luon"
                    | "cả"
                    | "ca"
                    | "nó"
                    | "chúng"
                    | "chung"
                    | "nhé"
                    | "nhe"
                    | "nha"
                    | "ạ"
                    | "em"
                    | "anh"
                    | "chị"
                    | "giúp"
                    | "giup"
                    | "mình"
                    | "minh"
                    | "với"
                    | "voi"
                    | "mấy"
                    | "may"
                    | "các"
                    | "cac"
                    | "đó"
                    | "này"
                    | "nay"
                    | "hãy"
            )
    })
}
/// The Monos' tabs are meant: "the Monos' tabs", "tab của các mono".
fn means_monos(text: &str) -> bool {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"\bmonos?'?s?\s+tabs?\b|\btabs?\s+(?:of|của|cua|from)\s+(?:(?:the|other|all|my|các|cac|những|nhung|mấy|may)\s+)*mono",
    )
    .is_match(text)
}
/// "Close them": an answer that names closing itself.
fn says_close(text: &str) -> bool {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"\bclose (it|them|all|those)\b|\b(đóng|dong) (đi|di|hết|het|luôn|luon|cả|ca|nó|chúng)\b",
    )
    .is_match(text)
}
/// "But not now": nothing for this turn.
fn puts_off(text: &str) -> bool {
    static CELL: OnceLock<Regex> = OnceLock::new();
    regex(
        &CELL,
        r"\bnot (now|yet)\b|\b(để|de) sau\b|\bkhoan (đã|hãy)\b",
    )
    .is_match(text)
}

/// What a message a person typed allows. `before`: what the message before it allowed, when the
/// Mono then had something about the tabs to ask.
pub(in super::super) fn ask_of(text: &str, before: Ask) -> Ask {
    let text = plain(&own_words(text));
    let text = text.trim();
    let asks_back = ["không", "khong"]
        .iter()
        .any(|w| text.trim_end_matches(['?', '.', ' ']).ends_with(w));
    let agrees = is_yes(text) && only_yes(text) && !asks_back;
    let parts = parts_of(text);
    let answers = agrees
        && text.chars().count() <= SHORT_ANSWER
        && parts.kept.is_empty()
        && !before.carried
        && before != Ask::default();
    let asked = parts.asked.iter().flatten();
    let joined = |list: &[Vec<String>]| {
        let lines: Vec<String> = list.iter().map(|words| words.join(" ")).collect();
        lines.join(" . ")
    };
    let meant = means_own(&joined(&parts.asked));
    // "Close my tabs. No, do not close my tabs."
    let taken_back = meant && parts.own_forbidden && !text.contains("mono");
    let close = parts.about_tabs
        && asked.clone().any(|w| is_close(w))
        && !parts.forbidden
        && !taken_back
        && !puts_off(text);
    if close {
        let said = owned(text);
        let own = meant && said.asked && !said.held && !parts.own_forbidden;
        let (asked_of, left) = named_where(text);
        let mut kept: Vec<String> = parts.kept.iter().flat_map(|w| kept_names(w)).collect();
        kept.extend(left.iter().cloned());
        // "… but not mine": nothing of theirs, whatever site was named.
        let hands_off = said.held
            || (!own
                && parts.kept.iter().any(|words| {
                    means_own(&words.join(" ")) && !words.iter().any(|w| says_which(w))
                }));
        let named: Vec<Named> = if hands_off {
            Vec::new()
        } else {
            parts
                .asked
                .iter()
                .flat_map(|w| names_in(w))
                .filter(|name| {
                    name.words
                        .iter()
                        .all(|w| asked_of.contains(w) && !left.contains(w))
                })
                .collect()
        };
        let whose = own || text.contains("mono") || !named.is_empty();
        return Ask {
            list: true,
            close: true,
            list_own: own,
            own,
            all: !own && !hands_off && named.is_empty() && !means_monos(text),
            named,
            kept,
            // "Yes, close those tabs": those the Mono named, unless it says whose.
            yes: answers && !whose,
            carried: false,
        };
    }
    if answers {
        let now = before.list && says_close(text);
        return Ask {
            yes: true,
            carried: true,
            close: before.close || now,
            own: before.own || (now && before.list_own && !before.close),
            ..before
        };
    }
    if parts.about_tabs && asks_to_list(text, parts.kept.is_empty()) {
        return Ask {
            list: true,
            list_own: means_own(text),
            ..Ask::default()
        };
    }
    Ask::default()
}

/// The words of what must stay: every one that is not a common word.
fn kept_names(words: &[String]) -> Vec<String> {
    words
        .iter()
        .filter(|w| {
            let word = w.as_str();
            !is_break(word) && !is_close(word) && !PLAIN.contains(&word) && !STOP.contains(&word)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
