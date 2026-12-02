//! The ONLY place with Ardia pointer syntax and reply parsing.
//!
//! Verified against Ardia 0.7.0 on 2026-12-02 (recordings in `ardia/fixtures/real_*.json`).
//!
//! - `mouse click <x> <y> [left|right|middle] [--count 1..3]`, `mouse dblclick <x> <y> [button]`,
//!   `mouse move <x> <y>`, `mouse down [button]`, `mouse up [button]` and `mouse wheel <dy> [dx]`.
//!   Coordinates are CSS pixels of the layout viewport (an identity map, checked at
//!   `devicePixelRatio` 1, 2 and 3). `down` and `up` act at the CURRENT pointer position. Values
//!   after `--` work (`mouse move -- 70 60`).
//! - Replies: move `{"moved":true}`, down `{"down":true}`, up `{"up":true}`, dblclick
//!   `{"clicked":[x,y],"button":"left","count":2,"changes":{..}}`. A point outside the viewport is
//!   `success:false`, code `input_not_delivered`, data `{"missing":["mousemove"]}`.
//! - Two `down`/`up` pairs are NOT a double click (the page gets two clicks with detail 1 and no
//!   `dblclick` event); `mouse dblclick` is.
//! - `get box @eN` answers `{x, y, width, height}` at the top of `data` (CSS px of the viewport);
//!   an unknown ref is `success:false`, code `unknown_ref`.
//! - During a native HTML5 drag Ardia answers `mouse move` and the final `mouse up` (and a
//!   `press Escape`) with `input_not_delivered` although the page got them, and `Escape` is not a
//!   reliable cancel. The drag is therefore checked by the events the page recorded (see
//!   `scripts::DRAG_RECORDER_SCRIPT`), not by `:hover`.
//!
//! The rest of the pointer code builds commands only through this module and fails closed on a
//! reply it does not know (a calibration that fails keeps the feature off for the tab).
//! A caller runs a [`Cmd`] with `upstream.browse(id, &cmd.words, &values_as_refs)`: the words are
//! fixed, the values go after `--` (see `runner::browse_args`).
use serde_json::Value;

use super::coord::DevicePoint;

/// Words of the command that reads an element's box (`get box @eN`, a reply with `x`, `y`, `width`
/// and `height` in CSS pixels of the viewport). Only used to find the centre of an `eN` ref for
/// `browser_click` with `double` or `button`; the point is then resolved and checked like any
/// other, so a wrong box can only make the call fail.
pub const GET: &str = "get";
pub const BOX: &str = "box";
/// First word of every pointer command.
pub const MOUSE: &str = "mouse";
pub const MOVE: &str = "move";
pub const DOWN: &str = "down";
pub const UP: &str = "up";
pub const DBLCLICK: &str = "dblclick";
pub const BUTTON_LEFT: &str = "left";
pub const BUTTON_RIGHT: &str = "right";
/// The key command used to cancel an HTML5 drag, and its key.
pub const PRESS: &str = "press";
pub const KEY_ESCAPE: &str = "Escape";

/// How a double click is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleClickSyntax {
    /// One `mouse dblclick <x> <y> left` command (the page gets `detail` 2 and a `dblclick`).
    Dblclick,
}

/// Measured on Ardia 0.7.0: two `down`/`up` pairs make two plain clicks, not a double click.
pub const DOUBLE_CLICK_SYNTAX: DoubleClickSyntax = DoubleClickSyntax::Dblclick;

/// Spec section 7, layer 1. Measured on Ardia 0.7.0: `snapshot -i` already lists role-less
/// clickable elements with an `eN` ref and a `clickable [cursor:pointer]` (or `[onclick]`,
/// `[contenteditable]`) suffix, but there is NO separate flag, and an element whose click handler
/// was added with `addEventListener` and that has no `cursor: pointer` gets no ref at all. So the
/// gate-side candidates (`CLICKABLE_SCRIPT`, shown as `g` refs) are always used.
#[allow(dead_code)] // documents the measurement; asserted in tests
pub const SNAPSHOT_CLICKABLE_FLAG: Option<&str> = None;

/// Biggest coordinate printed into a command.
const MAX_COORD: f64 = 10_000_000.0;

/// Why a pointer step could not be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PointerError {
    /// A number was not usable (not finite, negative, out of range).
    BadNumber(String),
    /// The point is not inside the visible page.
    OutsideViewport,
    /// Ardia or the page answered in a form this code does not know.
    Unexpected(String),
    /// A step failed for another reason (the text is for the user).
    Failed(String),
}

impl std::fmt::Display for PointerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadNumber(why) => write!(f, "not a usable coordinate: {why}"),
            Self::OutsideViewport => {
                write!(
                    f,
                    "that point is outside the visible page, scroll to it first"
                )
            }
            Self::Unexpected(what) => write!(
                f,
                "this Ardia answered in a form zptah does not know, so nothing was clicked: {what}"
            ),
            Self::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for PointerError {}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

impl Button {
    fn word(self) -> &'static str {
        match self {
            Self::Left => BUTTON_LEFT,
            Self::Right => BUTTON_RIGHT,
        }
    }
}

/// What a successful reply to a command must look like (see [`parse_ack`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ack {
    /// `{"moved": true}`.
    Moved,
    /// `{"down": true}`.
    Down,
    /// `{"up": true}`.
    Up,
    /// `{"count": 2, "button": "left", ...}`.
    Dblclick,
    /// Any JSON object (commands whose success reply is not read).
    Object,
}

/// One `ardia browse` command: fixed words, then values that go after `--`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub words: Vec<&'static str>,
    pub values: Vec<String>,
    /// What its success reply must be.
    pub ack: Ack,
}

impl Cmd {
    fn words(words: &[&'static str], ack: Ack) -> Self {
        Self {
            words: words.to_vec(),
            values: Vec::new(),
            ack,
        }
    }
    /// The values as `&str`, for `browse(id, &cmd.words, &cmd.value_refs())`.
    pub fn value_refs(&self) -> Vec<&str> {
        self.values.iter().map(String::as_str).collect()
    }
}

/// Prints a coordinate: finite, not negative, at most two decimals, no trailing zeros, never a
/// leading `-` (a value starting with `-` would be read as an option).
pub fn format_number(v: f64) -> Result<String, PointerError> {
    if !v.is_finite() {
        return Err(PointerError::BadNumber("not a finite number".into()));
    }
    if v < 0.0 {
        return Err(PointerError::BadNumber("must not be negative".into()));
    }
    if v > MAX_COORD {
        return Err(PointerError::BadNumber("is too large".into()));
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let text = format!("{v:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    Ok(if text.is_empty() { "0" } else { text }.to_string())
}

fn at(words: &[&'static str], ack: Ack, p: DevicePoint) -> Result<Cmd, PointerError> {
    let mut cmd = Cmd::words(words, ack);
    cmd.values = vec![format_number(p.x)?, format_number(p.y)?];
    Ok(cmd)
}

/// `mouse move <x> <y>` (also what a hover at a point is).
pub fn move_cmd(p: DevicePoint) -> Result<Cmd, PointerError> {
    at(&[MOUSE, MOVE], Ack::Moved, p)
}

/// `mouse down <button>`.
pub fn down_cmd(button: Button) -> Cmd {
    Cmd::words(&[MOUSE, DOWN, button.word()], Ack::Down)
}

/// `mouse up <button>`.
pub fn up_cmd(button: Button) -> Cmd {
    Cmd::words(&[MOUSE, UP, button.word()], Ack::Up)
}

/// `get box @eN`.
pub fn get_box_cmd(ref_: &str) -> Cmd {
    let mut cmd = Cmd::words(&[GET, BOX], Ack::Object);
    cmd.values = vec![format!("@{ref_}")];
    cmd
}

/// Reads the reply to [`get_box_cmd`]: `{x, y, width, height}` at the top of `data`. FAIL CLOSED:
/// a missing or non finite number, or an empty box, is an error.
pub fn parse_box(data: &Value) -> Result<super::coord::Rect, PointerError> {
    let v = data;
    let n = |key: &str| {
        v[key]
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| PointerError::Unexpected(format!("the box has no usable `{key}`")))
    };
    let rect = super::coord::Rect {
        x: n("x")?,
        y: n("y")?,
        w: n("width")?,
        h: n("height")?,
    };
    if rect.w <= 0.0 || rect.h <= 0.0 || rect.x < 0.0 || rect.y < 0.0 {
        return Err(PointerError::Unexpected(
            "the box is empty or off the page".into(),
        ));
    }
    Ok(rect)
}

/// A single press and release, once the pointer is already at the verified point.
pub fn click_cmds(button: Button) -> Vec<Cmd> {
    vec![down_cmd(button), up_cmd(button)]
}

/// A double click: one `mouse dblclick <x> <y> left` command. The pointer is moved to the same,
/// already verified point first by the caller.
pub fn double_click_cmds(p: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    match DOUBLE_CLICK_SYNTAX {
        DoubleClickSyntax::Dblclick => {
            let mut cmd = at(&[MOUSE, DBLCLICK], Ack::Dblclick, p)?;
            cmd.values.push(BUTTON_LEFT.to_string());
            Ok(vec![cmd])
        }
    }
}

/// A drag: move to the source, press, move through a midpoint, move to the target, release.
pub fn drag_cmds(from: DevicePoint, to: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    let mid = DevicePoint {
        x: (from.x + to.x) / 2.0,
        y: (from.y + to.y) / 2.0,
    };
    Ok(vec![
        move_cmd(from)?,
        down_cmd(Button::Left),
        move_cmd(mid)?,
        move_cmd(to)?,
        up_cmd(Button::Left),
    ])
}

/// The commands that stop a pointer drag (no native HTML5 drag, read from the recorder) or a
/// press that was never a drag half way: `Escape`, a move to a neutral point, and the release
/// there, away from the source so it is not a click on it. The caller sends all three whatever the
/// replies. A native HTML5 drag never uses this: see [`release_at_source_cmds`].
pub fn cancel_drag_cmds(neutral: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    let mut press = Cmd::words(&[PRESS], Ack::Object);
    press.values = vec![KEY_ESCAPE.to_string()];
    Ok(vec![press, move_cmd(neutral)?, up_cmd(Button::Left)])
}

/// The release of an HTML5 drag (or of one whose kind is not known) that cannot go on: no
/// `Escape` (measured on Ardia 0.7.0: after it the page gets no more drag events, so the drop
/// lands where the pointer was), the pointer moved back to the SOURCE point twice (the second
/// move makes the page's `dragover` land on the source) and the release there.
pub fn release_at_source_cmds(source: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    Ok(vec![
        move_cmd(source)?,
        move_cmd(source)?,
        up_cmd(Button::Left),
    ])
}

/// Reads Ardia's reply to the mouse command `cmd` (its `data`). FAIL CLOSED: an object that says
/// it failed (`ok` or `success` false, a non null `error`) is never an acknowledgement; otherwise
/// the reply must carry exactly the key that command answers with (`moved`, `down`, `up`, or for
/// a double click `count` 2, the left button and `clicked` equal to the point that was sent,
/// compared as [`format_number`] prints it).
pub fn parse_ack(cmd: &Cmd, data: &Value) -> Result<(), PointerError> {
    let Value::Object(map) = data else {
        return Err(PointerError::Unexpected(format!(
            "the reply to a mouse command was {}, not an object",
            kind_of(data)
        )));
    };
    let failed = ["ok", "success"]
        .iter()
        .any(|k| map.get(*k) == Some(&Value::Bool(false)))
        || map.get("error").is_some_and(|e| !e.is_null());
    if failed {
        return Err(PointerError::Unexpected(
            "the reply to a mouse command says it failed".into(),
        ));
    }
    let ok = match cmd.ack {
        Ack::Moved => map.get("moved") == Some(&Value::Bool(true)),
        Ack::Down => map.get("down") == Some(&Value::Bool(true)),
        Ack::Up => map.get("up") == Some(&Value::Bool(true)),
        Ack::Dblclick => {
            let at = map.get("clicked").and_then(Value::as_array).map(|a| {
                a.iter()
                    .map(|n| n.as_f64().and_then(|n| format_number(n).ok()))
                    .collect::<Vec<_>>()
            });
            let sent: Vec<Option<String>> = cmd.values.iter().take(2).cloned().map(Some).collect();
            map.get("count").and_then(Value::as_u64) == Some(2)
                && map.get("button").and_then(Value::as_str) == Some(BUTTON_LEFT)
                && sent.len() == 2
                && at.as_ref() == Some(&sent)
        }
        Ack::Object => true,
    };
    if ok {
        Ok(())
    } else {
        Err(PointerError::Unexpected(format!(
            "the reply to a mouse command does not confirm it ({:?})",
            cmd.ack
        )))
    }
}

/// Ardia's code for "the command was sent, but the page received none of its events".
const CODE_NOT_DELIVERED: &str = "input_not_delivered";
/// Whether a failure code is `input_not_delivered`: the command was sent, so it may have happened.
pub fn is_not_delivered_code(code: Option<&str>) -> bool {
    code == Some(CODE_NOT_DELIVERED)
}
/// What `missing` lists for a `mouse move`, and for the `mouse up` that ends a drag.
const MISSING_MOUSEMOVE: &str = "mousemove";
const MISSING_MOUSEUP: &str = "mouseup|pointerup";

/// What an `input_not_delivered` failure says the page did not get.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotDelivered {
    pub missing: Vec<String>,
}

impl NotDelivered {
    /// Exactly `["mousemove"]`: the reply Ardia gives to a move during an HTML5 drag.
    pub fn is_mouse_move(&self) -> bool {
        self.missing == [MISSING_MOUSEMOVE]
    }
    /// Exactly `["mouseup|pointerup"]`: the reply Ardia gives to the release of an HTML5 drag.
    pub fn is_mouse_up(&self) -> bool {
        self.missing == [MISSING_MOUSEUP]
    }
}

/// Reads a failure reply (its `code` and `data`) as `input_not_delivered`. `None` for any other
/// failure, and for this code with a `missing` that is not a list of strings: both stay plain
/// failures. FAIL CLOSED.
pub fn parse_not_delivered(code: Option<&str>, data: &Value) -> Option<NotDelivered> {
    if !is_not_delivered_code(code) {
        return None;
    }
    let missing = data["missing"]
        .as_array()?
        .iter()
        .map(|m| m.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    Some(NotDelivered { missing })
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "empty",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}
