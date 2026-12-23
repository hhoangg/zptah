//! Turning a raw reply into items: a small JSON path, an Atom and a WebVTT reader, the browser
//! adapters' regex, and the typing of every field by `[fields]`.
use super::{
    Adapter, BodyFormat, ErrorCode, FieldType, Raw, SiteError, MAX_STRING, MAX_TEXT_FIELD,
};
use crate::mono::browser::defense;
use serde_json::{Map, Value};

/// The most items one reply is read into, before the call's limit.
const MAX_ROWS: usize = 500;

// ---- JSON path ----

#[derive(Clone, Debug, PartialEq, Eq)]
enum Seg {
    Key(String),
    Index(usize),
    All,
    /// `..key`: the key at any depth.
    Deep(String),
}

/// A JSON path of the forms `$`, `$.a.b`, `$['a']`, `$[0]`, `$[*]`, `$..a` (and the same without
/// the leading `$`, relative to an item).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonPath(Vec<Seg>);

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

impl JsonPath {
    pub fn parse(path: &str) -> Result<Self, String> {
        let path = path.trim();
        let mut rest = path.strip_prefix('$').unwrap_or(path);
        let mut segs = Vec::new();
        // A relative path starts with a key: `author.name`.
        if !rest.is_empty() && !rest.starts_with(['.', '[']) {
            let key: String = rest.chars().take_while(|c| key_char(*c)).collect();
            if key.is_empty() {
                return Err(format!("bad path `{path}`"));
            }
            rest = &rest[key.len()..];
            segs.push(Seg::Key(key));
        }
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix("..") {
                let key: String = r.chars().take_while(|c| key_char(*c)).collect();
                if key.is_empty() {
                    return Err(format!("bad path `{path}`: `..` needs a key"));
                }
                rest = &r[key.len()..];
                segs.push(Seg::Deep(key));
            } else if let Some(r) = rest.strip_prefix('.') {
                let key: String = r.chars().take_while(|c| key_char(*c)).collect();
                if key.is_empty() {
                    return Err(format!("bad path `{path}`"));
                }
                rest = &r[key.len()..];
                segs.push(Seg::Key(key));
            } else if let Some(r) = rest.strip_prefix('[') {
                let end = r.find(']').ok_or(format!("bad path `{path}`: no `]`"))?;
                let inner = r[..end].trim();
                rest = &r[end + 1..];
                if inner == "*" {
                    segs.push(Seg::All);
                } else if let Ok(n) = inner.parse::<usize>() {
                    segs.push(Seg::Index(n));
                } else if let Some(key) = inner
                    .strip_prefix('\'')
                    .and_then(|k| k.strip_suffix('\''))
                    .or_else(|| inner.strip_prefix('"').and_then(|k| k.strip_suffix('"')))
                {
                    segs.push(Seg::Key(key.to_owned()));
                } else {
                    return Err(format!("bad path `{path}`: `[{inner}]`"));
                }
            } else {
                return Err(format!("bad path `{path}`"));
            }
        }
        if segs.len() > 16 {
            return Err(format!("path `{path}` is too deep"));
        }
        Ok(Self(segs))
    }

    /// Every value the path selects, in document order.
    pub fn select<'a>(&self, root: &'a Value) -> Vec<&'a Value> {
        let mut current = vec![root];
        for seg in &self.0 {
            let mut next = Vec::new();
            for v in current {
                match seg {
                    Seg::Key(k) => next.extend(v.get(k)),
                    Seg::Index(i) => next.extend(v.get(*i)),
                    Seg::All => match v {
                        Value::Array(items) => next.extend(items.iter()),
                        Value::Object(map) => next.extend(map.values()),
                        _ => {}
                    },
                    Seg::Deep(k) => deep(v, k, &mut next, 0),
                }
                if next.len() > MAX_ROWS * 4 {
                    break;
                }
            }
            current = next;
        }
        current
    }
}

fn deep<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>, depth: usize) {
    if depth > 32 || out.len() > MAX_ROWS * 4 {
        return;
    }
    match v {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                out.push(found);
            }
            for child in map.values() {
                deep(child, key, out, depth + 1);
            }
        }
        Value::Array(items) => {
            for child in items {
                deep(child, key, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// The values `path` selects in `root` (`Err` for a path that does not parse).
pub fn select_json<'a>(root: &'a Value, path: &str) -> Result<Vec<&'a Value>, String> {
    Ok(JsonPath::parse(path)?.select(root))
}

// ---- public replies ----

/// One item before typing: field name to the value found.
pub type Row = Map<String, Value>;

pub(super) fn public_rows(adapter: &Adapter, raw: &Raw) -> Result<Vec<Row>, SiteError> {
    let public = adapter
        .public
        .as_ref()
        .ok_or_else(|| SiteError::new(ErrorCode::Refused, "the adapter has no public channel"))?;
    let changed = |why: &str| {
        SiteError::new(
            ErrorCode::Changed,
            format!("The site's reply no longer has the expected shape ({why})."),
        )
    };
    let root: Value = match public.format {
        BodyFormat::Json => serde_json::from_str(&raw.body).map_err(|_| changed("not JSON"))?,
        BodyFormat::Atom => Value::Array(atom_entries(&raw.body)),
        BodyFormat::Vtt => Value::Array(vtt_cues(&raw.body)),
    };
    let items: Vec<&Value> = match &public.select {
        Some(path) => {
            let path = JsonPath::parse(path).map_err(|e| changed(&e))?;
            // A path that finds nothing at all where the reply has data: the shape changed. An
            // empty list (no results) is fine.
            let found = path.select(&root);
            if found.is_empty() && !is_empty_listing(&root) {
                return Err(changed("the items are not where the adapter looks"));
            }
            found
        }
        None => vec![&root],
    };
    let mut rows = Vec::new();
    for item in items.into_iter().take(MAX_ROWS) {
        let mut row = Row::new();
        for field in adapter.fields.keys() {
            let path = public
                .map
                .get(field)
                .cloned()
                .unwrap_or_else(|| format!("$.{field}"));
            let Ok(path) = JsonPath::parse(&path) else {
                continue;
            };
            let found = path.select(item);
            let value = match found.as_slice() {
                [] => continue,
                [one] => (*one).clone(),
                many => Value::Array(many.iter().map(|v| (*v).clone()).collect()),
            };
            row.insert(field.clone(), value);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// A reply that has no items to find: an empty list, or an object whose lists are all empty.
fn is_empty_listing(root: &Value) -> bool {
    match root {
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => {
            let lists: Vec<&Value> = map.values().filter(|v| v.is_array()).collect();
            !lists.is_empty()
                && lists
                    .iter()
                    .all(|v| v.as_array().is_some_and(Vec::is_empty))
        }
        _ => false,
    }
}

/// Decodes the five XML entities and numeric references.
fn xml_text(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
        .unwrap_or(s);
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let name = &tail[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text of every `<tag ...>text</tag>` directly in `xml` (not nested tags of the same name).
fn tag_texts(xml: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut rest = xml;
    while let Some(at) = rest.find(&open) {
        let after = &rest[at + open.len()..];
        // `<titlex>` is another tag.
        if !after.starts_with(['>', ' ', '\n', '\t', '/']) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        if after[..gt].ends_with('/') {
            rest = &after[gt + 1..];
            continue;
        }
        let body = &after[gt + 1..];
        let Some(end) = body.find(&close) else { break };
        out.push(body[..end].to_owned());
        rest = &body[end + close.len()..];
        if out.len() >= MAX_ROWS {
            break;
        }
    }
    out
}

/// The `href` of `<link ... rel="alternate" ...>` (or the first link).
fn atom_link(entry: &str) -> Option<String> {
    let mut first = None;
    let mut rest = entry;
    while let Some(at) = rest.find("<link") {
        let after = &rest[at + 5..];
        let end = after.find('>')?;
        let attrs = &after[..end];
        let href = attr(attrs, "href");
        if first.is_none() {
            first = href.clone();
        }
        if attr(attrs, "rel").as_deref() == Some("alternate") {
            return href;
        }
        rest = &after[end..];
    }
    first
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let key = format!("{name}={quote}");
        if let Some(at) = attrs.find(&key) {
            let v = &attrs[at + key.len()..];
            return v.find(quote).map(|e| xml_text(&v[..e]));
        }
    }
    None
}

/// The entries of an Atom feed as objects: id, title, summary, published, updated, link,
/// authors (names), categories (terms).
pub(super) fn atom_entries(xml: &str) -> Vec<Value> {
    tag_texts(xml, "entry")
        .into_iter()
        .map(|entry| {
            let one = |tag: &str| {
                tag_texts(&entry, tag)
                    .first()
                    .map(|t| Value::String(squash(&xml_text(t))))
            };
            let mut obj = Map::new();
            for tag in ["id", "title", "summary", "published", "updated"] {
                if let Some(v) = one(tag) {
                    obj.insert(tag.to_owned(), v);
                }
            }
            if let Some(link) = atom_link(&entry) {
                obj.insert("link".into(), Value::String(link));
            }
            let authors: Vec<Value> = tag_texts(&entry, "author")
                .iter()
                .filter_map(|a| tag_texts(a, "name").first().map(|n| xml_text(n)))
                .map(Value::String)
                .collect();
            obj.insert("authors".into(), Value::Array(authors));
            let mut categories = Vec::new();
            let mut rest = entry.as_str();
            while let Some(at) = rest.find("<category") {
                let after = &rest[at + 9..];
                let Some(end) = after.find('>') else { break };
                if let Some(term) = attr(&after[..end], "term") {
                    categories.push(Value::String(term));
                }
                rest = &after[end..];
            }
            obj.insert("categories".into(), Value::Array(categories));
            Value::Object(obj)
        })
        .collect()
}

/// The subtitles of WebVTT as passages of about [`PASSAGE`] characters: `{start, end, text}`.
/// Tags (`<c>`, inline timestamps) are removed, and the words rolling auto captions repeat from
/// the previous cue are dropped.
pub(super) fn vtt_cues(vtt: &str) -> Vec<Value> {
    let mut passages = Vec::new();
    let mut last_text = String::new();
    let (mut start, mut end, mut text) = (String::new(), String::new(), String::new());
    let normalized = vtt.replace("\r\n", "\n");
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let mut times = lines[at].split("-->");
        let cue_start = times.next().unwrap_or("").trim().to_owned();
        let cue_end = times
            .next()
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned();
        let cue: String = lines[at + 1..]
            .iter()
            .map(|l| strip_tags(l))
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let cue = squash(&xml_text(&cue));
        if cue.is_empty() || cue == last_text {
            continue;
        }
        let new_words = match cue.strip_prefix(&last_text) {
            Some(rest) if !last_text.is_empty() => rest.trim().to_owned(),
            _ => cue.clone(),
        };
        last_text = cue;
        if new_words.is_empty() {
            continue;
        }
        if text.is_empty() {
            start = cue_start;
        } else {
            text.push(' ');
        }
        text.push_str(&new_words);
        end = cue_end;
        if text.len() >= PASSAGE {
            passages.push(
                serde_json::json!({"start": start, "end": end, "text": std::mem::take(&mut text)}),
            );
            if passages.len() >= MAX_ROWS {
                return passages;
            }
        }
    }
    if !text.is_empty() {
        passages.push(serde_json::json!({"start": start, "end": end, "text": text}));
    }
    passages
}

/// The length a transcript passage is cut at, in bytes.
const PASSAGE: usize = 400;

fn strip_tags(line: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in line.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- browser replies ----

pub(super) fn browser_rows(adapter: &Adapter, raw: &Raw) -> Result<Vec<Row>, SiteError> {
    let re = adapter
        .pattern()
        .ok_or_else(|| SiteError::new(ErrorCode::Refused, "the adapter has no browser channel"))?;
    let mut rows = Vec::new();
    for caps in re.captures_iter(&raw.body).take(MAX_ROWS) {
        let mut row = Row::new();
        for name in re.capture_names().flatten() {
            if let Some(m) = caps.name(name) {
                row.insert(name.to_owned(), Value::String(m.as_str().to_owned()));
            }
        }
        rows.push(row);
    }
    if rows.is_empty() && !raw.body.trim().is_empty() {
        return Err(SiteError::new(
            ErrorCode::Changed,
            "Nothing on the page matched this adapter (the page changed, or there are no results). Fall back to browser_snapshot.",
        ));
    }
    Ok(rows)
}

// ---- typing ----

/// Cleans page text: invisible characters removed, secrets masked, at most `max` characters.
fn clean_text(s: &str, max: usize) -> String {
    let cleaned = defense::redact_page_text(s.trim());
    if cleaned.chars().count() <= max {
        return cleaned;
    }
    let mut out: String = cleaned.chars().take(max).collect();
    out.push('…');
    out
}

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(as_text).collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        _ => None,
    }
}

/// `1,234`, `1.2k`, `3M` and plain integers.
fn parse_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => {
            let s = s.trim().replace([',', '_', ' '], "").to_lowercase();
            let (num, mult) = match s.chars().last()? {
                'k' => (&s[..s.len() - 1], 1_000.0),
                'm' => (&s[..s.len() - 1], 1_000_000.0),
                'b' => (&s[..s.len() - 1], 1_000_000_000.0),
                _ => (s.as_str(), 1.0),
            };
            if mult == 1.0 {
                num.parse().ok()
            } else {
                num.parse::<f64>().ok().map(|f| (f * mult) as i64)
            }
        }
        _ => None,
    }
}

fn parse_float(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', "").parse().ok(),
        _ => None,
    }
    .filter(|f: &f64| f.is_finite())
}

/// An http(s) address, a relative one resolved against `base`.
fn parse_url(v: &Value, base: &str) -> Option<String> {
    let s = as_text(v)?;
    let s = s.trim();
    let parsed = url::Url::parse(s)
        .or_else(|_| url::Url::parse(base).and_then(|b| b.join(s)))
        .ok()?;
    matches!(parsed.scheme(), "http" | "https")
        .then(|| defense::redact_url_secrets(&clean_text(parsed.as_str(), 2_000)))
}

/// One item typed by the adapter's `[fields]`: a value that does not parse as its type is
/// dropped (null), so a number or a flag never carries free text.
pub(super) fn typed(adapter: &Adapter, row: &Row, base: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for (name, kind) in &adapter.fields {
        let Some(v) = row.get(name).filter(|v| !v.is_null()) else {
            continue;
        };
        let typed = match kind {
            FieldType::String => as_text(v).map(|s| Value::String(clean_text(&s, MAX_STRING))),
            FieldType::Text => as_text(v).map(|s| Value::String(clean_text(&s, MAX_TEXT_FIELD))),
            FieldType::Datetime => as_text(v).map(|s| Value::String(clean_text(&s, 64))),
            FieldType::Int => parse_int(v).map(Value::from),
            FieldType::Float => parse_float(v).map(Value::from),
            FieldType::Bool => match v {
                Value::Bool(b) => Some(Value::Bool(*b)),
                Value::String(s) if s == "true" || s == "false" => Some(Value::Bool(s == "true")),
                _ => None,
            },
            FieldType::Url => parse_url(v, base).map(Value::String),
            FieldType::List => {
                let items: Vec<Value> = match v {
                    Value::Array(items) => items
                        .iter()
                        .filter_map(|i| match i {
                            Value::Object(o) => {
                                o.get("name").or_else(|| o.get("login")).and_then(as_text)
                            }
                            other => as_text(other),
                        })
                        .take(20)
                        .map(|s| Value::String(clean_text(&s, 100)))
                        .collect(),
                    other => as_text(other)
                        .map(|s| vec![Value::String(clean_text(&s, 100))])
                        .unwrap_or_default(),
                };
                Some(Value::Array(items))
            }
        };
        if let Some(t) = typed {
            out.insert(name.clone(), t);
        }
    }
    out
}
