//! Strict parsing of the page's replies (design spec sections 6.1 to 6.5 and 7).
//!
//! A reply is page-controlled text. It is parsed field by field, every string is clipped and
//! stripped of control characters, and anything that does not have the expected shape makes the
//! point [`Unresolved`] (the gate then asks, it never guesses).
use serde_json::Value;

use super::coord::{CssPoint, Rect};

const MAX_TEXT: usize = 80;
const MAX_FIELD: usize = 200;
const MAX_URL: usize = 500;
const MAX_PATH: usize = 400;
/// The most paths kept from `elementsFromPoint`.
pub const MAX_CHAIN: usize = 12;
/// The most clickable candidates (spec section 7).
pub const MAX_CANDIDATES: usize = 80;
const VIEW_EPS: f64 = 1e-3;

/// Why the gate cannot tell what a click would reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// The script did not answer, or answered in a shape that is not known.
    NoReply,
    Frame,
    Shadow,
    Canvas,
    Transform,
    PinchZoom,
    ViewportOffset,
    SizeChanged,
    OutsideViewport,
    /// A nameless, textless top element over an interactive one (the clickjacking shape).
    CoveredByOverlay,
    NothingThere,
}

impl Unresolved {
    /// A sentence for the approval card.
    pub fn reason(self) -> &'static str {
        match self {
            Self::NoReply => "the page did not answer in a form zptah can read",
            Self::Frame => "the point is inside a frame, whose content zptah cannot check",
            Self::Shadow => "the point is on a shadow DOM element, which zptah cannot read",
            Self::Canvas => "the point is on a canvas, which has no elements zptah can read",
            Self::Transform => "the element is transformed (rotated, scaled or filtered), so its place is uncertain",
            Self::PinchZoom => "the page is pinch-zoomed, so coordinates do not match the layout",
            Self::ViewportOffset => "the visible area is offset from the layout viewport",
            Self::SizeChanged => "the page size differs from the last screenshot, so the Mono's coordinates may be stale",
            Self::OutsideViewport => "the point is outside the visible page",
            Self::CoveredByOverlay => "an invisible, unnamed layer covers a control at that point",
            Self::NothingThere => "no element is at that point",
        }
    }
}

/// The view values of spec section 6.0.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    pub dpr: f64,
    pub vv_scale: f64,
    pub vv_offset_left: f64,
    pub vv_offset_top: f64,
    pub inner_w: f64,
    pub inner_h: f64,
}

/// What the page says about one element. Every string is clipped and has no control characters.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementInfo {
    /// Upper case tag name.
    pub tag: String,
    pub role: Option<String>,
    /// `aria-label`.
    pub label: Option<String>,
    /// Visible text, at most 80 characters.
    pub text: Option<String>,
    pub input_type: Option<String>,
    pub autocomplete: Option<String>,
    pub name: Option<String>,
    pub href: Option<String>,
    pub target: Option<String>,
    /// Index among `document.forms`.
    pub form: Option<usize>,
    pub form_action: Option<String>,
    /// Text of the form's default submit button.
    pub submit_text: Option<String>,
    pub disabled: bool,
    /// The element is editable (`contenteditable`, inherited): a text field to the user.
    pub editable: bool,
    /// The element is, holds, or sits beside a `type=file` input: a file drop zone.
    pub file_zone: bool,
    pub pointer_events: Option<String>,
    pub cursor: Option<String>,
    pub rect: Rect,
    /// The DOM path that identifies the node.
    pub path: String,
}

impl ElementInfo {
    /// What the element shows: its text, or its `aria-label`.
    pub fn shown_name(&self) -> String {
        fn pick(s: &Option<String>) -> Option<&str> {
            s.as_deref().map(str::trim).filter(|t| !t.is_empty())
        }
        pick(&self.text)
            .or_else(|| pick(&self.label))
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The flags of the point script.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointFlags {
    pub iframe: bool,
    pub shadow: bool,
    pub canvas: bool,
    pub covered: bool,
    pub transform: bool,
}

/// What `POINT_SCRIPT` answered.
#[derive(Clone, Debug, PartialEq)]
pub struct PointInfo {
    /// The CSS point the script was asked about, as it echoed it.
    pub point: CssPoint,
    pub view: ViewState,
    /// The element that receives the click.
    pub top: Option<ElementInfo>,
    /// The nearest interactive ancestor of `top`, or the interactive element it covers.
    pub interactive: Option<ElementInfo>,
    /// Paths of the whole `elementsFromPoint` list, at most 12, top first.
    pub chain: Vec<String>,
    pub flags: PointFlags,
}

/// A point the gate can tell about (spec section 6.2).
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub top: ElementInfo,
    pub interactive: Option<ElementInfo>,
    pub covered: bool,
}

impl Resolved {
    /// The element the decision is made on: the interactive one when there is one, else the top.
    pub fn effective(&self) -> &ElementInfo {
        self.interactive.as_ref().unwrap_or(&self.top)
    }
}

// ---- strict readers ----

/// The script's own JSON string out of an `eval` reply (`data`: `{origin, result}`).
fn unwrap_reply(data: &Value) -> Option<Value> {
    serde_json::from_str(data["result"].as_str()?).ok()
}

fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// An optional string field: absent or null is `None`, a non string is an error.
fn opt_str(v: &Value, key: &str, max: usize) -> Result<Option<String>, ()> {
    match &v[key] {
        Value::Null => Ok(None),
        Value::String(s) => {
            let s = clean(s, max);
            Ok((!s.is_empty()).then_some(s))
        }
        _ => Err(()),
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn num_field(v: &Value, key: &str) -> Result<f64, ()> {
    number(&v[key]).ok_or(())
}

fn flag(v: &Value, key: &str) -> Result<bool, ()> {
    v[key].as_bool().ok_or(())
}

fn rect_of(v: &Value) -> Result<Rect, ()> {
    let a = v.as_array().filter(|a| a.len() == 4).ok_or(())?;
    let n = |i: usize| number(&a[i]).ok_or(());
    Ok(Rect {
        x: n(0)?,
        y: n(1)?,
        w: n(2)?,
        h: n(3)?,
    })
}

fn point_of(v: &Value) -> Result<CssPoint, ()> {
    let r = v.as_array().filter(|a| a.len() == 2).ok_or(())?;
    Ok(CssPoint {
        x: number(&r[0]).ok_or(())?,
        y: number(&r[1]).ok_or(())?,
    })
}

fn view_of(v: &Value) -> Result<ViewState, ()> {
    Ok(ViewState {
        dpr: num_field(v, "dpr")?,
        vv_scale: num_field(v, "scale")?,
        vv_offset_left: num_field(v, "ol")?,
        vv_offset_top: num_field(v, "ot")?,
        inner_w: num_field(v, "iw")?,
        inner_h: num_field(v, "ih")?,
    })
}

fn element_of(v: &Value) -> Result<ElementInfo, ()> {
    if !v.is_object() {
        return Err(());
    }
    let tag = opt_str(v, "tag", 40)?.ok_or(())?.to_ascii_uppercase();
    let path = opt_str(v, "path", MAX_PATH)?.ok_or(())?;
    let form = match &v["fi"] {
        Value::Null => None,
        n => Some(n.as_u64().ok_or(())? as usize),
    };
    Ok(ElementInfo {
        tag,
        role: opt_str(v, "role", MAX_FIELD)?,
        label: opt_str(v, "label", MAX_TEXT)?,
        text: opt_str(v, "text", MAX_TEXT)?,
        input_type: opt_str(v, "type", MAX_FIELD)?,
        autocomplete: opt_str(v, "ac", MAX_FIELD)?,
        name: opt_str(v, "name", MAX_FIELD)?,
        href: opt_str(v, "href", MAX_URL)?,
        target: opt_str(v, "target", MAX_FIELD)?,
        form,
        form_action: opt_str(v, "fa", MAX_URL)?,
        submit_text: opt_str(v, "sb", MAX_TEXT)?,
        disabled: flag(v, "disabled")?,
        editable: flag(v, "ce")?,
        file_zone: flag(v, "fl")?,
        pointer_events: opt_str(v, "pe", MAX_FIELD)?,
        cursor: opt_str(v, "cursor", MAX_FIELD)?,
        rect: rect_of(&v["rect"])?,
        path,
    })
}

fn optional_element(v: &Value) -> Result<Option<ElementInfo>, ()> {
    if v.is_null() {
        Ok(None)
    } else {
        element_of(v).map(Some)
    }
}

fn flags_of(v: &Value) -> Result<PointFlags, ()> {
    Ok(PointFlags {
        iframe: flag(v, "iframe")?,
        shadow: flag(v, "shadow")?,
        canvas: flag(v, "canvas")?,
        covered: flag(v, "covered")?,
        transform: flag(v, "transform")?,
    })
}

fn point_info_of(v: &Value) -> Result<PointInfo, ()> {
    let chain: Vec<String> = v["chain"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= MAX_CHAIN)
        .ok_or(())?
        .iter()
        .map(|p| {
            p.as_str()
                .map(|s| clean(s, MAX_PATH))
                .filter(|s| !s.is_empty())
        })
        .collect::<Option<_>>()
        .ok_or(())?;
    let top = optional_element(&v["top"])?;
    if top.as_ref().is_some_and(|t| t.path != chain[0]) {
        return Err(());
    }
    Ok(PointInfo {
        point: point_of(&v["pt"])?,
        view: view_of(&v["view"])?,
        top,
        interactive: optional_element(&v["interactive"])?,
        chain,
        flags: flags_of(&v["flags"])?,
    })
}

/// Reads the reply to `POINT_SCRIPT` (an `eval` reply: `{origin, result}`).
pub fn parse_point(data: &Value) -> Result<PointInfo, Unresolved> {
    match unwrap_reply(data) {
        Some(Value::Null) => Err(Unresolved::NothingThere),
        Some(v) if v.is_object() => point_info_of(&v).map_err(|()| Unresolved::NoReply),
        _ => Err(Unresolved::NoReply),
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= VIEW_EPS
}

/// Applies spec 6.2 and 6.0: can the gate tell what a click here reaches?
/// `screenshot_size` is the CSS size of the Mono's latest screenshot; `None` means the caller has
/// no comparison to make (the blind-click guard refuses a missing screenshot before this runs).
pub fn classify_resolution(
    info: &PointInfo,
    screenshot_size: Option<(f64, f64)>,
) -> Result<Resolved, Unresolved> {
    let v = &info.view;
    if !near(v.vv_scale, 1.0) {
        return Err(Unresolved::PinchZoom);
    }
    if !near(v.vv_offset_left, 0.0) || !near(v.vv_offset_top, 0.0) {
        return Err(Unresolved::ViewportOffset);
    }
    if let Some((w, h)) = screenshot_size {
        if !near(w, v.inner_w) || !near(h, v.inner_h) {
            return Err(Unresolved::SizeChanged);
        }
    }
    let p = info.point;
    if p.x < 0.0 || p.y < 0.0 || p.x >= v.inner_w || p.y >= v.inner_h {
        return Err(Unresolved::OutsideViewport);
    }
    let top = info.top.clone().ok_or(Unresolved::NothingThere)?;
    let f = info.flags;
    if f.iframe || matches!(top.tag.as_str(), "IFRAME" | "FRAME" | "OBJECT" | "EMBED") {
        return Err(Unresolved::Frame);
    }
    if f.shadow {
        return Err(Unresolved::Shadow);
    }
    if f.canvas || top.tag == "CANVAS" {
        return Err(Unresolved::Canvas);
    }
    if f.transform {
        return Err(Unresolved::Transform);
    }
    if f.covered && info.interactive.is_some() && top.shown_name().is_empty() {
        return Err(Unresolved::CoveredByOverlay);
    }
    Ok(Resolved {
        top,
        interactive: info.interactive.clone(),
        covered: f.covered,
    })
}

fn same_element(a: &ElementInfo, b: &ElementInfo) -> bool {
    a.tag == b.tag
        && a.role == b.role
        && a.label == b.label
        && a.text == b.text
        && a.name == b.name
        && a.href == b.href
        && a.form_action == b.form_action
        && a.path == b.path
        && a.input_type == b.input_type
        && a.disabled == b.disabled
        && a.editable == b.editable
        && a.file_zone == b.file_zone
        && a.target == b.target
        && a.autocomplete == b.autocomplete
        && a.rect.rounded() == b.rect.rounded()
}

fn same_optional(a: &Option<ElementInfo>, b: &Option<ElementInfo>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_element(a, b),
        _ => false,
    }
}

/// Spec 6.5 step 2: the same element at the same place (tag, role, name, href, form action,
/// rounded rect, the order of the chain, the view values).
pub fn same_identity(a: &PointInfo, b: &PointInfo) -> bool {
    a.chain == b.chain
        && a.view == b.view
        && a.flags == b.flags
        && same_optional(&a.top, &b.top)
        && same_optional(&a.interactive, &b.interactive)
}

/// Whether the deepest `:hover` element is exactly the resolved one (never a child or a parent).
pub fn hover_matches(resolved_path: &str, hover_path: Option<&str>) -> bool {
    hover_path == Some(resolved_path) && !resolved_path.is_empty()
}

/// Reads the reply to `HOVER_SCRIPT`: the path of the deepest hovered element, or `None`.
pub fn parse_hover(data: &Value) -> Option<String> {
    let path = unwrap_reply(data)?.as_str().map(|s| clean(s, MAX_PATH))?;
    (!path.is_empty()).then_some(path)
}

// ---- the drag recorder ----

/// One trusted drag event the page recorded (`DRAG_RECORDER_SCRIPT`).
#[derive(Clone, Debug, PartialEq)]
pub struct DragEvent {
    /// The recorder's sequence number, increasing.
    pub n: u64,
    /// `dragstart`, `dragenter`, `dragover`, `drop` or `dragend`.
    pub kind: String,
    /// The path of the event's target.
    pub path: String,
    pub x: f64,
    pub y: f64,
}

const DRAG_KINDS: [&str; 5] = ["dragstart", "dragenter", "dragover", "drop", "dragend"];

/// Reads the reply to `DRAG_RECORDER_SCRIPT`: the sequence number recorded so far (the baseline).
/// `None` (null, or any other shape) means the recorder is not there, and the drag must not start.
pub fn parse_drag_baseline(data: &Value) -> Option<u64> {
    unwrap_reply(data)?["seq"].as_u64()
}

/// One recorded event as the recorder writes it: `{n, t, p, x, y}`.
fn parse_drag_event(e: &Value) -> Option<DragEvent> {
    let kind = e["t"].as_str().filter(|k| DRAG_KINDS.contains(k))?;
    Some(DragEvent {
        n: e["n"].as_u64()?,
        kind: kind.to_owned(),
        path: clean(e["p"].as_str()?, MAX_PATH),
        x: number(&e["x"])?,
        y: number(&e["y"])?,
    })
}

/// Reads the reply to `DRAG_EVENTS_SCRIPT`: the recorded events, oldest first, with strictly
/// increasing sequence numbers. The latest trusted `dragstart` is kept outside the rolling buffer
/// (`start`) so it cannot fall out; it is merged in by its sequence number (once). `None` for null
/// or any other shape (one bad entry rejects all).
pub fn parse_drag_events(data: &Value) -> Option<Vec<DragEvent>> {
    let v = unwrap_reply(data)?;
    let list = v["ev"].as_array().filter(|a| a.len() <= 30)?;
    let mut out: Vec<DragEvent> = Vec::new();
    for e in list {
        let ev = parse_drag_event(e)?;
        if out.last().is_some_and(|last| last.n >= ev.n) {
            return None;
        }
        out.push(ev);
    }
    if !v["start"].is_null() {
        let start = parse_drag_event(&v["start"]).filter(|s| s.kind == "dragstart")?;
        if !out.iter().any(|e| e.n == start.n) {
            let at = out.iter().position(|e| e.n > start.n).unwrap_or(out.len());
            out.insert(at, start);
        }
    }
    Some(out)
}

/// The events recorded after the press (`n` above the baseline).
pub fn drag_events_since(events: &[DragEvent], baseline: u64) -> impl Iterator<Item = &DragEvent> {
    events.iter().filter(move |e| e.n > baseline)
}

/// Whether the drag started as a native HTML5 drag: a trusted `dragstart` after the press.
pub fn drag_started(events: &[DragEvent], baseline: u64) -> bool {
    drag_events_since(events, baseline).any(|e| e.kind == "dragstart")
}

/// The drop check of an HTML5 drag, in place of the `:hover` check (which cannot work during a
/// native drag): the newest event after the press is a `dragover` or `dragenter` whose target is
/// exactly the element classified at the drop point (not a child, not a parent) and whose
/// `clientX`, `clientY` are exactly the rounded CSS point of the drop.
pub fn drop_confirmed(
    events: &[DragEvent],
    baseline: u64,
    drop_path: &str,
    point: CssPoint,
) -> bool {
    let Some(last) = drag_events_since(events, baseline).last() else {
        return false;
    };
    matches!(last.kind.as_str(), "dragover" | "dragenter")
        && hover_matches(drop_path, Some(&last.path))
        && last.x.round() == point.x.round()
        && last.y.round() == point.y.round()
}

/// Where a drag that was released back on its source ended, per the events after the press: the
/// newest `drop`, `dragover` or `dragenter` (a `dragend` is skipped) must be on exactly the source
/// element at exactly the source point. `false` when there is none, or it says anything else.
pub fn released_on_source(
    events: &[DragEvent],
    baseline: u64,
    source_path: &str,
    point: CssPoint,
) -> bool {
    let Some(last) = drag_events_since(events, baseline)
        .filter(|e| matches!(e.kind.as_str(), "drop" | "dragover" | "dragenter"))
        .last()
    else {
        return false;
    };
    hover_matches(source_path, Some(&last.path))
        && last.x.round() == point.x.round()
        && last.y.round() == point.y.round()
}

/// Whether the page saw the drag end: a `drop` or a `dragend` after the press.
pub fn drag_ended(events: &[DragEvent], baseline: u64) -> bool {
    drag_events_since(events, baseline).any(|e| matches!(e.kind.as_str(), "drop" | "dragend"))
}

/// Whether the page got a `drop` event after the press.
pub fn drag_dropped(events: &[DragEvent], baseline: u64) -> bool {
    drag_events_since(events, baseline).any(|e| e.kind == "drop")
}

// ---- calibration probes ----

/// One calibration probe element.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub path: String,
    pub rect: Rect,
    pub centre: CssPoint,
}

/// What `PROBE_SCRIPT` answered.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeSet {
    pub probes: Vec<Probe>,
    pub view: ViewState,
    /// `(screenX, screenY)`.
    pub screen: Option<(f64, f64)>,
    /// `(outerWidth, outerHeight)`.
    pub outer: Option<(f64, f64)>,
}

fn probe_set_of(v: &Value) -> Result<ProbeSet, ()> {
    let probes = v["probes"]
        .as_array()
        .filter(|a| a.len() <= 3)
        .ok_or(())?
        .iter()
        .map(|p| {
            Ok(Probe {
                path: opt_str(p, "path", MAX_PATH)?.ok_or(())?,
                rect: rect_of(&p["rect"])?,
                centre: point_of(&p["c"])?,
            })
        })
        .collect::<Result<Vec<_>, ()>>()?;
    let win = &v["win"];
    let pair = |a: &str, b: &str| Some((number(&win[a])?, number(&win[b])?));
    Ok(ProbeSet {
        probes,
        view: view_of(&v["view"])?,
        screen: pair("sx", "sy"),
        outer: pair("ow", "oh"),
    })
}

/// Reads the reply to `PROBE_SCRIPT`.
pub fn parse_probes(data: &Value) -> Result<ProbeSet, Unresolved> {
    unwrap_reply(data)
        .filter(Value::is_object)
        .and_then(|v| probe_set_of(&v).ok())
        .ok_or(Unresolved::NoReply)
}

// ---- clickable candidates (spec section 7) ----

/// One element the accessibility snapshot does not list.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub label: String,
    pub tag: String,
    pub rect: Rect,
    pub centre: CssPoint,
    pub path: String,
}

/// A `g` ref: the handle of a [`Candidate`] in one snapshot epoch.
#[derive(Clone, Debug, PartialEq)]
pub struct GRef {
    /// `g3`.
    pub name: String,
    pub path: String,
    pub centre: CssPoint,
    pub rect: Rect,
    pub label: String,
}

fn candidate_of(v: &Value) -> Result<Candidate, ()> {
    Ok(Candidate {
        label: opt_str(v, "label", MAX_TEXT)?.unwrap_or_default(),
        tag: opt_str(v, "tag", 40)?.ok_or(())?.to_ascii_lowercase(),
        rect: rect_of(&v["rect"])?,
        centre: point_of(&v["c"])?,
        path: opt_str(v, "path", MAX_PATH)?.ok_or(())?,
    })
}

/// Reads the reply to `CLICKABLE_SCRIPT`. `None` when the script failed or answered in another
/// shape (the snapshot is then returned unchanged). At most 80 candidates are kept.
pub fn parse_clickable(data: &Value) -> Option<Vec<Candidate>> {
    let value = unwrap_reply(data)?;
    value
        .as_array()?
        .iter()
        .take(MAX_CANDIDATES)
        .map(|c| candidate_of(c).ok())
        .collect()
}

/// The snapshot lines for the candidates and the `g` refs they stand for. `label_cleaner` is the
/// caller's page-text cleaner (invisible characters, secrets, fence).
pub fn render_clickable_lines(
    candidates: &[Candidate],
    label_cleaner: &dyn Fn(&str) -> String,
) -> (String, Vec<GRef>) {
    let mut text = String::new();
    let mut refs = Vec::new();
    for (i, c) in candidates.iter().take(MAX_CANDIDATES).enumerate() {
        let name = format!("g{}", i + 1);
        let label = label_cleaner(&c.label).replace(['"', '\n', '\r'], "'");
        let label = label.trim();
        let quoted = if label.is_empty() {
            String::new()
        } else {
            format!(" \"{label}\"")
        };
        text.push_str(&format!(
            "- clickable{quoted} [ref={name}] ({}, {}x{})\n",
            c.tag,
            c.rect.w.round() as i64,
            c.rect.h.round() as i64
        ));
        refs.push(GRef {
            name,
            path: c.path.clone(),
            centre: c.centre,
            rect: c.rect,
            label: label.to_string(),
        });
    }
    (text, refs)
}

/// Accepts `g3`, `@g3` and `[ref=g3]`: `g` and one to three digits, a number from 1 to 80, no
/// leading zero. Returns the canonical name (`g3`).
pub fn parse_gref(text: &str) -> Result<String, String> {
    let t = text.trim();
    let t = t
        .strip_prefix("[ref=")
        .and_then(|r| r.strip_suffix(']'))
        .or_else(|| t.strip_prefix('@'))
        .unwrap_or(t);
    let bad = || {
        format!(
            "`{}` is not a g ref (use g1 to g{MAX_CANDIDATES})",
            clean(text, 40)
        )
    };
    let digits = t.strip_prefix('g').ok_or_else(bad)?;
    if digits.is_empty()
        || digits.len() > 3
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(bad());
    }
    let n: usize = digits.parse().map_err(|_| bad())?;
    if (1..=MAX_CANDIDATES).contains(&n) {
        Ok(format!("g{n}"))
    } else {
        Err(bad())
    }
}
