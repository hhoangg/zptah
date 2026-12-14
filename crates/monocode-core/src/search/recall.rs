//! `recall.search`: a Mono searches its own past transcripts through the transcript search
//! cache (`search::index`, an FTS5 trigram index rebuilt from `sessions.blocks_json` by
//! fingerprint). This module holds the parts that need no database: the query, the FTS5
//! expressions, snippets and the suggestions returned when nothing matched.
//!
//! The index is trigram-based, so every term is a substring match: a term matches the start,
//! middle or end of a word, which is prefix matching and more (`deploy` finds `deployment`, a
//! trailing `*` is accepted and ignored). Terms shorter than three characters cannot use it.
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// The most hits one call returns, and the default.
pub const MAX_LIMIT: usize = 20;
pub const DEFAULT_LIMIT: usize = 8;
/// Below this many AND hits, ranked OR hits are added.
pub const SPARSE: usize = 3;
/// The most hits one session contributes, so one long chat does not fill the answer.
pub const PER_SESSION: usize = 3;
/// Characters of context on each side of the match in a snippet.
pub const SNIPPET_SIDE: usize = 110;
/// The most terms one query uses.
pub const MAX_TERMS: usize = 8;
/// The most characters of a query.
pub const MAX_QUERY: usize = 500;

/// Words too common to suggest as tags.
const STOPWORDS: &[&str] = &[
    "about", "after", "again", "also", "and", "from", "have", "into", "just", "like", "make",
    "more", "please", "some", "that", "than", "the", "their", "them", "then", "there", "these",
    "this", "what", "when", "which", "with", "would", "your", "session", "chat", "mono", "new",
    "untitled",
];

/// A parsed query: folded (lowercased) terms of at least three characters, quoted phrases kept
/// whole, and the short words that were left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub terms: Vec<String>,
    pub dropped: Vec<String>,
}

/// Splits a query into terms. `"exact phrase"` stays one term; other words are split on
/// whitespace and trimmed of punctuation around them (inner `.`, `_`, `-`, `/`, `#`, `:` stay, so
/// identifiers and paths keep their shape). Duplicates are removed.
pub fn parse(query: &str) -> Query {
    let mut out = Query::default();
    let mut seen = HashSet::new();
    let mut push = |raw: &str, out: &mut Query| {
        let word = raw
            .trim_matches(|c: char| !(c.is_alphanumeric() || "_./#:-@$".contains(c)))
            .trim_end_matches('*')
            .to_lowercase();
        if word.is_empty() || !seen.insert(word.clone()) {
            return;
        }
        if word.chars().count() < 3 {
            out.dropped.push(word);
        } else if out.terms.len() < MAX_TERMS {
            out.terms.push(word);
        }
    };
    for (index, part) in query.split('"').enumerate() {
        if index % 2 == 1 {
            // A quoted phrase: one term, inner spaces kept.
            let phrase = part.split_whitespace().collect::<Vec<_>>().join(" ");
            push(&phrase, &mut out);
        } else {
            for word in part.split_whitespace() {
                push(word, &mut out);
            }
        }
    }
    out
}

fn quoted(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

/// The FTS5 expression that needs every term.
pub fn and_expression(terms: &[String]) -> String {
    terms
        .iter()
        .map(|t| quoted(t))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// The FTS5 expression that needs any term; bm25 ranks rows with more of them first.
pub fn or_expression(terms: &[String]) -> String {
    terms
        .iter()
        .map(|t| quoted(t))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// A window of `text` around the first term found in it, on one line, with `…` where it was
/// cut. Matching is case-insensitive; the snippet keeps the original case.
pub fn snippet(text: &str, terms: &[String]) -> String {
    // Mask the whole message before cutting a window, so a window edge cannot split a secret
    // (`DB_PASSWORD=` cut to `WORD=`, a private key without its BEGIN line, a token without its
    // `ghp_` prefix) and leave the rest of it showing.
    let masked = crate::mono::memory::redact_output(text);
    let chars: Vec<char> = masked.chars().collect();
    // The folded text, and for each of its bytes the original character it came from.
    let mut folded = String::new();
    let mut origin = Vec::new();
    for (index, c) in chars.iter().enumerate() {
        for lower in c.to_lowercase() {
            let before = folded.len();
            folded.push(lower);
            origin.extend(std::iter::repeat_n(index, folded.len() - before));
        }
    }
    let at = terms
        .iter()
        .filter_map(|t| folded.find(t.as_str()))
        .min()
        .map(|byte| origin[byte])
        .unwrap_or(0);
    let from = at.saturating_sub(SNIPPET_SIDE);
    let to = (at + SNIPPET_SIDE * 2).min(chars.len());
    let body: String = chars[from..to].iter().collect();
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "{}{body}{}",
        if from > 0 { "…" } else { "" },
        if to < chars.len() { "…" } else { "" }
    )
}

/// One hit as `recall.search` returns it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// The app's session id, for `sessions.read`.
    pub session_id: i64,
    pub title: String,
    /// The session's last activity, local `YYYY-MM-DD`.
    pub date: String,
    pub project: String,
    pub role: String,
    /// The row the message starts at in the transcript.
    pub anchor: usize,
    pub snippet: String,
    /// `and` when the row has every term, `or` when it came from the fallback.
    #[serde(rename = "match")]
    pub matched: &'static str,
}

/// What a search with no hit suggests trying next.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestions {
    /// The query's own terms that match something alone, with their counts.
    pub terms: Vec<(String, usize)>,
    /// Frequent words in the titles of searchable sessions, with their counts.
    pub tags: Vec<(String, usize)>,
    /// Projects with searchable sessions, with their counts.
    pub projects: Vec<(String, usize)>,
}

/// Frequent words of session titles, most common first: tags to retry with.
pub fn title_tags<'a>(
    titles: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for title in titles {
        let mut seen = HashSet::new();
        for word in title.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')) {
            let word = word.trim_matches('-').to_lowercase();
            if word.chars().count() < 4
                || word.chars().all(|c| c.is_ascii_digit())
                || STOPWORDS.contains(&word.as_str())
                || !seen.insert(word.clone())
            {
                continue;
            }
            *counts.entry(word).or_default() += 1;
        }
    }
    let mut tags: Vec<_> = counts.into_iter().filter(|(_, n)| *n > 1).collect();
    tags.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    tags.truncate(limit);
    tags
}

/// Whether `cwd` is one of `projects` or inside one.
pub fn in_projects(cwd: &str, projects: &[String]) -> bool {
    let cwd = crate::files::path_key(cwd);
    projects.iter().any(|p| {
        let p = crate::files::path_key(p);
        cwd == p || cwd.starts_with(&format!("{}/", p.trim_end_matches('/')))
    })
}

/// One `recall.search` call, already validated (see [`request`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub query: String,
    /// Local `YYYY-MM-DD`: only sessions active since that day.
    pub since: Option<String>,
    /// One of the Mono's projects: only its sessions.
    pub project: Option<String>,
    pub limit: usize,
}

/// The fields of `recall.search`, for `mono::api::validate`.
pub const FIELDS: &str = "query since project limit";

/// Reads `recall.search`'s input. `project` must be one of `projects`.
pub fn request(input: &serde_json::Value, projects: &[String]) -> Result<Request, String> {
    let map = input.as_object().ok_or("Input must be an object")?;
    if let Some(key) = map
        .keys()
        .find(|k| !FIELDS.split_whitespace().any(|f| f == k.as_str()))
    {
        return Err(format!("recall.search does not take {key}"));
    }
    let text = |key: &str| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Ok(Some(s.trim().to_owned())),
            Some(_) => Err(format!("{key} must be text")),
        }
    };
    let query = text("query")?
        .filter(|q| !q.is_empty())
        .ok_or("Provide query")?;
    if query.chars().count() > MAX_QUERY {
        return Err(format!("query must be at most {MAX_QUERY} characters"));
    }
    let since = text("since")?.filter(|s| !s.is_empty());
    if let Some(day) = &since {
        if chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_err() {
            return Err("since must be a date like 2026-10-31".into());
        }
    }
    let project = text("project")?.filter(|p| !p.is_empty());
    if let Some(project) = &project {
        let key = crate::files::path_key(project);
        if !projects.iter().any(|p| crate::files::path_key(p) == key) {
            return Err("project must be one of your projects".into());
        }
    }
    let limit = match map.get("limit") {
        None | Some(serde_json::Value::Null) => DEFAULT_LIMIT,
        Some(value) => value
            .as_u64()
            .filter(|n| (1..=MAX_LIMIT as u64).contains(n))
            .ok_or_else(|| format!("limit must be 1 to {MAX_LIMIT}"))?
            as usize,
    };
    Ok(Request {
        query,
        since,
        project,
        limit,
    })
}

/// Which sessions a Mono may search: its own chat and habit runs, the sessions it started, and
/// the sessions of its projects that are not hidden (another Mono's chat or habit run is).
#[derive(Clone, Debug, Default)]
pub struct Scope {
    pub projects: Vec<String>,
    /// Its own chat, habit runs and launched sessions.
    pub own: HashSet<i64>,
    /// Hidden sessions (every Mono's chat and habit runs), left out unless `own`.
    pub hidden: HashSet<i64>,
}

impl Scope {
    pub fn allows(&self, id: i64, cwd: &str) -> bool {
        self.own.contains(&id) || (!self.hidden.contains(&id) && in_projects(cwd, &self.projects))
    }
}

#[cfg(test)]
mod tests;
