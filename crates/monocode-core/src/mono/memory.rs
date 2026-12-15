//! Dated memory edits, secret redaction and budgeted prompt context.
use super::files;
use chrono::{Local, NaiveDate};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::{path::Path, sync::LazyLock};

pub mod facts;
use facts::Confidence;
pub const MAX_LINES: usize = 200;
pub const MAX_BYTES: usize = 24 * 1024;
fn compile(patterns: &[&str]) -> Vec<Regex> {
    patterns.iter().map(|p| Regex::new(p).unwrap()).collect()
}
const PRIVATE_KEYS: [&str; 2] = [
    r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
    // A key whose end was cut off (a scrollback window, a capped read) is a secret to the
    // end of the text: its body is the part that matters.
    r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*",
];
const VENDOR_TOKENS: [&str; 6] = [
    r"\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}",
    r"\bgh[pousr]_[A-Za-z0-9]{20,}",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"\bAKIA[0-9A-Z]{16}\b",
    r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
];
/// A secret word on its own, then its value: all a memory fact is checked for by name.
const PLAIN_NAMED: &str = r"(?i)\b(?:password|passwd|secret|token|api[_-]?key)\s*[:=]\s*\S+";
/// What a memory fact is masked with. Narrow on purpose: a fact is prose
/// (`max_tokens: 8192`, `Design tokens:`) and must stay readable.
static SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let patterns: Vec<&str> = PRIVATE_KEYS
        .into_iter()
        .chain(VENDOR_TOKENS)
        .chain([PLAIN_NAMED])
        .collect();
    compile(&patterns)
});
/// What a terminal's output is masked with, in this order: private keys first (a named value
/// must not eat the header of a key), then a name that ENDS in a secret word with its value
/// (`DB_PASSWORD=...`, `NPM_TOKEN: ...`, not `max_tokens:` or `passwords:`), then vendor
/// tokens, then the password of an address. The named pattern runs before the vendor ones so
/// a value is masked once, whole.
static OUTPUT_SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    compile(&[
        PRIVATE_KEYS[0],
        PRIVATE_KEYS[1],
        r#"(?i)\b[A-Za-z0-9_]*(?:password|passwd|token|secret|api[_-]?key|private_key|access_key)["']?\s*[:=]\s*\S+"#,
        VENDOR_TOKENS[0],
        VENDOR_TOKENS[1],
        VENDOR_TOKENS[2],
        VENDOR_TOKENS[3],
        VENDOR_TOKENS[4],
        VENDOR_TOKENS[5],
        r"\bsk_(?:live|test)_[A-Za-z0-9]+",
        r"\bAIza[0-9A-Za-z_-]{35}",
        r"\bnpm_[A-Za-z0-9]{36}",
        // The password of `scheme://user:password@host`; the rest of the address stays.
        r"://[^/\s:@]+:(?P<v>[^@\s]+)@",
    ])
});
fn mask_all(patterns: &[Regex], text: &str) -> String {
    patterns.iter().fold(text.into(), |s, re| {
        re.replace_all(&s, |c: &regex::Captures<'_>| {
            // A pattern with a `v` group masks only that part of the match.
            let (whole, value) = (c.get(0).unwrap(), c.name("v").unwrap_or(c.get(0).unwrap()));
            let mask = format!("«redacted {} chars»", value.as_str().chars().count());
            let text = whole.as_str();
            let (from, to) = (value.start() - whole.start(), value.end() - whole.start());
            format!("{}{mask}{}", &text[..from], &text[to..])
        })
        .into_owned()
    })
}
/// Masks secrets in a memory fact.
pub fn redact(text: &str) -> String {
    mask_all(&SECRETS, text)
}
/// Masks secrets in a terminal's output: `redact`'s and more (named secrets, more vendor
/// tokens, URL passwords). Output is not prose, so it can afford to be stricter.
pub fn redact_output(text: &str) -> String {
    mask_all(&OUTPUT_SECRETS, text)
}
pub fn date() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}
pub fn entry(fact: &str, day: &str, until: Option<&str>) -> Result<String, String> {
    let fact = redact(fact)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if fact.is_empty() || fact.chars().count() > 1000 {
        return Err("A memory fact must contain 1–1000 characters".into());
    }
    if until.is_some_and(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()) {
        return Err("until must be a date like 2026-10-31".into());
    }
    Ok(format!(
        "- {day} · {fact}{}",
        until.map(|d| format!(" · until {d}")).unwrap_or_default()
    ))
}
pub fn topic(value: &str) -> Result<String, String> {
    let name = value.trim().trim_end_matches(".md");
    if name.is_empty()
        || name.len() > 80
        || name.starts_with('.')
        || name.eq_ignore_ascii_case("archive")
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c))
    {
        return Err("Use a topic name containing letters, numbers, spaces, dots or dashes".into());
    }
    Ok(name.into())
}
pub fn within_budget(text: &str) -> String {
    let mut bytes = 0;
    text.lines()
        .take(MAX_LINES)
        .take_while(|line| {
            bytes += line.len() + 1;
            bytes <= MAX_BYTES
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn dated(line: &str) -> bool {
    let line = line
        .strip_prefix("- ")
        .unwrap_or(line)
        .trim_start_matches("~~");
    line.get(..10)
        .is_some_and(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
        && line.get(10..).is_some_and(|s| s.starts_with(" · "))
}
/// The fact text of a line, without its date, mark, fields or strike.
pub fn fact(line: &str) -> String {
    facts::parse(line).text
}
pub fn edit_line(text: &str, original: &str, replacement: Option<&str>) -> Result<String, String> {
    let mut rows = lines(text);
    let found = rows
        .iter()
        .enumerate()
        .filter(|(_, l)| l.as_str() == original)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let [index] = found.as_slice() else {
        return Err("Memory changed; reload before editing this fact".into());
    };
    if let Some(replacement) = replacement {
        rows[*index] = facts::user_edit(original, replacement, &date())?;
    } else {
        rows.remove(*index);
    }
    Ok(join(&rows))
}
fn lines(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        Vec::new()
    } else {
        text.trim_end().lines().map(str::to_string).collect()
    }
}
fn join(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        lines.join("\n") + "\n"
    }
}
pub fn add(text: &str, entry: &str) -> String {
    let mut rows = lines(text);
    if !is_duplicate(text, entry) {
        rows.push(entry.into());
    }
    join(&rows)
}
/// `true` when `text` already holds this fact, ignoring case, spacing, its mark and its fields.
pub fn is_duplicate(text: &str, entry: &str) -> bool {
    let wanted = facts::key(entry);
    lines(text)
        .iter()
        .any(|line| !line.contains("~~") && facts::key(line) == wanted)
}
pub fn replace(text: &str, find: &str, entry: Option<&str>, day: &str) -> Result<String, String> {
    if find.trim().is_empty() {
        return Err("find must not be empty".into());
    }
    let mut rows = lines(text);
    let index = &live_index(&rows, find)?;
    if let Some(entry) = entry {
        let old = rows[*index].trim_start_matches("- ");
        rows.splice(
            *index..=*index,
            [format!("- ~~{old}~~ · superseded {day}"), entry.into()],
        );
    } else {
        rows.remove(*index);
    }
    Ok(join(&rows))
}
fn live_index(rows: &[String], find: &str) -> Result<usize, String> {
    let found: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(find.trim()) && !line.contains("~~"))
        .map(|(i, _)| i)
        .collect();
    match found.as_slice() {
        [index] => Ok(*index),
        _ => Err("Read memory and quote text matching exactly one live entry".into()),
    }
}
pub fn fit(text: &str, keep: Option<&str>, day: &str) -> (String, Vec<String>) {
    let mut rows = lines(text);
    let mut moved = Vec::new();
    for pass in 0..3 {
        loop {
            if rows.len() <= MAX_LINES && join(&rows).len() <= MAX_BYTES {
                break;
            }
            let pick = rows.iter().position(|line| {
                dated(line)
                    && Some(line.as_str()) != keep
                    && match pass {
                        0 => line.contains("~~"),
                        1 => line
                            .split(" · until ")
                            .nth(1)
                            .and_then(|s| s.get(..10))
                            .is_some_and(|d| d < day),
                        _ => true,
                    }
            });
            let Some(index) = pick else {
                break;
            };
            moved.push(rows.remove(index));
        }
    }
    (join(&rows), moved)
}
pub fn read(root: &Path, id: &str, topic_name: Option<&str>) -> Result<files::AgentFile, String> {
    if topic_name == Some("archive") {
        return files::read(root, id, None, "memory/archive.md");
    }
    let path = topic_name
        .map(|t| topic(t).map(|t| format!("memory/{t}.md")))
        .transpose()?
        .unwrap_or_else(|| "MEMORY.md".into());
    files::read(root, id, None, &path)
}
/// Read-modify-write of one memory file, run as one job in the Mono's update queue.
pub fn edit(
    root: &Path,
    id: &str,
    topic_name: Option<&str>,
    change: impl Fn(&str) -> Result<String, String> + Sync,
) -> Result<String, String> {
    super::update_queue::run(id, || edit_now(root, id, topic_name, &change))?
}
fn edit_now(
    root: &Path,
    id: &str,
    topic_name: Option<&str>,
    change: &impl Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    let path = topic_name
        .map(|t| topic(t).map(|t| format!("memory/{t}.md")))
        .transpose()?
        .unwrap_or_else(|| "MEMORY.md".into());
    for _ in 0..5 {
        let file = files::read(root, id, None, &path)?;
        let changed = change(file.text.as_deref().unwrap_or_default())?;
        let (text, moved) = if topic_name.is_none() {
            fit(&changed, changed.lines().last(), &date())
        } else {
            (changed, Vec::new())
        };
        if !moved.is_empty() {
            let archive = files::read(root, id, None, "memory/archive.md")?;
            let mut rows = lines(archive.text.as_deref().unwrap_or("# Archive\n"));
            for line in moved {
                let line = format!("{line} · moved {}", date());
                if !rows.contains(&line) {
                    rows.push(line);
                }
            }
            files::save(
                root,
                id,
                None,
                "memory/archive.md",
                &join(&rows),
                Some(&archive.hash),
            )?;
        }
        match files::save(root, id, None, &path, &text, Some(&file.hash)) {
            Ok(hash) => return Ok(hash),
            Err(e) if e == files::CONFLICT => continue,
            Err(e) => return Err(e),
        }
    }
    Err("Memory kept changing; try again".into())
}
#[derive(Serialize)]
pub struct Hit {
    pub file: String,
    pub line: String,
    pub date: Option<String>,
    pub confidence: Option<Confidence>,
    /// Recalls of this fact, this one included.
    pub uses: u32,
}
pub fn search(root: &Path, id: &str, query: &str, since: Option<&str>) -> Result<Vec<Hit>, String> {
    let words:Vec<_>=query.to_lowercase().split(|c:char|!c.is_alphanumeric()&&!"_.-".contains(c)).filter(|w|w.len()>=3&&!"the and for are was were with that this what when where which who how why did does have has had you your our not but can will from into about there their them then than just any all its".split_whitespace().any(|stop|stop==*w)).map(str::to_owned).collect();
    if words.is_empty() {
        return Err("Use a few specific words to search memory".into());
    }
    let since = since
        .map(|value| {
            if NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok() {
                Ok(value.to_string())
            } else {
                let (digits, unit) = value.split_at(
                    value
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(0),
                );
                let count = digits
                    .parse::<i64>()
                    .map_err(|_| "since must be YYYY-MM-DD, 7d, 24h or 2w")?;
                if !(0..=876_000).contains(&count) {
                    return Err("since must be a recent positive duration");
                }
                let hours = match unit {
                    "h" => count,
                    "d" => count * 24,
                    "w" => count * 168,
                    _ => return Err("since must be YYYY-MM-DD, 7d, 24h or 2w"),
                };
                Ok((Local::now() - chrono::Duration::hours(hours))
                    .format("%Y-%m-%d")
                    .to_string())
            }
        })
        .transpose()?;
    let loaded = files::load(root, id, None)?;
    let mut paths = vec!["MEMORY.md".into(), "memory/archive.md".into()];
    paths.extend(loaded.topics.iter().map(|t| format!("memory/{t}.md")));
    let mut hits = Vec::new();
    for file in paths {
        let text = files::read(root, id, None, &file)?.text.unwrap_or_default();
        for line in text.lines() {
            let lower = line.to_lowercase();
            if line.contains("~~") || !words.iter().all(|w| lower.contains(w)) {
                continue;
            }
            let at = dated(line).then(|| line.trim_start_matches("- ")[..10].to_string());
            if since
                .as_ref()
                .is_some_and(|since| at.as_ref().is_none_or(|at| at < since))
            {
                continue;
            }
            hits.push(Hit {
                file: file.clone(),
                line: line.into(),
                date: at,
                confidence: facts::parse(line).confidence,
                uses: 0,
            });
        }
    }
    // Confirmed facts first, disputed last, the newest first within each.
    hits.sort_by(|a, b| {
        Confidence::rank(a.confidence)
            .cmp(&Confidence::rank(b.confidence))
            .then(b.date.cmp(&a.date))
    });
    hits.truncate(50);
    if !hits.is_empty() {
        let lines: Vec<&str> = hits.iter().map(|hit| hit.line.as_str()).collect();
        // A failed count must not fail the search.
        let uses = facts::count_uses(root, id, &lines, &date())
            .unwrap_or_else(|_| facts::load_uses(root, id));
        for hit in &mut hits {
            hit.uses = facts::uses_of(&uses, &hit.line);
        }
    }
    Ok(hits)
}
fn memory_path(topic_name: Option<&str>) -> Result<String, String> {
    Ok(topic_name
        .map(|t| topic(t).map(|t| format!("memory/{t}.md")))
        .transpose()?
        .unwrap_or_else(|| "MEMORY.md".into()))
}
/// Moves one line to `memory/archive.md`, stamped with why and when. The archive keeps
/// it: nothing a Mono or a cleanup does deletes a fact.
pub fn archive(
    root: &Path,
    id: &str,
    topic_name: Option<&str>,
    line: &str,
    stamp: &str,
) -> Result<String, String> {
    let current = files::read(root, id, None, &memory_path(topic_name)?)?;
    if !current
        .text
        .as_deref()
        .unwrap_or_default()
        .lines()
        .any(|row| row == line)
    {
        return Err("Memory changed; reload before editing this fact".into());
    }
    let day = date();
    let mut saved = false;
    for _ in 0..5 {
        let file = files::read(root, id, None, "memory/archive.md")?;
        let mut rows = lines(file.text.as_deref().unwrap_or("# Archive\n"));
        // A topic note's line says which note it came from; MEMORY.md lines need no mark.
        match topic_name {
            Some(topic) => rows.push(format!("{line} · {stamp} {day} · from topic {topic}")),
            None => rows.push(format!("{line} · {stamp} {day}")),
        }
        match files::save(
            root,
            id,
            None,
            "memory/archive.md",
            &join(&rows),
            Some(&file.hash),
        ) {
            Ok(_) => {
                saved = true;
                break;
            }
            Err(e) if e == files::CONFLICT => continue,
            Err(e) => return Err(e),
        }
    }
    if !saved {
        return Err("Memory kept changing; try again".into());
    }
    edit(root, id, topic_name, |text| {
        let mut rows = lines(text);
        if let Some(index) = rows.iter().position(|row| row == line) {
            rows.remove(index);
        }
        Ok(join(&rows))
    })
}
/// Lines of MEMORY.md and the topic notes to propose for cleanup, oldest reasons first.
pub fn review(root: &Path, id: &str) -> Result<Vec<facts::Candidate>, String> {
    let loaded = files::load(root, id, None)?;
    let today = date();
    let uses = facts::track(root, id, &today);
    let mut paths = vec!["MEMORY.md".to_string()];
    paths.extend(loaded.topics.iter().map(|t| format!("memory/{t}.md")));
    let mut found = Vec::new();
    for file in paths {
        let text = files::read(root, id, None, &file)?.text.unwrap_or_default();
        found.extend(facts::candidates(&file, &text, &uses, &today));
    }
    found.sort_by_key(|c| c.reason as u8);
    found.truncate(50);
    Ok(found)
}
fn required(input: &Value, key: &str, max: usize) -> Result<String, String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.chars().count() <= max)
        .map(str::to_owned)
        .ok_or_else(|| format!("Provide {key} (at most {max} characters)"))
}
/// The memory.* app actions of a Mono or the Chief, on the agent folder `id`.
pub fn call(root: &Path, id: &str, action: &str, input: &Value) -> Result<Value, String> {
    let topic_name = input.get("topic").and_then(Value::as_str);
    let day = date();
    Ok(match action {
        "memory.read" => json!(read(root, id, topic_name)?),
        "memory.search" => json!(search(
            root,
            id,
            &required(input, "query", 4000)?,
            input.get("since").and_then(Value::as_str)
        )?),
        "memory.add" => {
            let entry = facts::from_input(input, &day)?;
            // `edit` runs the change on the update queue, which needs it to be `Sync`.
            let duplicate = std::sync::atomic::AtomicBool::new(false);
            let hash = edit(root, id, topic_name, |old| {
                duplicate.store(
                    is_duplicate(old, &entry),
                    std::sync::atomic::Ordering::Relaxed,
                );
                Ok(add(old, &entry))
            })?;
            if duplicate.load(std::sync::atomic::Ordering::Relaxed) {
                json!({
                    "hash": hash,
                    "entry": entry,
                    "duplicate": true,
                    "note": "The memory already holds this fact, so nothing was written and its why and source are unchanged. Use memory.replace to change them.",
                })
            } else {
                json!({"hash": hash, "entry": entry})
            }
        }
        "memory.replace" => {
            let entry = facts::from_input(input, &day)?;
            let find = required(input, "find", 4000)?;
            let hash = edit(root, id, topic_name, |old| {
                replace(old, &find, Some(&entry), &day)
            })?;
            json!({"hash": hash, "entry": entry})
        }
        "memory.remove" => {
            let find = required(input, "find", 4000)?;
            let file = read(root, id, topic_name)?;
            let rows = lines(file.text.as_deref().unwrap_or_default());
            let line = rows[live_index(&rows, &find)?].clone();
            let hash = archive(root, id, topic_name, &line, "removed")?;
            json!({"hash": hash, "archived": line})
        }
        "memory.review" => json!({
            "candidates": review(root, id)?,
            "note": "Propose these to the user with your reason; they archive what they agree with in the Memory page. Never remove a fact only because it is old or unused.",
        }),
        _ => return Err(format!("{action} is not a memory action")),
    })
}
#[cfg(test)]
mod tests;
