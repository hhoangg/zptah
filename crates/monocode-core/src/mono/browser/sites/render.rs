//! How `data` is rendered inside the envelope: JSON (the items themselves), a Markdown table, or
//! CSV. The envelope is always JSON, and the gate fences all of it.
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Markdown,
    Csv,
}

impl Format {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "json" => Some(Self::Json),
            "markdown" | "md" => Some(Self::Markdown),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }
}

/// `items` in `format`, with `fields` as the columns of a table.
pub fn render(format: Format, fields: &[String], items: &[Map<String, Value>]) -> Value {
    match format {
        Format::Json => Value::Array(items.iter().cloned().map(Value::Object).collect()),
        Format::Markdown => Value::String(markdown(fields, items)),
        Format::Csv => Value::String(csv(fields, items)),
    }
}

fn cell_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|i| cell_text(Some(i)))
            .collect::<Vec<_>>()
            .join("; "),
        Some(other) => other.to_string(),
    }
}

fn markdown(fields: &[String], items: &[Map<String, Value>]) -> String {
    let mut out = String::new();
    out.push_str(&format!("| {} |\n", fields.join(" | ")));
    out.push_str(&format!(
        "|{}\n",
        fields.iter().map(|_| " --- |").collect::<String>()
    ));
    for item in items {
        let cells: Vec<String> = fields
            .iter()
            .map(|f| {
                // One line per row: line breaks become spaces, pipes are escaped, and HTML-like
                // brackets cannot open a tag in a renderer.
                cell_text(item.get(f))
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace('\\', "\\\\")
                    .replace('|', "\\|")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            })
            .collect();
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    out
}

/// RFC 4180: a field with a comma, quote or line break is quoted and its quotes doubled. A field
/// that a spreadsheet would read as a formula (`=`, `+`, `-`, `@`, tab, carriage return) is
/// prefixed with `'`.
pub fn csv_field(text: &str) -> String {
    let guarded = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn csv(fields: &[String], items: &[Map<String, Value>]) -> String {
    let mut out = String::new();
    out.push_str(
        &fields
            .iter()
            .map(|f| csv_field(f))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
    for item in items {
        let row: Vec<String> = fields
            .iter()
            .map(|f| match item.get(f) {
                // Numbers stay plain so a negative score is not prefixed.
                Some(Value::Number(n)) => n.to_string(),
                other => csv_field(&cell_text(other)),
            })
            .collect();
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}
