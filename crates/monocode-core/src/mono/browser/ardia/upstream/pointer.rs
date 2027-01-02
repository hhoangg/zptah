//! The pointer tools of the Ardia upstream (design spec sections 6 and 7, phase 1): `browser_mouse`,
//! `browser_drag`, `browser_hover` at a point or on a `g` ref, `browser_click` on a `g` ref (or
//! with `double` / `button`), and the `g` refs the snapshot lists for elements with no role.
//!
//! Coordinates are CSS pixels of the viewport. The gate, not the Mono, converts them to whatever
//! `ardia browse mouse` takes, through a map it measured on this tab (`pointer::calibrate`), and
//! it fails closed everywhere: an unexpected reply, a failed calibration or an element that is not
//! exactly the one that was classified means nothing is pressed.
//!
//! One call is this sequence (spec 6.5), the same for a click, a hover and each end of a drag:
//!
//! 1. refuse when the Mono has not looked at this page since it loaded (the blind-click guard),
//!    calibrate the tab when needed, and ask the page what is at the point (`POINT_SCRIPT`);
//! 2. a point the gate can tell becomes the inputs of the shared classifier through the SAME code
//!    as an `eN` ref (`evaluate_rows` on a synthetic read), so a point click on an element is
//!    judged exactly like a ref click on it; a point it cannot tell (frame, shadow DOM, canvas, a
//!    transformed or covering layer, a zoomed page) is `blind_pointer`, which asks at every level;
//! 3. the card (when asked), then the point is resolved AGAIN and must be the same element;
//! 4. `mouse move` alone, then a third resolve and the deepest `:hover` element, which must be
//!    exactly the element of step 3 (never a child or a parent);
//! 5. only then the press (a drag checks its drop point with the events the page recorded when it
//!    is a native HTML5 drag, because `:hover` does not follow the pointer then), then the tab URL
//!    is read, the origin rules run and stray windows are
//!    closed, as after every act, and one audit row says what was hit and where.
//!
//! A pointer call is never repeated: when Ardia goes away after a command was sent the Mono is told
//! the outcome is unknown.
use super::act::{classifier_name, is_field_role, Op, Plan, GRANT_ENDED, NEVER_SEEN};
use super::fresh::{self, Attrs, FormActions, CHANGED};
use super::read::Read;
use super::*;
use crate::mono::browser::ardia::pointer::adapter::{self, Button, Cmd, PointerError};
use crate::mono::browser::ardia::pointer::calibrate::{
    calibrate, verify_after_move, Calibration, CalibrationCache, PointerIo,
};
use crate::mono::browser::ardia::pointer::coord::{css_point, CssPoint, DevicePoint};
use crate::mono::browser::ardia::pointer::resolve::{
    classify_resolution, drag_dropped, drag_ended, drag_started, drop_confirmed, parse_clickable,
    parse_drag_baseline, parse_drag_events, parse_gref, parse_hover, parse_point, parse_probes,
    released_on_source, render_clickable_lines, same_identity, DragEvent, ElementInfo, GRef,
    PointInfo, ProbeSet, Resolved, Unresolved, ViewState,
};
use crate::mono::browser::ardia::pointer::scripts::{
    is_pointer_gate_script, point_script, CLICKABLE_SCRIPT, DRAG_EVENTS_SCRIPT,
    DRAG_RECORDER_SCRIPT, HOVER_SCRIPT, PROBE_SCRIPT,
};
use crate::mono::browser::copy::{ActionDesc, CardFacts, PointEnd, PointTarget};
use crate::mono::browser::risk::decide::Decision;
use crate::mono::browser::risk::signals::{extract_amounts, registrable_domain_of, site_category};
use crate::mono::browser::risk::Category;
use crate::mono::browser::trust::audit::{AuditDecision, DecisionAudit};
use crate::mono::browser::trust::{
    Action as TrustAction, Answer, Config as TrustConfig, Evaluation, Tier,
};
use std::collections::BTreeSet;

/// The synthetic ref a point stands for when its element is judged like a ref.
const PT_REF: &str = "pt";
/// Blind pointer cards one turn may show (spec 6.4); the user speaking again resets it.
pub(super) const MAX_BLIND_CARDS: u32 = 3;
/// What the Mono is told when it never looked at the page (the blind-click guard).
pub(super) const LOOK_FIRST: &str = "Take a browser_screenshot or a browser_snapshot of this page first: zptah does not click coordinates on a page you have not looked at since it loaded. Nothing was done.";

// ---- what the gate remembers per tab ----

/// The page the Mono last looked at on a tab, and the size it saw (CSS px).
#[derive(Clone, Debug)]
pub(super) struct Looked {
    pub url: String,
    pub width: f64,
    pub height: f64,
}

/// The `g` refs of the last full snapshot of a tab.
#[derive(Clone, Debug)]
pub(super) struct GRefSet {
    pub url: String,
    #[allow(dead_code)]
    pub epoch: Option<u64>,
    pub refs: Vec<GRef>,
}

/// What the pointer tools keep in one conversation.
#[derive(Default)]
pub(super) struct PointerState {
    looked: HashMap<String, Looked>,
    grefs: HashMap<String, GRefSet>,
    calibration: CalibrationCache,
    blind_cards: u32,
}

impl PointerState {
    /// The tab has a new document (or was reloaded): what was looked at and its `g` refs are gone.
    /// The calibration stays: it is checked against the view values at every use.
    pub(super) fn forget_page(&mut self, tab: &str) {
        self.looked.remove(tab);
        self.grefs.remove(tab);
    }
    /// The user spoke: the blind cards of the last turn do not count any more.
    pub(super) fn new_turn(&mut self) {
        self.blind_cards = 0;
    }
}

// ---- the call ----

/// Where a pointer action happens.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Point(f64, f64),
    /// A `g` ref (`g3`).
    G(String),
    /// An `eN` ref, clicked at the centre of its box.
    Ref(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gesture {
    Move,
    Click,
    Double,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Call {
    One { gesture: Gesture, target: Target },
    Drag { from: Target, to: Target },
}

fn coordinate(v: &Value, key: &str) -> Result<f64, String> {
    match &v[key] {
        Value::Number(n) => n
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("`{key}` is not a usable number.")),
        _ => Err(format!(
            "`{key}` must be a number (CSS pixels of the viewport), never text."
        )),
    }
}

fn ref_text(v: &Value) -> Option<&str> {
    v["ref"].as_str().or_else(|| v["target"].as_str())
}

fn is_g_text(raw: &str) -> bool {
    let t = raw.trim();
    let t = t
        .strip_prefix("[ref=")
        .and_then(|r| r.strip_suffix(']'))
        .unwrap_or(t);
    t.strip_prefix('@').unwrap_or(t).starts_with('g')
}

fn target_ref(raw: &str) -> Result<Target, String> {
    if is_g_text(raw) {
        parse_gref(raw).map(Target::G)
    } else {
        fresh::parse_ref(raw).map(Target::Ref)
    }
}

/// One end of a drag, or the target of a hover: `{ref}` or `{x, y}`.
fn end_of(v: &Value, label: &str) -> Result<Target, String> {
    if !v.is_object() {
        return Err(format!(
            "`{label}` must be an object: {{\"ref\": \"g3\"}} or {{\"x\": 100, \"y\": 200}}."
        ));
    }
    let has_point = !v["x"].is_null() || !v["y"].is_null();
    let has_ref = !v["ref"].is_null() || !v["target"].is_null();
    match (has_point, has_ref) {
        (true, true) => Err(format!("Give `{label}` either a ref or x and y, not both.")),
        (false, false) => Err(format!("`{label}` needs a ref, or x and y.")),
        (true, false) => Ok(Target::Point(coordinate(v, "x")?, coordinate(v, "y")?)),
        (false, true) => {
            let raw = ref_text(v).ok_or_else(|| format!("`ref` of `{label}` must be text."))?;
            target_ref(raw)
        }
    }
}

fn flag_given(v: &Value) -> Result<bool, String> {
    match v {
        Value::Null | Value::Bool(false) => Ok(false),
        Value::Bool(true) => Ok(true),
        _ => Err("`double` is true or false.".into()),
    }
}

fn button_given(v: &Value) -> Result<bool, String> {
    match v.as_str() {
        None if v.is_null() => Ok(false),
        Some("left") => Ok(false),
        Some("right") => Ok(true),
        _ => Err("`button` is left or right.".into()),
    }
}

/// Whether `browser_click` or `browser_hover` with these arguments goes through the pointer path.
/// A plain `eN` ref click or hover stays exactly the act path of old.
pub(super) fn takes_pointer_path(name: &str, args: &Value) -> bool {
    let g = ref_text(args).is_some_and(is_g_text);
    match name {
        "browser_hover" => g || !args["x"].is_null() || !args["y"].is_null(),
        "browser_click" => {
            let double = !matches!(args["double"], Value::Null | Value::Bool(false));
            let button = !(args["button"].is_null() || args["button"].as_str() == Some("left"));
            g || double || button
        }
        _ => false,
    }
}

fn parse_call(name: &str, args: &Value) -> Result<Call, String> {
    match name {
        "browser_mouse" => {
            let gesture =
                match args["action"].as_str() {
                    Some("move") => Gesture::Move,
                    Some("click") => Gesture::Click,
                    Some("double_click") => Gesture::Double,
                    Some("right_click") => Gesture::Right,
                    _ => return Err(
                        "browser_mouse needs `action`: move, click, double_click or right_click."
                            .into(),
                    ),
                };
            Ok(Call::One {
                gesture,
                target: Target::Point(coordinate(args, "x")?, coordinate(args, "y")?),
            })
        }
        "browser_hover" => Ok(Call::One {
            gesture: Gesture::Move,
            target: end_of(args, "browser_hover")?,
        }),
        "browser_click" => {
            let raw = ref_text(args).ok_or(
                "This needs `ref`: the [ref=eN] or [ref=gN] of an element from a browser_snapshot.",
            )?;
            let target = target_ref(raw)?;
            let double = flag_given(&args["double"])?;
            let right = button_given(&args["button"])?;
            let gesture = match (double, right) {
                (true, true) => {
                    return Err("`double` and `button: right` cannot be combined.".into())
                }
                (true, false) => Gesture::Double,
                (false, true) => Gesture::Right,
                (false, false) => Gesture::Click,
            };
            Ok(Call::One { gesture, target })
        }
        "browser_drag" => Ok(Call::Drag {
            from: end_of(&args["from"], "from")?,
            to: end_of(&args["to"], "to")?,
        }),
        other => Err(format!("{other} is not a pointer tool.")),
    }
}

fn number_text(v: f64) -> String {
    adapter::format_number(v).unwrap_or_else(|_| "?".to_owned())
}

impl Target {
    fn words(&self) -> String {
        match self {
            Self::Point(x, y) => format!("({}, {})", number_text(*x), number_text(*y)),
            Self::G(g) => g.clone(),
            Self::Ref(r) => format!("{r} (its centre)"),
        }
    }
}

impl Call {
    /// What the audit and the card say was asked, never page text.
    fn summary(&self) -> String {
        match self {
            Self::One { gesture, target } => format!(
                "{} {}",
                match gesture {
                    Gesture::Move => "move the pointer to",
                    Gesture::Click => "click at",
                    Gesture::Double => "double-click at",
                    Gesture::Right => "right-click at",
                },
                target.words()
            ),
            Self::Drag { from, to } => format!("drag from {} to {}", from.words(), to.words()),
        }
    }
    fn command_word(&self) -> &'static str {
        match self {
            Self::One { .. } => "mouse",
            Self::Drag { .. } => "drag",
        }
    }
    fn ends(&self) -> Vec<&Target> {
        match self {
            Self::One { target, .. } => vec![target],
            Self::Drag { from, to } => vec![from, to],
        }
    }
}

// ---- what the page says about a point ----

/// One end of the call after the gate asked the page about it.
struct Aim {
    css: CssPoint,
    info: PointInfo,
    res: Result<Resolved, Unresolved>,
}

/// What every step of one call needs.
struct Ctx<'a> {
    tab: &'a str,
    /// A plan with no ref, for the refusal rows.
    plan: &'a Plan,
    /// The page the call happens on (URL, title).
    read: &'a Read,
    /// The size the Mono last saw.
    view: ViewState,
    size: (f64, f64),
}

/// The role the accessibility tree would give an element, from what the point script reports.
fn role_of(el: &ElementInfo) -> String {
    if let Some(role) = el
        .role
        .as_deref()
        .and_then(|r| r.split_whitespace().next())
        .filter(|r| !r.is_empty())
    {
        return role.to_lowercase();
    }
    let ty = el.input_type.as_deref().unwrap_or("").to_lowercase();
    match el.tag.as_str() {
        "A" if el.href.is_some() => "link",
        "BUTTON" | "SUMMARY" => "button",
        "SELECT" => "combobox",
        "TEXTAREA" => "textbox",
        "INPUT" => match ty.as_str() {
            "button" | "submit" | "reset" | "image" | "file" => "button",
            "checkbox" => "checkbox",
            "radio" => "radio",
            "search" => "searchbox",
            "number" => "spinbutton",
            "range" => "slider",
            _ => "textbox",
        },
        // A `contenteditable` region is a text box to the user (a compose box, a rich editor).
        _ if el.editable => "textbox",
        _ => "",
    }
    .to_owned()
}

/// What a drop does at the element where it lands (spec 6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropKind {
    /// A list, a button, anything else: judged as a click on it.
    Plain,
    /// A text field: typing text the gate cannot see.
    TextField,
    /// A file input or a drop zone: an upload.
    Upload,
}

fn drop_kind(el: &ElementInfo, role: &str) -> DropKind {
    let file = el.file_zone
        || el
            .input_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("file"));
    let zone = [&el.text, &el.label, &el.name]
        .into_iter()
        .flatten()
        .any(|t| {
            t.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| matches!(w, "drop" | "dropzone" | "upload"))
        });
    if file || zone {
        DropKind::Upload
    } else if is_field_role(role) && role != "combobox" {
        DropKind::TextField
    } else {
        DropKind::Plain
    }
}

/// Adds categories to the `declared_risk` of a call's arguments (the classifier reads them from
/// there; they can only add questions).
fn args_with(args: &Value, extra: &[Category]) -> Value {
    let mut out = args.clone();
    if extra.is_empty() {
        return out;
    }
    let mut ids: Vec<String> = out["declared_risk"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    for c in extra {
        if !ids.iter().any(|i| i == c.as_str()) {
            ids.push(c.as_str().to_owned());
        }
    }
    if let Some(map) = out.as_object_mut() {
        map.insert("declared_risk".into(), json!(ids));
    }
    out
}

/// The stronger of two evaluations: a refusal first, then a question (with every category of
/// both), then a grant, then nothing. An always-ask tier wins.
fn combine(a: Evaluation, b: Evaluation) -> Evaluation {
    let all: BTreeSet<Category> = a.categories.union(&b.categories).copied().collect();
    let decision = match (&a.decision, &b.decision) {
        (Decision::Deny(r), _) | (_, Decision::Deny(r)) => Decision::Deny(r.clone()),
        (Decision::Ask(_), _) | (_, Decision::Ask(_)) => {
            Decision::Ask(all.iter().copied().collect())
        }
        (Decision::AllowByGrant(x), Decision::AllowByGrant(y)) => {
            let both: BTreeSet<Category> = x.iter().chain(y).copied().collect();
            Decision::AllowByGrant(both.into_iter().collect())
        }
        (Decision::AllowByGrant(x), _) | (_, Decision::AllowByGrant(x)) => {
            Decision::AllowByGrant(x.clone())
        }
        _ => Decision::Allow,
    };
    let tier = if a.tier == Tier::Always || b.tier == Tier::Always {
        Tier::Always
    } else {
        a.tier
    };
    let reason = if a.reason == b.reason || b.reason.is_empty() {
        a.reason
    } else {
        format!("{}; {}", a.reason, b.reason)
    };
    Evaluation {
        decision,
        tier,
        categories: all,
        site: a.site,
        reason,
        sensitive_site: a.sensitive_site || b.sensitive_site,
        sends_to: a.sends_to.into_iter().chain(b.sends_to).collect(),
        destination_unknown: a.destination_unknown || b.destination_unknown,
    }
}

/// How the point stands in the audit: the element and the point, in CSS px.
fn resolved_text(aim: &Aim) -> String {
    let at = format!(
        "({}, {})",
        number_text(aim.css.x.round()),
        number_text(aim.css.y.round())
    );
    match &aim.res {
        Ok(res) => {
            let el = res.effective();
            let role = role_of(el);
            let name: String = clean(&el.shown_name()).chars().take(60).collect();
            let kind = match (role.is_empty(), name.is_empty()) {
                (true, true) => el.tag.to_lowercase(),
                (false, true) => role,
                (true, false) => format!("\"{name}\""),
                (false, false) => format!("{role} \"{name}\""),
            };
            format!("{kind} at {at}")
        }
        Err(why) => format!("unresolved ({}) at {at}", why.reason()),
    }
}

fn point_target(aim: &Aim, gesture: Gesture) -> PointTarget {
    match &aim.res {
        Ok(res) => {
            let el = res.effective();
            PointTarget::Resolved {
                role: role_of(el),
                name: clean(&el.shown_name()),
                covered: res.covered,
                double: gesture == Gesture::Double,
                right: gesture == Gesture::Right,
            }
        }
        Err(why) => PointTarget::Unresolved {
            why: why.reason().to_owned(),
            frame_origin: None,
        },
    }
}

fn point_end(aim: &Aim, gesture: Gesture) -> PointEnd {
    PointEnd {
        x: aim.css.x.round() as i64,
        y: aim.css.y.round() as i64,
        target: point_target(aim, gesture),
    }
}

// ---- Ardia and the page ----

/// A mouse command that failed, before or after the page could answer.
enum SendErr {
    Failure(Failure),
    Unexpected(PointerError),
}

/// How an end of the call is judged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EndRole {
    /// The one place of a click or a hover.
    Only(Gesture),
    /// The press of a drag: a click on the source.
    Source,
    /// The drop of a drag.
    Drop,
}

/// What one end of the call came to.
struct Judgement {
    ev: Evaluation,
}

/// Where a drag started: the point (CSS and device) and the element classified there.
struct DragSource {
    css: CssPoint,
    device: DevicePoint,
    path: Option<String>,
}

/// What the recorder said when the press was checked: how the button is released if the call
/// cannot go on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    /// A native HTML5 drag (a trusted `dragstart`): released on the source, never `Escape`.
    Html5,
    /// The recorder was read and showed no `dragstart`: a pointer drag, released at the neutral
    /// point (away from the source, so it is not a click on it).
    Pointer,
    /// Not read yet, or not readable: treated like HTML5 (a drop on the source is harmless; a
    /// drop on an unclassified target is not).
    Unknown,
}

/// The two ends of a drag as `drag_press` needs them.
struct DragEnds<'a> {
    source: (&'a Aim, &'a PointInfo, DevicePoint),
    drop: (&'a Aim, &'a PointInfo),
}

/// What the drop end of a drag is, asked with the button down.
enum DropCheck {
    Same,
    Changed,
    /// The call was stopped while asking; the text is what the Mono is told.
    Stopped(String),
}

/// How the press of a drag ended up wrong. The button was already released at the neutral point
/// (see [`DragFail`]) whenever it had been pressed.
enum DragStop {
    /// A command of the sequence failed; `index` is its place in the five commands.
    Failed { failure: SendErr, index: usize },
    /// The text the Mono is told as it is (a Stop, or Ardia could not ask the page).
    Said(String),
    /// A check made before or with the button down did not hold: why (for the audit row).
    Changed(&'static str),
    /// The release was sent (so it is not repeated at the neutral point) but nothing shows how it
    /// ended: the text the Mono is told, as it is.
    Unknown(String),
}

/// A drag that did not complete: why, and the sentence about where the button was released (empty
/// when it had not been pressed).
struct DragFail {
    stop: DragStop,
    released: String,
}

/// A drag that completed.
struct DragDone {
    /// It was a native HTML5 drag (the page got `dragstart`).
    html5: bool,
    /// Only for an HTML5 drag: whether the page recorded a `drop` event (`None`: could not tell).
    dropped: Option<bool>,
}

/// How a command of a drag was answered: acknowledged, or `input_not_delivered` that the caller
/// allows (Ardia says so for the moves and the release of a native drag although the page got them).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Acked,
    NotDelivered,
}

/// Whether a failed command is known not to have run: a refusal (other than
/// `input_not_delivered`, which says the command was sent) or a call that never started.
fn known_not_run(failure: &SendErr) -> bool {
    match failure {
        SendErr::Failure(Failure::Refused { code, .. }) => {
            !adapter::is_not_delivered_code(code.as_deref())
        }
        SendErr::Failure(Failure::BudgetSpent) => true,
        _ => false,
    }
}

/// How the call was decided.
enum Decided {
    Go,
    Asked { card: String, answer: Answer },
}

/// `calibrate` and the verify step talk to the page and Ardia through this.
struct Io<'a> {
    up: &'a ArdiaUpstream,
    id: i64,
}

impl PointerIo for Io<'_> {
    fn probes(&mut self) -> Result<ProbeSet, PointerError> {
        let data = self
            .up
            .eval_gate(self.id, PROBE_SCRIPT)
            .map_err(PointerError::Failed)?;
        parse_probes(&data).map_err(|why| PointerError::Unexpected(why.reason().to_owned()))
    }
    fn resolve(&mut self, p: CssPoint) -> Result<PointInfo, PointerError> {
        let script = point_script(p.x, p.y)?;
        let data = self
            .up
            .eval_gate(self.id, &script)
            .map_err(PointerError::Failed)?;
        parse_point(&data).map_err(|why| PointerError::Unexpected(why.reason().to_owned()))
    }
    fn move_to(&mut self, p: DevicePoint) -> Result<(), PointerError> {
        let cmd = adapter::move_cmd(p)?;
        match self.up.send_cmd(self.id, &cmd) {
            Ok(()) => Ok(()),
            Err(SendErr::Unexpected(e)) => Err(e),
            Err(SendErr::Failure(f)) => Err(PointerError::Failed(self.up.fail(self.id, f))),
        }
    }
    fn hover_path(&mut self) -> Result<Option<String>, PointerError> {
        let data = self
            .up
            .eval_gate(self.id, HOVER_SCRIPT)
            .map_err(PointerError::Failed)?;
        Ok(parse_hover(&data))
    }
}

impl ArdiaUpstream {
    /// Runs one of the gate's own fixed scripts with `eval --isolated`: the closed set of
    /// `scripts::is_pointer_gate_script` (the focus script has its own path). The reply is
    /// page-controlled text and the caller parses it strictly.
    pub(super) fn eval_gate(&self, id: i64, script: &str) -> Result<Value, String> {
        if !is_pointer_gate_script(script) {
            return Err("zptah would not send a script that is not one of its own.".into());
        }
        match self.browse(id, &["eval", "--isolated"], &[script]) {
            Ok(data) => Ok(data),
            Err(Failure::Refused { message, .. }) => Err(format!(
                "zptah could not ask the page ({}), so nothing was clicked.",
                one_line(&clean(&message))
                    .chars()
                    .take(120)
                    .collect::<String>()
            )),
            Err(other) => Err(self.fail(id, other)),
        }
    }

    /// One mouse command. Every reply goes through `parse_ack`: an answer in a form this code does
    /// not know is a failure, not a success.
    fn send_cmd(&self, id: i64, cmd: &Cmd) -> Result<(), SendErr> {
        let data = self
            .browse(id, &cmd.words, &cmd.value_refs())
            .map_err(SendErr::Failure)?;
        adapter::parse_ack(cmd, &data).map_err(SendErr::Unexpected)
    }

    /// [`Self::send_cmd`] during a native HTML5 drag: an `input_not_delivered` failure that
    /// `accept` allows (the `missing` list is checked by the adapter) counts as sent, any other
    /// failure stays one.
    fn send_during_drag(
        &self,
        id: i64,
        cmd: &Cmd,
        accept: impl Fn(&adapter::NotDelivered) -> bool,
    ) -> Result<Sent, SendErr> {
        match self.browse(id, &cmd.words, &cmd.value_refs()) {
            Ok(data) => adapter::parse_ack(cmd, &data)
                .map(|()| Sent::Acked)
                .map_err(SendErr::Unexpected),
            Err(Failure::Refused { code, data, .. })
                if adapter::parse_not_delivered(code.as_deref(), &data)
                    .is_some_and(|nd| accept(&nd)) =>
            {
                Ok(Sent::NotDelivered)
            }
            Err(failure) => Err(SendErr::Failure(failure)),
        }
    }

    /// A command that only moves the pointer: nothing was pressed, so a failure is a plain error.
    fn send_move(&self, id: i64, cmd: &Cmd) -> Result<(), String> {
        match self.send_cmd(id, cmd) {
            Ok(()) => Ok(()),
            Err(SendErr::Unexpected(e)) => Err(format!("Not done: {e}.")),
            Err(SendErr::Failure(failure)) => {
                if failure.code() == Some("unknown_command") {
                    return Err("Not done: this Ardia version does not have the `mouse` command; update Ardia. Nothing was clicked.".into());
                }
                let unreachable = matches!(failure, Failure::Unreachable(_));
                let text = self.act_fail(id, failure);
                if unreachable {
                    // A pointer call is never repeated.
                    self.conv(id, |c| c.lost = false);
                }
                Err(text)
            }
        }
    }

    /// The probe of one point: `Err(String)` when Ardia or the page could not be asked at all,
    /// `Ok(Err(why))` when it answered and the answer says nothing usable.
    fn point_probe(&self, id: i64, p: CssPoint) -> Result<Result<PointInfo, Unresolved>, String> {
        let script = point_script(p.x, p.y).map_err(|e| format!("Not done: {e}."))?;
        let data = self.eval_gate(id, &script)?;
        Ok(parse_point(&data))
    }

    /// Records the size of the viewport as the Mono just saw it (a screenshot or a snapshot), and
    /// that this page was looked at. `Ok(None)`: the size could not be read, so coordinates stay
    /// refused. `Err` only for a Stop.
    pub(super) fn record_view(
        &self,
        id: i64,
        tab: &str,
        url: &str,
    ) -> Result<Option<(f64, f64)>, String> {
        let size = match self.eval_gate(id, PROBE_SCRIPT) {
            Err(text) if text == STOPPED => return Err(text),
            Err(_) => None,
            Ok(data) => parse_probes(&data)
                .ok()
                .map(|p| (p.view.inner_w, p.view.inner_h)),
        };
        self.conv(id, |c| match size {
            Some((width, height)) => {
                c.pointer.looked.insert(
                    tab.to_owned(),
                    Looked {
                        url: url.to_owned(),
                        width,
                        height,
                    },
                );
            }
            None => {
                c.pointer.looked.remove(tab);
            }
        });
        Ok(size)
    }

    /// The `g` refs of a snapshot (spec 7): one fixed script lists the clickable elements the
    /// accessibility tree has no role for; they are numbered `g1..gN`, remembered for this tab and
    /// page, and returned as the snapshot lines. A script that fails or answers in another form
    /// leaves the snapshot as it is, with a note.
    pub(super) fn clickable_section(
        &self,
        id: i64,
        tab: &str,
        url: &str,
        epoch: Option<u64>,
    ) -> Result<String, String> {
        let listed = match self.eval_gate(id, CLICKABLE_SCRIPT) {
            Err(text) if text == STOPPED => return Err(text),
            Err(_) => None,
            Ok(data) => parse_clickable(&data),
        };
        let Some(candidates) = listed else {
            self.conv(id, |c| {
                c.pointer.grefs.remove(tab);
            });
            return Ok("### Notes\n- role-less clickable elements are not listed (the page could not be read)\n".to_owned());
        };
        let (lines, refs) = render_clickable_lines(&candidates, &|label| clean(label));
        let empty = refs.is_empty();
        self.conv(id, |c| {
            c.pointer.grefs.insert(
                tab.to_owned(),
                GRefSet {
                    url: url.to_owned(),
                    epoch,
                    refs,
                },
            );
        });
        Ok(if empty {
            String::new()
        } else {
            format!("### Clickable (no role)\n{lines}")
        })
    }

    /// The calibration of this tab for the view it has now: the cached one while `devicePixelRatio`
    /// and the inner size are what it was measured for, else a new one. Fails closed.
    fn calibration_for(&self, id: i64, tab: &str) -> Result<Calibration, String> {
        let mut io = Io { up: self, id };
        let refuse = |why: &dyn std::fmt::Display| format!("Not done: {why}. Nothing was clicked.");
        let set = io.probes().map_err(|e| refuse(&e))?;
        let cached = self.conv(id, |c| {
            c.pointer.calibration.valid_for(tab, &set.view).cloned()
        });
        if let Some(calibration) = cached {
            return Ok(calibration);
        }
        match calibrate(&mut io) {
            Ok(calibration) => {
                self.conv(id, |c| {
                    c.pointer.calibration.insert(tab, calibration.clone())
                });
                Ok(calibration)
            }
            Err(why) => {
                self.conv(id, |c| c.pointer.calibration.forget(tab));
                Err(refuse(&why))
            }
        }
    }

    // ---- the audit ----

    #[allow(clippy::too_many_arguments)]
    fn point_row(
        &self,
        id: i64,
        call: &Call,
        tool: &str,
        read: &Read,
        ev: Option<&Evaluation>,
        decision: AuditDecision,
        reason: &str,
        approval_id: Option<String>,
        resolved: Option<String>,
        summary: &str,
    ) {
        let row = DecisionAudit {
            ts_ms: crate::time::now_ms(),
            session_id: id,
            tool: tool.to_owned(),
            url: audit_url(&read.url),
            summary: summary.to_owned(),
            tab_id: None,
            tab_owner: Some(if self.is_user_tab(id, &read.tab) {
                "user".to_owned()
            } else {
                self.mono_id.clone()
            }),
            tier: ev.map_or("A", |e| e.tier.letter()).to_owned(),
            categories: ev
                .map(|e| e.categories.iter().map(|c| c.as_str().to_owned()).collect())
                .unwrap_or_default(),
            decision,
            reason: reason.to_owned(),
            approval_id,
            screenshot: None,
            actor: "mono".into(),
            input: None,
            profile: None,
            resolved: None,
            command: None,
            command_class: None,
        }
        .with_command(call.command_word(), "pointer");
        let row = match resolved {
            Some(resolved) => row.with_resolved(resolved),
            None => row,
        };
        self.write_row(row);
    }

    // ---- the tools ----

    /// `browser_mouse`, `browser_drag`, and `browser_click` / `browser_hover` with a `g` ref, a
    /// point, `double` or `button`.
    pub(super) fn pointer_tool(&self, id: i64, name: &str, args: &Value) -> Result<String, String> {
        let act = self.act_allowed(id, name)?;
        let call = parse_call(name, args)?;
        self.not_stopped(id)?;
        self.ready(id)?;
        let tab = self.bound_tab(id)?;
        if self.conv(id, |c| c.halted.contains(&tab)) {
            return Err("This tab was stopped for the rest of the turn because it reached a page this Mono may not use. Do not go back to it.".into());
        }
        self.hold(id)?;
        // Everything the decision is made from is read from this tab.
        self.ensure_on(id, &tab)?;
        self.run_pointer(id, &act, name, args, &call, &tab)
    }

    /// Refuses at `read` with one audit row.
    fn point_refusal(&self, id: i64, ctx: &Ctx<'_>, why: &str, text: impl Into<String>) -> String {
        self.refuse(
            id,
            ctx.plan,
            ctx.read,
            AuditDecision::Blocked,
            why,
            text.into(),
        )
    }

    fn run_pointer(
        &self,
        id: i64,
        act: &ActConfig,
        name: &str,
        args: &Value,
        call: &Call,
        tab: &str,
    ) -> Result<String, String> {
        let summary = call.summary();
        let plan = Plan {
            tool: name.to_owned(),
            op: Op::Hover,
            args: args.clone(),
            ref_: None,
            cmd: Vec::new(),
            values: Vec::new(),
            typed: None,
            key: None,
            paths: Vec::new(),
            summary: summary.clone(),
            uncheck: false,
            newline: false,
            vault_origin: None,
            emailed: None,
        };
        // The tab URL and title, the origin rules for the page the action happens on.
        let read = self.fresh_read_rows(id, tab, &plan, true)?;
        self.popup_blank(id, tab, &read.url)?;
        let ctx_plan = &plan;
        // The blind-click guard (spec 6.4): the Mono must have looked at this very page.
        let looked = self
            .conv(id, |c| c.pointer.looked.get(tab).cloned())
            .filter(|l| l.url == read.url);
        let Some(looked) = looked else {
            return Err(self.refuse(
                id,
                ctx_plan,
                &read,
                AuditDecision::Blocked,
                "no screenshot or snapshot of this page since it loaded",
                LOOK_FIRST.to_owned(),
            ));
        };
        let ctx = Ctx {
            tab,
            plan: ctx_plan,
            read: &read,
            view: ViewState {
                dpr: 1.0,
                vv_scale: 1.0,
                vv_offset_left: 0.0,
                vv_offset_top: 0.0,
                inner_w: looked.width,
                inner_h: looked.height,
            },
            size: (looked.width, looked.height),
        };

        // Where each end is, in CSS pixels, before anything is sent.
        let mut points: Vec<(CssPoint, Option<GRef>)> = Vec::new();
        for target in call.ends() {
            points.push(self.locate(id, &ctx, target)?);
        }
        let calibration = self.calibration_for(id, tab).map_err(|text| {
            self.point_refusal(id, &ctx, "the pointer could not be calibrated", text)
        })?;

        // 1. Resolve and classify every end.
        let mut aims: Vec<Aim> = Vec::new();
        for ((css, g), target) in points.iter().zip(call.ends()) {
            aims.push(self.aim_at(id, &ctx, *css, g.as_ref(), target)?);
        }

        // 2. Judge every end like the element it is, or ask as a blind pointer.
        let roles: Vec<EndRole> = match call {
            Call::One { gesture, .. } => vec![EndRole::Only(*gesture)],
            Call::Drag { .. } => vec![EndRole::Source, EndRole::Drop],
        };
        let gesture = match call {
            Call::One { gesture, .. } => *gesture,
            Call::Drag { .. } => Gesture::Click,
        };
        let mut ev: Option<Evaluation> = None;
        for (aim, role) in aims.iter().zip(&roles) {
            let judged = self.judge_end(id, act, &ctx, name, args, aim, *role, call, &aims)?;
            ev = Some(match ev {
                Some(first) => combine(first, judged.ev),
                None => judged.ev,
            });
        }
        let mut ev = ev.ok_or("There was nothing to judge.")?;
        // A drop into a file input or a drop zone is an upload: no grant covers it (the tier is
        // the always-ask one), so it asks at Act; at Full auto the level answers it as for
        // `browser_upload` (`BrowserLevel::answers_itself`).
        if ev.tier == Tier::Always && !matches!(ev.decision, Decision::Deny(_)) {
            ev.decision = Decision::Ask(ev.categories.iter().copied().collect());
        }
        let resolved_line = aims
            .iter()
            .map(resolved_text)
            .collect::<Vec<_>>()
            .join(" -> ");

        // 3. Ask when the classifier says so.
        let decided =
            match self.decide_pointer(id, act, &ctx, name, args, &ev, call, &aims, gesture)? {
                Decided::Go => (None, AuditDecision::Auto),
                Decided::Asked { card, answer } => {
                    self.hold(id)?;
                    self.after_pointer_card(id, act, &ctx, &ev, &card)?;
                    let granted = self
                        .with_trust(id, |state, _| state.commit(&ev, answer))
                        .unwrap_or_default();
                    let how = AuditDecision::for_answer(answer, !granted.is_empty());
                    (Some(card).filter(|c| !c.is_empty()), how)
                }
            };
        let (approval_id, decision) = decided;

        // 4. After the card: resolve again, the same element or nothing is sent.
        let mut second: Vec<PointInfo> = Vec::new();
        for aim in &aims {
            let again = match self.point_probe(id, aim.css)? {
                Ok(again) if same_identity(&aim.info, &again) => again,
                _ => {
                    return Err(self.changed(
                        id,
                        call,
                        &ctx,
                        &ev,
                        decision,
                        &approval_id,
                        &resolved_line,
                        "the element changed while the user was asked, nothing was sent",
                    ))
                }
            };
            second.push(again);
        }
        if self.url_now(id)? != read.url {
            return Err(self.changed(
                id,
                call,
                &ctx,
                &ev,
                decision,
                &approval_id,
                &resolved_line,
                "the page changed while the user was asked, nothing was sent",
            ));
        }

        // A grant that allowed the step must still be there (the user may have ended it since),
        // unless the site is trusted.
        if let Decision::AllowByGrant(granted) = &ev.decision {
            let covered = self
                .with_trust(id, |state, _| state.grants().covered(&ev.site))
                .unwrap_or_default();
            if !granted.iter().all(|c| covered.contains(c)) && !self.trust_allows(&read.url, &ev) {
                self.changed(
                    id,
                    call,
                    &ctx,
                    &ev,
                    AuditDecision::Blocked,
                    &approval_id,
                    &resolved_line,
                    "the grant ended before the step, nothing was sent",
                );
                return Err(GRANT_ENDED.to_owned());
            }
        }

        // 5. Move alone, then verify. A drag verifies the target first, then the source, so the
        // press lands where the source was verified.
        let order: Vec<usize> = match call {
            Call::One { .. } => vec![0],
            Call::Drag { .. } => vec![1, 0],
        };
        for i in order {
            let aim = &aims[i];
            let device = calibration.map.apply(aim.css);
            let cmd = adapter::move_cmd(device).map_err(|e| format!("Not done: {e}."))?;
            self.send_move(id, &cmd)?;
            let third =
                match self.point_probe(id, aim.css)? {
                    Ok(third) => third,
                    Err(_) => return Err(self.changed(
                        id,
                        call,
                        &ctx,
                        &ev,
                        decision,
                        &approval_id,
                        &resolved_line,
                        "the page could not be read after the pointer moved, nothing was pressed",
                    )),
                };
            let hover = {
                let data = self.eval_gate(id, HOVER_SCRIPT)?;
                parse_hover(&data)
            };
            if verify_after_move(&second[i], &third, hover.as_deref()).is_err() {
                return Err(self.changed(
                    id,
                    call,
                    &ctx,
                    &ev,
                    decision,
                    &approval_id,
                    &resolved_line,
                    "the element under the pointer is not the one that was classified, nothing was pressed",
                ));
            }
        }

        // 6. The press.
        let device: Vec<DevicePoint> = aims.iter().map(|a| calibration.map.apply(a.css)).collect();
        let cmds: Vec<Cmd> = match call {
            Call::One {
                gesture: Gesture::Click,
                ..
            } => adapter::click_cmds(Button::Left),
            Call::One {
                gesture: Gesture::Right,
                ..
            } => adapter::click_cmds(Button::Right),
            Call::One {
                gesture: Gesture::Double,
                ..
            } => adapter::double_click_cmds(device[0]).map_err(|e| format!("Not done: {e}."))?,
            // A hover only moves, and the move was done and verified above.
            Call::One { .. } => Vec::new(),
            Call::Drag { .. } => adapter::drag_cmds(device[0], device[1])
                .map_err(|e| format!("Not done: {e}."))?
                .into_iter()
                .collect(),
        };
        let mut watch = self.watch_before(id, tab, popups::act_risk(&read.url, &ev));
        if let Some(text) = self.gone_before_act(id, tab, Some(&watch)) {
            self.point_row(
                id,
                call,
                name,
                &read,
                Some(&ev),
                decision,
                &format!("{}; the popup closed first, nothing was pressed", ev.reason),
                approval_id,
                Some(resolved_line),
                &summary,
            );
            return Err(text);
        }
        watch.wait = matches!(
            call,
            Call::One {
                gesture: Gesture::Click | Gesture::Double,
                ..
            }
        );
        // A hover sends no form.
        if !matches!(
            call,
            Call::One {
                gesture: Gesture::Move,
                ..
            }
        ) {
            self.note_unread_form(id, &read.url, &read.title);
        }
        let mut drag_done: Option<DragDone> = None;
        let effects = if let Call::Drag { .. } = call {
            match self.drag_press(
                id,
                &cmds,
                DragEnds {
                    source: (&aims[0], &second[0], device[0]),
                    drop: (&aims[1], &second[1]),
                },
                &calibration,
            ) {
                Ok(done) => {
                    drag_done = Some(done);
                    self.watch_after(id, tab, watch)
                }
                Err(DragFail { stop, released }) => {
                    let effects = self.watch_after(id, tab, watch);
                    // Never pressed: whatever opens now is not the Mono's doing.
                    if released.is_empty() && !matches!(stop, DragStop::Unknown(_)) {
                        self.act_did_not_run(id, tab);
                    }
                    let told = |text: String| match effects.lines() {
                        lines if lines.is_empty() => text,
                        lines => format!("{text}\n{lines}"),
                    };
                    let joined = |text: String| {
                        if released.is_empty() {
                            text
                        } else {
                            format!("{text}. {released}")
                        }
                    };
                    return Err(match stop {
                        DragStop::Unknown(text) => {
                            self.point_row(
                                id,
                                call,
                                &ctx.plan.tool,
                                ctx.read,
                                Some(&ev),
                                decision,
                                &format!("{}; the outcome is unknown", ev.reason),
                                approval_id.clone(),
                                Some(resolved_line.clone()),
                                &ctx.plan.summary,
                            );
                            told(text)
                        }
                        DragStop::Said(text) => told(if released.is_empty() {
                            text
                        } else {
                            format!("{text} {released}")
                        }),
                        DragStop::Changed(why) => told(joined(self.changed(
                            id,
                            call,
                            &ctx,
                            &ev,
                            decision,
                            &approval_id,
                            &resolved_line,
                            why,
                        ))),
                        DragStop::Failed { failure, index } => self.after_failed_command(
                            id,
                            call,
                            &ctx,
                            &ev,
                            decision,
                            &approval_id,
                            &resolved_line,
                            failure,
                            index,
                            &format!("{}{released}", effects.lines()),
                        ),
                    });
                }
            }
        } else {
            let mut pressed = false;
            let mut ran = false;
            for (n, cmd) in cmds.iter().enumerate() {
                let word = cmd.words.get(1).copied();
                if let Err(failure) = self.send_cmd(id, cmd) {
                    // A `down` that was killed or lost may have pressed the button: the outcome is
                    // unknown, so the release sequence runs as if it had (only a refusal, or a
                    // call that never started, is known not to have pressed).
                    let down_unknown = word == Some(adapter::DOWN) && !known_not_run(&failure);
                    let released = if pressed || down_unknown {
                        self.release_at_neutral(id, &calibration)
                    } else {
                        String::new()
                    };
                    let effects = self.watch_after(id, tab, watch);
                    if !ran && !down_unknown {
                        self.act_did_not_run(id, tab);
                    }
                    return Err(self.after_failed_command(
                        id,
                        call,
                        &ctx,
                        &ev,
                        decision,
                        &approval_id,
                        &resolved_line,
                        failure,
                        n,
                        &format!("{}{released}", effects.lines()),
                    ));
                }
                match word {
                    Some(adapter::DOWN) => {
                        pressed = true;
                        ran = true;
                    }
                    Some(adapter::UP) => pressed = false,
                    _ => {}
                }
            }
            self.watch_after(id, tab, watch)
        };

        // 7. Where the tab is now, as after every act. A popup the press closed has no page left.
        let popup_closed = || {
            let done = format!("- Ran {name}: {resolved_line}.\n{}", effects.lines());
            let reply = self.popup_closed_reply(id, tab, name, &done)?;
            self.point_row(
                id,
                call,
                name,
                &read,
                Some(&ev),
                decision,
                &ev.reason,
                approval_id.clone(),
                Some(resolved_line.clone()),
                &format!("{summary}; the popup it ran in closed"),
            );
            Some(reply)
        };
        if effects.tab_closed {
            if let Some(reply) = popup_closed() {
                return reply;
            }
        }
        let after = match self.url_now(id) {
            Ok(url) if !url.is_empty() => url,
            Ok(_) => match self.settle(id, tab, "", false) {
                Ok(Some(url)) => url,
                Ok(None) => {
                    return Err(self.not_loaded(
                        id,
                        name,
                        Some("the address never committed"),
                        None,
                    ))
                }
                Err(_) => {
                    return popup_closed()
                        .unwrap_or_else(|| Err(self.halt_unknown(id, tab, &read.url, name)))
                }
            },
            Err(_) => {
                return popup_closed()
                    .unwrap_or_else(|| Err(self.halt_unknown(id, tab, &read.url, name)))
            }
        };
        let navigated = after != read.url;
        let mut row_summary = format!("{summary}; url after {}", audit_url(&after));
        row_summary.push_str(&effects.summary());
        self.point_row(
            id,
            call,
            name,
            &read,
            Some(&ev),
            decision,
            &ev.reason,
            approval_id,
            Some(resolved_line.clone()),
            &row_summary,
        );
        self.conv(id, |c| {
            if navigated {
                c.seen.insert(
                    tab.to_owned(),
                    fresh::SeenRefs {
                        url: after.clone(),
                        epoch: None,
                        refs: HashMap::new(),
                    },
                );
                c.pointer.forget_page(tab);
            }
        });
        // The tab must not be left on a page this Mono may not use (page scripts can navigate).
        self.after_to(id, tab, &after, name, None)?;

        let mut body = String::from("### Result\n");
        let done = match call {
            Call::One { gesture, .. } => match gesture {
                Gesture::Move => "Moved the pointer",
                Gesture::Click => "Clicked",
                Gesture::Double => "Double-clicked",
                Gesture::Right => "Right-clicked",
            },
            Call::Drag { .. } => "Dragged",
        };
        body.push_str(&format!("- {done}: {resolved_line}.\n"));
        if let Some(DragDone {
            html5: true,
            dropped,
        }) = &drag_done
        {
            body.push_str(match dropped {
                Some(true) => "- The page received the drop.\n",
                Some(false) => {
                    "- The page did not report a drop (it may have refused it): look at the page.\n"
                }
                None => {
                    "- zptah could not confirm that the page received the drop: look at the page.\n"
                }
            });
        }
        if navigated {
            body.push_str("- The page changed: the refs of the old page no longer work.\n");
        }
        body.push_str(&effects.lines());
        body.push_str("Take a browser_snapshot to see the page now.\n");
        Ok(format!("{}{}", header(&after, ""), clean(&body)))
    }

    /// A nothing-was-pressed failure after the page or the element changed: one audit row, and
    /// the sentence every changed element gets.
    #[allow(clippy::too_many_arguments)]
    fn changed(
        &self,
        id: i64,
        call: &Call,
        ctx: &Ctx<'_>,
        ev: &Evaluation,
        decision: AuditDecision,
        approval_id: &Option<String>,
        resolved: &str,
        why: &str,
    ) -> String {
        self.point_row(
            id,
            call,
            &ctx.plan.tool,
            ctx.read,
            Some(ev),
            decision,
            &format!("{}; {why}", ev.reason),
            approval_id.clone(),
            Some(resolved.to_owned()),
            &ctx.plan.summary,
        );
        CHANGED.to_owned()
    }

    /// A command of the press failed: what the Mono is told, and one audit row. Never repeated.
    #[allow(clippy::too_many_arguments)]
    fn after_failed_command(
        &self,
        id: i64,
        call: &Call,
        ctx: &Ctx<'_>,
        ev: &Evaluation,
        decision: AuditDecision,
        approval_id: &Option<String>,
        resolved: &str,
        failure: SendErr,
        index: usize,
        cleanup: &str,
    ) -> String {
        let (stopped, not_started, refused_first, unreachable) = match &failure {
            SendErr::Failure(Failure::Cancelled) => (true, false, false, false),
            SendErr::Failure(Failure::BudgetSpent) => (false, index == 0, false, false),
            SendErr::Failure(Failure::Unreachable(_)) => (false, false, false, true),
            // `input_not_delivered` says the command was sent: it may have happened.
            SendErr::Failure(Failure::Refused { code, .. })
                if adapter::is_not_delivered_code(code.as_deref()) =>
            {
                (false, false, false, false)
            }
            SendErr::Failure(Failure::Refused { .. }) | SendErr::Unexpected(_) => {
                (false, false, index == 0, false)
            }
            SendErr::Failure(_) => (false, false, false, false),
        };
        let maybe_done = matches!(
            &failure,
            SendErr::Failure(Failure::Refused { code, .. })
                if adapter::is_not_delivered_code(code.as_deref())
        );
        let refused_text = match &failure {
            SendErr::Failure(Failure::Refused { code, message, .. }) if refused_first => {
                if code.as_deref() == Some("unknown_command") {
                    Some("Not done: this Ardia version does not have the `mouse` command; update Ardia. Nothing was clicked.".to_owned())
                } else {
                    Some(format!("Not done: {}", clean(message)))
                }
            }
            SendErr::Unexpected(e) if refused_first => Some(format!("Not done: {e}.")),
            _ => None,
        };
        if let SendErr::Failure(f) = failure {
            let _ = self.fail(id, f);
        }
        if unreachable {
            // `fail` marked the call for a repeat; a pointer call is never repeated.
            self.conv(id, |c| c.lost = false);
        }
        let reason = if not_started {
            format!("{}; not started: the call's time ran out", ev.reason)
        } else if refused_text.is_some() {
            format!("{}; the command did not run", ev.reason)
        } else {
            format!("{}; the outcome is unknown", ev.reason)
        };
        self.point_row(
            id,
            call,
            &ctx.plan.tool,
            ctx.read,
            Some(ev),
            decision,
            &reason,
            approval_id.clone(),
            Some(resolved.to_owned()),
            &ctx.plan.summary,
        );
        if let Some(text) = refused_text {
            text
        } else if not_started {
            format!("This action was NOT started: the time for this call ran out first, so nothing changed. Try it again. If it keeps happening, quit and reopen Ardia.\n{cleanup}")
        } else if maybe_done {
            format!("The result of this action is unknown: Ardia sent the command, but the page reported receiving none of its events, so it may or may not have happened. It was NOT repeated. Look at the page (browser_snapshot) before trying again.\n{cleanup}")
        } else if stopped {
            format!("{STOPPED} The last action may or may not have run: look at the page before trying anything again.\n{cleanup}")
        } else {
            format!("The result of this action is unknown: Ardia stopped answering after the command was sent, so it may or may not have run. It was NOT repeated. Look at the page (browser_snapshot) before trying again.\n{cleanup}")
        }
    }

    /// Asks about the drop end of a drag with the button down: still the classified element?
    fn drop_check(&self, id: i64, aim: &Aim, second: &PointInfo) -> DropCheck {
        let third = match self.point_probe(id, aim.css) {
            Ok(Ok(third)) => third,
            Ok(Err(_)) => return DropCheck::Changed,
            Err(text) if text == STOPPED => return DropCheck::Stopped(text),
            Err(_) => return DropCheck::Changed,
        };
        let hover = match self.eval_gate(id, HOVER_SCRIPT) {
            Ok(data) => parse_hover(&data),
            Err(text) if text == STOPPED => return DropCheck::Stopped(text),
            Err(_) => return DropCheck::Changed,
        };
        if verify_after_move(second, &third, hover.as_deref()).is_ok() {
            DropCheck::Same
        } else {
            DropCheck::Changed
        }
    }

    /// The button was pressed and the call cannot go on (a Stop, Ardia gone, a check that failed):
    /// `Escape`, a move to a neutral probe point and the release there (aimed away from the source;
    /// if the move fails the button is released wherever the pointer is)
    /// (spec section 15). `Escape` is not a reliable cancel of an HTML5 drag (measured on Ardia
    /// 0.7.0) and Ardia answers it with `input_not_delivered`, so no reply stops the sequence, and
    /// the release may drop at the neutral point. Sent even after a Stop, so it does not use the
    /// call's cancel. Returns the sentence that tells the Mono where the button was released.
    fn release_at_neutral(&self, id: i64, calibration: &Calibration) -> String {
        let _cleanup = budget::cleanup();
        let Ok(cmds) = adapter::cancel_drag_cmds(calibration.neutral) else {
            return String::new();
        };
        for cmd in &cmds {
            let _ = self.controller.cli().browse_cancellable(
                &self.session(id),
                &cmd.words,
                &cmd.value_refs(),
                BROWSE_TIMEOUT,
                None,
            );
        }
        let at = calibration.map.invert(calibration.neutral);
        format!(
            "The mouse button was released at ({}, {}), away from the source; if something was being dragged it may have been dropped there. Look at the page (browser_snapshot) before trying again.",
            number_text(at.x.round()),
            number_text(at.y.round())
        )
    }

    /// The button is down in a native HTML5 drag, or in one whose kind could not be read, and the
    /// call cannot go on: NO `Escape` (measured on Ardia 0.7.0: after it the page gets no more
    /// drag events, so the drop lands where the pointer was), the pointer moved back to the source
    /// point twice and the button released there (measured: 8 of 8 drops landed on the source
    /// itself). Then the recorder is read: the sentence says whether the page saw the drop back on
    /// the source, and otherwise that the outcome is unknown. Sent even after a Stop.
    fn release_at_source(&self, id: i64, source: &DragSource, baseline: u64) -> String {
        let _cleanup = budget::cleanup();
        let Ok(cmds) = adapter::release_at_source_cmds(source.device) else {
            return String::new();
        };
        for cmd in &cmds {
            let _ = self.controller.cli().browse_cancellable(
                &self.session(id),
                &cmd.words,
                &cmd.value_refs(),
                BROWSE_TIMEOUT,
                None,
            );
        }
        let events = self
            .controller
            .cli()
            .browse_cancellable(
                &self.session(id),
                &["eval", "--isolated"],
                &[DRAG_EVENTS_SCRIPT],
                BROWSE_TIMEOUT,
                None,
            )
            .ok()
            .and_then(|data| parse_drag_events(&data));
        let (x, y) = (
            number_text(source.css.x.round()),
            number_text(source.css.y.round()),
        );
        let on_source = match (&events, &source.path) {
            (Some(events), Some(path)) => released_on_source(events, baseline, path, source.css),
            _ => false,
        };
        if on_source {
            format!("The mouse button was released on the source, where it started ({x}, {y}); the page saw the drop back on the source. Look at the page (browser_snapshot) before trying again.")
        } else {
            format!("The mouse button was released at the source point ({x}, {y}), but zptah cannot tell where the page dropped the item, so the outcome is unknown. Look at the page (browser_snapshot) before trying again.")
        }
    }

    /// The events the page recorded, read with the button down.
    fn drag_events(&self, id: i64) -> Result<Vec<DragEvent>, DragStop> {
        match self.eval_gate(id, DRAG_EVENTS_SCRIPT) {
            Ok(data) => parse_drag_events(&data).ok_or(DragStop::Changed(
                "the drag events of the page could not be read",
            )),
            Err(text) if text == STOPPED => Err(DragStop::Said(text)),
            Err(_) => Err(DragStop::Changed(
                "the page could not be asked while the button was down",
            )),
        }
    }

    /// The press of a drag: install the event recorder, move to the source, press, move, move to
    /// the drop point, release. Five commands `cmds`. A native HTML5 drag (the page got a trusted
    /// `dragstart`) is checked with the recorded events, since `:hover` stays on `html` during it
    /// and Ardia answers its moves and its release with `input_not_delivered`; any other drag
    /// keeps the `:hover` check. Fail closed: whenever the button is down and a check or command
    /// fails, the call fails after a release that depends on what the recorder said: on the
    /// source for an HTML5 drag or when the recorder could not be read (never `Escape`, never a
    /// neutral point: a drop there lands on an unclassified target), at the neutral point only
    /// for a drag the recorder showed to be a pointer drag.
    fn drag_press(
        &self,
        id: i64,
        cmds: &[Cmd],
        ends: DragEnds<'_>,
        calibration: &Calibration,
    ) -> Result<DragDone, DragFail> {
        let (drop_aim, drop_second) = ends.drop;
        let (src_aim, src_second, src_device) = ends.source;
        let source = DragSource {
            css: src_aim.css,
            device: src_device,
            path: src_second.top.as_ref().map(|t| t.path.clone()),
        };
        let mode = std::cell::Cell::new(DragMode::Unknown);
        let plain = |stop: DragStop| DragFail {
            stop,
            released: String::new(),
        };
        // The recorder goes in before anything is pressed: no reply, no drag.
        let baseline = match self.eval_gate(id, DRAG_RECORDER_SCRIPT) {
            Ok(data) => parse_drag_baseline(&data).ok_or_else(|| {
                plain(DragStop::Changed(
                    "the page could not record drag events, nothing was pressed",
                ))
            })?,
            Err(text) => return Err(plain(DragStop::Said(text))),
        };
        let [to_source, down, first_move, to_drop, up] = cmds else {
            return Err(plain(DragStop::Changed("the drag had no commands")));
        };
        self.send_cmd(id, to_source)
            .map_err(|failure| plain(DragStop::Failed { failure, index: 0 }))?;
        if let Err(failure) = self.send_cmd(id, down) {
            // A `down` that was killed or lost may have pressed the button.
            let unknown = !known_not_run(&failure);
            return Err(DragFail {
                stop: DragStop::Failed { failure, index: 1 },
                released: if unknown {
                    self.release_at_source(id, &source, baseline)
                } else {
                    String::new()
                },
            });
        }
        // From here the button is down: every failure releases it.
        let stop = |stop: DragStop| DragFail {
            stop,
            released: match mode.get() {
                DragMode::Pointer => self.release_at_neutral(id, calibration),
                DragMode::Html5 | DragMode::Unknown => {
                    self.release_at_source(id, &source, baseline)
                }
            },
        };
        let first = self
            .send_during_drag(id, first_move, |nd| nd.is_mouse_move())
            .map_err(|failure| stop(DragStop::Failed { failure, index: 2 }))?;
        let events = self.drag_events(id).map_err(stop)?;
        let html5 = drag_started(&events, baseline);
        mode.set(if html5 {
            DragMode::Html5
        } else {
            DragMode::Pointer
        });
        if first == Sent::NotDelivered && !html5 {
            return Err(stop(DragStop::Changed(
                "Ardia did not deliver the mouse move and no drag started",
            )));
        }
        if !html5 {
            self.send_cmd(id, to_drop)
                .map_err(|failure| stop(DragStop::Failed { failure, index: 3 }))?;
            match self.drop_check(id, drop_aim, drop_second) {
                DropCheck::Same => {}
                DropCheck::Stopped(text) => return Err(stop(DragStop::Said(text))),
                DropCheck::Changed => {
                    return Err(stop(DragStop::Changed(
                        "the element under the drop point is not the one that was classified, the button was released away from it",
                    )))
                }
            }
            self.send_cmd(id, up)
                .map_err(|failure| stop(DragStop::Failed { failure, index: 4 }))?;
            return Ok(DragDone {
                html5: false,
                dropped: None,
            });
        }
        // A native drag: the same point twice (the first move can give `dragenter` and the page's
        // `dragover` can lag one move), then the newest event must be the classified element at
        // exactly that point.
        for _ in 0..2 {
            self.send_during_drag(id, to_drop, |nd| nd.is_mouse_move())
                .map_err(|failure| stop(DragStop::Failed { failure, index: 3 }))?;
        }
        let events = self.drag_events(id).map_err(stop)?;
        let confirmed = drop_second
            .top
            .as_ref()
            .is_some_and(|top| drop_confirmed(&events, baseline, &top.path, drop_aim.css));
        if !confirmed {
            return Err(stop(DragStop::Changed(
                "the drag events of the page do not show the element that was classified under the drop point, the button was released away from it",
            )));
        }
        let sent = self
            .send_during_drag(id, up, |nd| nd.is_mouse_up())
            .map_err(|failure| stop(DragStop::Failed { failure, index: 4 }))?;
        let after = self.drag_events(id);
        if sent == Sent::NotDelivered && !after.as_ref().is_ok_and(|ev| drag_ended(ev, baseline)) {
            // The button was already released at the drop point: no second release.
            let why = if after.is_ok() {
                "the page recorded no drop or end of the drag"
            } else {
                "the drag events of the page could not be read"
            };
            return Err(plain(DragStop::Unknown(format!(
                "The result of this drag is unknown: the mouse button was released at the drop point ({}, {}), but Ardia did not deliver the release and {why}, so zptah cannot tell whether the drop happened. It was NOT repeated. Look at the page (browser_snapshot) before trying again.",
                number_text(drop_aim.css.x.round()),
                number_text(drop_aim.css.y.round())
            ))));
        }
        Ok(DragDone {
            html5: true,
            dropped: after.ok().map(|ev| drag_dropped(&ev, baseline)),
        })
    }

    // ---- where a target is ----

    /// The CSS point of a target, checked against the viewport the Mono saw. A `g` ref is the
    /// centre of its candidate (and the candidate must be from this page); an `eN` ref is the
    /// centre of its box (and must be from the last snapshot).
    fn locate(
        &self,
        id: i64,
        ctx: &Ctx<'_>,
        target: &Target,
    ) -> Result<(CssPoint, Option<GRef>), String> {
        let point = match target {
            Target::Point(x, y) => (CssPoint { x: *x, y: *y }, None),
            Target::G(name) => {
                let set = self
                    .conv(id, |c| c.pointer.grefs.get(ctx.tab).cloned())
                    .filter(|s| s.url == ctx.read.url);
                let Some(set) = set else {
                    return Err(self.point_refusal(
                        id,
                        ctx,
                        "the g refs are from another page",
                        CHANGED,
                    ));
                };
                let Some(g) = set.refs.iter().find(|g| &g.name == name).cloned() else {
                    return Err(self.point_refusal(
                        id,
                        ctx,
                        "the g ref was not in the last snapshot",
                        format!("{NEVER_SEEN} (`{name}`)"),
                    ));
                };
                (g.centre, Some(g))
            }
            Target::Ref(r) => (self.ref_centre(id, ctx, r)?, None),
        };
        match css_point(point.0.x, point.0.y, &ctx.view) {
            Ok(css) => Ok((css, point.1)),
            Err(PointerError::OutsideViewport) => Err(self.point_refusal(
                id,
                ctx,
                "the point is outside the viewport",
                format!(
                    "That point is outside the visible page (the viewport is {} x {} CSS px): scroll to it first, then take a new browser_snapshot. Nothing was done.",
                    number_text(ctx.size.0),
                    number_text(ctx.size.1)
                ),
            )),
            Err(e) => Err(self.point_refusal(id, ctx, "not a usable coordinate", format!("Not done: {e}."))),
        }
    }

    fn ref_centre(&self, id: i64, ctx: &Ctx<'_>, r: &str) -> Result<CssPoint, String> {
        let seen = self
            .conv(id, |c| c.seen.get(ctx.tab).cloned())
            .unwrap_or_default();
        if !seen.refs.contains_key(r) {
            return Err(self.point_refusal(id, ctx, "the ref was never in a snapshot", NEVER_SEEN));
        }
        if seen.url != ctx.read.url {
            return Err(self.point_refusal(
                id,
                ctx,
                "the tab URL changed since the snapshot",
                CHANGED,
            ));
        }
        let cmd = adapter::get_box_cmd(r);
        let data = self
            .browse(id, &cmd.words, &cmd.value_refs())
            .map_err(|f| self.act_fail(id, f))?;
        match adapter::parse_box(&data) {
            Ok(rect) => Ok(rect.centre()),
            Err(e) => Err(self.point_refusal(
                id,
                ctx,
                "the box of the ref could not be read",
                format!("Not done: zptah could not find where {r} is ({e}). Use browser_click without `double` and `button`, or coordinates."),
            )),
        }
    }

    /// Asks the page about one point and classifies the answer. The reasons that are not a card
    /// (nothing there, outside the viewport, an `eN` or `g` ref that is not what the snapshot
    /// showed) refuse here.
    fn aim_at(
        &self,
        id: i64,
        ctx: &Ctx<'_>,
        css: CssPoint,
        g: Option<&GRef>,
        target: &Target,
    ) -> Result<Aim, String> {
        let info = match self.point_probe(id, css)? {
            Ok(info) => info,
            Err(why) => {
                return Err(self.point_refusal(
                    id,
                    ctx,
                    why.reason(),
                    format!(
                        "Not done: zptah could not read what is at that point ({}), so nothing was clicked.",
                        why.reason()
                    ),
                ))
            }
        };
        let res = classify_resolution(&info, Some(ctx.size));
        if matches!(res, Err(Unresolved::OutsideViewport)) {
            return Err(self.point_refusal(
                id,
                ctx,
                "the point is outside the viewport",
                "That point is outside the visible page: scroll to it first. Nothing was done.",
            ));
        }
        // A `g` ref is only a handle: the element must still be exactly what the snapshot listed.
        if let Some(g) = g {
            if !info.chain.iter().any(|p| p == &g.path) {
                return Err(self.point_refusal(
                    id,
                    ctx,
                    "the g ref no longer matches an element at its centre",
                    CHANGED,
                ));
            }
        }
        if let (Target::Ref(r), Ok(resolved)) = (target, &res) {
            let wanted = self
                .conv(id, |c| {
                    c.seen.get(ctx.tab).and_then(|s| s.refs.get(r).cloned())
                })
                .map(|(_, name)| name)
                .unwrap_or_default();
            let words = |s: &str| one_line(&clean(s)).to_lowercase();
            if words(&resolved.effective().shown_name()) != words(&wanted) {
                return Err(self.point_refusal(
                    id,
                    ctx,
                    "the element at the centre of the ref is not the one the snapshot showed",
                    CHANGED,
                ));
            }
        }
        Ok(Aim { css, info, res })
    }

    // ---- judging ----

    /// The evaluation of a point that cannot be told: the classifier asks for it as
    /// [`Category::BlindPointer`], at every level.
    fn blind_eval(
        &self,
        id: i64,
        tool: &str,
        args: &Value,
        page: &str,
        extra: &[Category],
        in_frame: bool,
    ) -> Result<Evaluation, String> {
        let args = args_with(args, extra);
        let legacy = classifier_name(tool);
        self.with_trust(id, |state, cfg| {
            let mut action = TrustAction::new(legacy, &args, page);
            action.ext.insert(Category::BlindPointer);
            // What is in a frame or a shadow root may lead anywhere (a payment form of another
            // site): as for Enter with the focus in one.
            action.destination_unknown = in_frame;
            state.evaluate(
                &TrustConfig {
                    level: self.level_now(cfg),
                    rules: &cfg.rules,
                },
                &action,
            )
        })
        .ok_or_else(|| "This browser has no act settings loaded.".to_owned())
    }

    /// The read a click on a point is judged on: the inputs of the classifier as an `eN` ref
    /// gives them, built from what the point script reported.
    fn point_read(&self, id: i64, ctx: &Ctx<'_>, res: &Resolved) -> Result<Read, String> {
        let el = res.effective();
        let role = role_of(el);
        let name = el.shown_name();
        let ty = el.input_type.as_deref().map(str::to_lowercase);
        let button_submit =
            el.tag == "BUTTON" && !matches!(ty.as_deref(), Some("button" | "reset"));
        let input_submit = el.tag == "INPUT" && matches!(ty.as_deref(), Some("submit" | "image"));
        let submit_like = role != "link" && el.form.is_some() && (button_submit || input_submit);
        let mut read = Read {
            tab: ctx.tab.to_owned(),
            url: ctx.read.url.clone(),
            title: ctx.read.title.clone(),
            ref_: Some(PT_REF.to_owned()),
            role,
            name: name.clone(),
            attrs: Attrs {
                input_type: ty,
                autocomplete: el.autocomplete.clone(),
                href: el.href.clone(),
                target: el.target.clone(),
                field_name: el.name.clone(),
                ..Attrs::default()
            },
            ..Read::default()
        };
        if submit_like {
            // As for a ref click: the page's form, and where this one sends its data.
            let mut form = self.form_now(id)?;
            form.submits.push((PT_REF.to_owned(), name));
            read.form_cut = form.more;
            read.form = form;
            read.submit_like = true;
            read.actions = FormActions {
                per_form: vec![el.form_action.clone()],
                complete: el.form_action.is_some(),
                count: None,
            };
        } else {
            read.actions.complete = true;
        }
        Ok(read)
    }

    /// The evaluation of one end of the call.
    #[allow(clippy::too_many_arguments)]
    fn judge_end(
        &self,
        id: i64,
        _act: &ActConfig,
        ctx: &Ctx<'_>,
        name: &str,
        args: &Value,
        aim: &Aim,
        role: EndRole,
        call: &Call,
        all: &[Aim],
    ) -> Result<Judgement, String> {
        let page = &ctx.read.url;
        let site = registrable_domain_of(page).unwrap_or_default();
        // A drag whose end is inside a frame may carry data across documents of other origins:
        // the gate cannot read the frames, so it counts as data that crossed (spec 6.6).
        let frame_crossing = matches!(call, Call::Drag { .. })
            && all.iter().any(|a| matches!(a.res, Err(Unresolved::Frame)));
        let mut extra: Vec<Category> = Vec::new();
        if frame_crossing {
            extra.push(Category::Tainted);
        }
        let res = match &aim.res {
            Ok(res) => res,
            Err(why) => {
                // Read from the point too: another reason (the view was zoomed) can come first.
                let flags = &aim.info.flags;
                let in_frame = (matches!(why, Unresolved::Frame | Unresolved::Shadow)
                    || flags.iframe
                    || flags.shadow)
                    && !matches!(role, EndRole::Only(Gesture::Move));
                return Ok(Judgement {
                    ev: self.blind_eval(id, name, args, page, &extra, in_frame)?,
                });
            }
        };
        let el = res.effective();
        let element_role = role_of(el);
        let mut op = match role {
            EndRole::Only(Gesture::Move) => Op::Hover,
            EndRole::Only(_) | EndRole::Source => Op::Click,
            EndRole::Drop => Op::Click,
        };
        let mut upload = false;
        if role == EndRole::Drop {
            match drop_kind(el, &element_role) {
                DropKind::Plain => {}
                DropKind::TextField => {
                    // Typing text the gate cannot see: tainted once the run read another site.
                    op = Op::Type;
                    let foreign = self
                        .with_trust(id, |state, _| state.has_foreign_reads(&site))
                        .unwrap_or(true);
                    if foreign {
                        extra.push(Category::Tainted);
                    }
                }
                DropKind::Upload => {
                    upload = true;
                    extra.push(Category::Upload);
                }
            }
        }
        let read = self.point_read(id, ctx, res)?;
        let plan = Plan {
            tool: name.to_owned(),
            op,
            args: args_with(args, &extra),
            ref_: Some(PT_REF.to_owned()),
            cmd: Vec::new(),
            values: Vec::new(),
            typed: None,
            key: None,
            paths: Vec::new(),
            summary: ctx.plan.summary.clone(),
            uncheck: false,
            newline: false,
            vault_origin: None,
            emailed: None,
        };
        let judged = self.evaluate_rows(id, &plan, &read, None, true)?;
        let mut ev = judged.ev;
        if upload {
            ev.tier = Tier::Always;
        }
        Ok(Judgement { ev })
    }

    /// Allow, or ask (a blind pointer asks at every level; three cards at most per turn).
    #[allow(clippy::too_many_arguments)]
    fn decide_pointer(
        &self,
        id: i64,
        act: &ActConfig,
        ctx: &Ctx<'_>,
        name: &str,
        args: &Value,
        ev: &Evaluation,
        call: &Call,
        aims: &[Aim],
        gesture: Gesture,
    ) -> Result<Decided, String> {
        match &ev.decision {
            Decision::Allow | Decision::AllowByGrant(_) => return Ok(Decided::Go),
            Decision::Deny(reason) => return Err(format!("Not allowed: {reason}.")),
            Decision::Ask(_) => {}
        }
        if ev.categories.contains(&Category::BlindPointer) {
            let used = self.conv(id, |c| c.pointer.blind_cards);
            if used >= MAX_BLIND_CARDS {
                return Err(self.point_refusal(
                    id,
                    ctx,
                    "three blind pointer cards were shown in this turn",
                    format!("Not done: zptah could not tell what is at the point and has already asked about {MAX_BLIND_CARDS} such clicks in this turn. Use browser_snapshot refs (eN or gN) instead of coordinates, or wait for the user to write again."),
                ));
            }
            self.conv(id, |c| c.pointer.blind_cards += 1);
        }
        let desc = match (call, aims) {
            (
                Call::One {
                    gesture: Gesture::Move,
                    ..
                },
                [aim],
            ) if aim.res.is_ok() => ActionDesc::Hover,
            (Call::One { .. }, [aim]) => ActionDesc::PointClick {
                x: aim.css.x.round() as i64,
                y: aim.css.y.round() as i64,
                target: point_target(aim, gesture),
            },
            (_, [from, to]) => ActionDesc::Drag {
                from: point_end(from, Gesture::Click),
                to: point_end(to, Gesture::Click),
            },
            _ => ActionDesc::Hover,
        };
        let mut facts = CardFacts::new(
            &act.mono_label,
            &ev.site,
            desc,
            ev.categories.iter().copied().collect(),
        );
        facts.url = ctx.read.url.clone();
        facts.site_kind = site_category(&ctx.read.url);
        facts.rule = ev.reason.strip_prefix("soul rule: ").map(str::to_owned);
        facts.purpose = args["purpose"]
            .as_str()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned);
        let names: String = aims
            .iter()
            .filter_map(|a| a.res.as_ref().ok())
            .map(|r| clean(&r.effective().shown_name()))
            .collect::<Vec<_>>()
            .join(" ");
        facts.amounts = extract_amounts(&names);
        match self.ask_card(act, id, name, facts, ev) {
            Ok((Answer::AutoAllowed, _)) => Ok(Decided::Go),
            Ok((answer, card)) => Ok(Decided::Asked { card, answer }),
            Err((text, audit, card)) => {
                self.point_row(
                    id,
                    call,
                    &ctx.plan.tool,
                    ctx.read,
                    Some(ev),
                    audit,
                    &text,
                    Some(card).filter(|c| !c.is_empty()),
                    Some(
                        aims.iter()
                            .map(resolved_text)
                            .collect::<Vec<_>>()
                            .join(" -> "),
                    ),
                    &ctx.plan.summary,
                );
                Err(text)
            }
        }
    }

    /// After a card (which can wait minutes): the turn must not have been stopped and the level
    /// must still act. The element is compared right after, by the caller.
    fn after_pointer_card(
        &self,
        id: i64,
        _act: &ActConfig,
        ctx: &Ctx<'_>,
        ev: &Evaluation,
        card: &str,
    ) -> Result<(), String> {
        let row = |why: &str| {
            self.row(
                id,
                &ctx.plan.tool,
                &ctx.read.url,
                &ctx.plan.summary,
                self.is_user_tab(id, ctx.tab),
                Some(ev),
                AuditDecision::Blocked,
                why,
                Some(card.to_owned()).filter(|c| !c.is_empty()),
            )
        };
        self.not_stopped(id)
            .inspect_err(|_| row("stopped while the user was asked"))?;
        if self
            .config()
            .act
            .is_none_or(|act| !self.level_now(&act).acts())
        {
            row("the browser level was changed to read only while the user was asked");
            return Err(format!(
                "{} is not available any more: the browser level was changed to read only while the user was asked, so nothing was done.",
                ctx.plan.tool
            ));
        }
        Ok(())
    }
}
