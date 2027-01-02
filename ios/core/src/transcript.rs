//! Applying conversation watch frames to the turns the client has (web/app/src/data/watchUpdates.ts).
//! `None` means a frame named something this client never got: open a fresh watch.

use serde_json::{Map, Value};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Applied {
    pub turns: Vec<Value>,
    pub busy: Option<bool>,
    pub older: Option<bool>,
    /// Ordered question transitions; `Value::Null` clears.
    pub questions: Vec<Value>,
    pub error: Option<String>,
    /// The last `approvals` a frame carried (an empty array clears); `None` when unchanged.
    pub approvals: Option<Value>,
    pub usage_limit: Option<Value>,
    /// The last `cloud` a frame carried; `None` when unchanged.
    pub cloud: Option<Value>,
}

fn edit_value(
    value: &Value,
    edit: &Map<String, Value>,
    path: &[Value],
    depth: usize,
) -> Option<Value> {
    if depth == path.len() {
        if let Some(append) = edit.get("append") {
            let from = edit.get("from")?.as_u64()?;
            let current = value.as_str()?;
            // `from` counts UTF-16 code units in the desktop and the PWA.
            if current.encode_utf16().count() as u64 != from {
                return None;
            }
            return Some(Value::String(format!("{current}{}", append.as_str()?)));
        }
        return edit.get("value").cloned();
    }
    let key = &path[depth];
    let last = depth == path.len() - 1;
    let has_value = edit.contains_key("value");
    let remove = edit.get("remove") == Some(&Value::Bool(true));
    match (value, key) {
        (Value::Array(items), Value::Number(n)) => {
            let index = usize::try_from(n.as_u64()?).ok()?;
            if !(index < items.len() || (index == items.len() && last && has_value)) {
                return None;
            }
            let mut next = items.clone();
            if last && remove {
                next.remove(index);
            } else if index == items.len() {
                next.push(edit_value(&Value::Null, edit, path, depth + 1)?);
            } else {
                next[index] = edit_value(&items[index], edit, path, depth + 1)?;
            }
            Some(Value::Array(next))
        }
        (Value::Object(record), Value::String(k)) => {
            if !record.contains_key(k) && !(last && has_value) {
                return None;
            }
            let mut next = record.clone();
            if last && remove {
                next.remove(k);
            } else {
                let child =
                    edit_value(record.get(k).unwrap_or(&Value::Null), edit, path, depth + 1)?;
                next.insert(k.clone(), child);
            }
            Some(Value::Object(next))
        }
        _ => None,
    }
}

fn turn_id(turn: &Value) -> Option<&str> {
    turn.get("id")?.as_str()
}

/// Applies `frames` in order to `previous`.
pub fn apply_frames(previous: &[Value], frames: &[Value]) -> Option<Applied> {
    let mut out = Applied {
        turns: previous.to_vec(),
        ..Applied::default()
    };
    for frame in frames {
        if let Some(error) = frame
            .get("error")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
        {
            out.error = Some(error.to_owned());
            continue;
        }
        out.error = None;
        if let Some(v) = frame.get("usageLimit") {
            out.usage_limit = Some(v.clone());
        }
        if let Some(v) = frame.get("cloud") {
            out.cloud = Some(v.clone());
        }
        if let Some(v) = frame.get("busy").and_then(Value::as_bool) {
            out.busy = Some(v);
        }
        if let Some(v) = frame.get("older").and_then(Value::as_bool) {
            out.older = Some(v);
        }
        if let Some(v) = frame.get("question") {
            out.questions.push(v.clone());
        }
        if let Some(v) = frame.get("approvals") {
            out.approvals = Some(v.clone());
        }
        let Some(order) = frame.get("order").and_then(Value::as_array) else {
            continue;
        };
        let mut known: Vec<(String, Value)> = out
            .turns
            .iter()
            .filter_map(|t| Some((turn_id(t)?.to_owned(), t.clone())))
            .collect();
        let upsert = |known: &mut Vec<(String, Value)>, id: String, turn: Value| match known
            .iter_mut()
            .find(|(k, _)| *k == id)
        {
            Some(slot) => slot.1 = turn,
            None => known.push((id, turn)),
        };
        for turn in frame
            .get("turns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = turn_id(turn)?.to_owned();
            upsert(&mut known, id, turn.clone());
        }
        for patch in frame
            .get("patches")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = patch.get("id")?.as_str()?;
            let mut turn = known.iter().find(|(k, _)| k == id)?.1.clone();
            for edit in patch.get("edits")?.as_array()? {
                let edit = edit.as_object()?;
                let path = edit.get("path")?.as_array()?;
                turn = edit_value(&turn, edit, path, 0)?;
            }
            if turn_id(&turn) != Some(id) {
                return None;
            }
            upsert(&mut known, id.to_owned(), turn);
        }
        let mut next = Vec::with_capacity(order.len());
        for id in order {
            let id = id.as_str()?;
            next.push(known.iter().find(|(k, _)| k == id)?.1.clone());
        }
        out.turns = next;
    }
    Some(out)
}

/// The readable text of a turn item, for the plain transcript view and notifications.
pub fn item_text(item: &Value) -> Option<String> {
    for key in ["text", "markdown", "content", "summary", "label", "title"] {
        if let Some(s) = item
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return Some(s.to_owned());
        }
    }
    None
}
