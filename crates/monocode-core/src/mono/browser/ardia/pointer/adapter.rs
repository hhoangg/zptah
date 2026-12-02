//! The ONLY place with Ardia pointer syntax and reply parsing.
//!
//! ASSUMED ARDIA SYNTAX - to be verified against real Ardia.
//!
//! The sandbox that wrote this has no Ardia. The words below follow the agent-browser model that
//! Ardia's command set is believed to follow (`mouse move <x> <y>`, `mouse down [button]`,
//! `mouse up [button]`). If real Ardia differs, change the constants here and nothing else: the rest
//! of the pointer code builds commands only through this module and fails closed on a reply it does
//! not know (calibration then fails and the feature stays off for the tab).
//!
//! A caller runs a [`Cmd`] with `upstream.browse(id, &cmd.words, &values_as_refs)`: the words are
//! fixed, the values go after `--` (see `runner::browse_args`).
use serde_json::Value;

use super::coord::DevicePoint;

/// Words of the command that reads an element's box (assumed: `get box <ref>`, a reply with `x`,
/// `y`, `width` and `height`, or the same under `box`, in CSS pixels of the viewport). Only used
/// to find the centre of an `eN` ref for `browser_click` with `double` or `button`; the point is
/// then resolved and checked like any other, so a wrong box can only make the call fail.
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
    /// Two `down` and `up` pairs (assumed).
    TwoPairs,
    /// One `mouse dblclick <x> <y>` command.
    #[allow(dead_code)] // the alternative the owner can flip to; see DOUBLE_CLICK_SYNTAX
    Dblclick,
}

/// ASSUMED: Ardia has no dedicated double click, so it is two down/up pairs. The owner can flip it.
pub const DOUBLE_CLICK_SYNTAX: DoubleClickSyntax = DoubleClickSyntax::TwoPairs;

/// Spec section 7, layer 1: whether `snapshot` has a flag that lists clickable elements is NOT
/// known, so there is none. The gate-side candidates (`CLICKABLE_SCRIPT`) are always used.
#[allow(dead_code)] // documents the assumption; asserted in tests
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

/// One `ardia browse` command: fixed words, then values that go after `--`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub words: Vec<&'static str>,
    pub values: Vec<String>,
}

impl Cmd {
    fn words(words: &[&'static str]) -> Self {
        Self {
            words: words.to_vec(),
            values: Vec::new(),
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

fn at(words: &[&'static str], p: DevicePoint) -> Result<Cmd, PointerError> {
    let mut cmd = Cmd::words(words);
    cmd.values = vec![format_number(p.x)?, format_number(p.y)?];
    Ok(cmd)
}

/// `mouse move <x> <y>` (also what a hover at a point is).
pub fn move_cmd(p: DevicePoint) -> Result<Cmd, PointerError> {
    at(&[MOUSE, MOVE], p)
}

/// `mouse down <button>`.
pub fn down_cmd(button: Button) -> Cmd {
    Cmd::words(&[MOUSE, DOWN, button.word()])
}

/// `mouse up <button>`.
pub fn up_cmd(button: Button) -> Cmd {
    Cmd::words(&[MOUSE, UP, button.word()])
}

/// `get box @eN` (assumed syntax, see the module doc).
pub fn get_box_cmd(ref_: &str) -> Cmd {
    let mut cmd = Cmd::words(&[GET, BOX]);
    cmd.values = vec![format!("@{ref_}")];
    cmd
}

/// Reads the reply to [`get_box_cmd`]: `{x, y, width, height}` at the top or under `box`. FAIL
/// CLOSED: a missing or non finite number, or an empty box, is an error.
pub fn parse_box(data: &Value) -> Result<super::coord::Rect, PointerError> {
    let v = if data["box"].is_object() {
        &data["box"]
    } else {
        data
    };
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

/// A double click. With [`DoubleClickSyntax::TwoPairs`] the pointer is assumed to be at the point
/// already (the verified move came first) and `p` is not used; with `Dblclick` it is the target.
pub fn double_click_cmds(p: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    match DOUBLE_CLICK_SYNTAX {
        DoubleClickSyntax::TwoPairs => {
            let mut cmds = click_cmds(Button::Left);
            cmds.extend(click_cmds(Button::Left));
            Ok(cmds)
        }
        DoubleClickSyntax::Dblclick => Ok(vec![at(&[MOUSE, DBLCLICK], p)?]),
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

/// The commands that stop a drag half way: `Escape` (cancels an HTML5 drag), a move to a neutral
/// point, and the release there. Never a release at the source (spec section 15, "Stop").
pub fn cancel_drag_cmds(neutral: DevicePoint) -> Result<Vec<Cmd>, PointerError> {
    let mut press = Cmd::words(&[PRESS]);
    press.values = vec![KEY_ESCAPE.to_string()];
    Ok(vec![press, move_cmd(neutral)?, up_cmd(Button::Left)])
}

/// Reads Ardia's reply to a mouse command (its `data`). FAIL CLOSED: anything but a JSON object is
/// not an acknowledgement.
pub fn parse_ack(data: &Value) -> Result<(), PointerError> {
    match data {
        Value::Object(map) => {
            // An object that says it failed is not an acknowledgement, whatever the exit code was.
            let failed = ["ok", "success"]
                .iter()
                .any(|k| map.get(*k) == Some(&Value::Bool(false)))
                || map.get("error").is_some_and(|e| !e.is_null());
            if failed {
                Err(PointerError::Unexpected(
                    "the reply to a mouse command says it failed".into(),
                ))
            } else {
                Ok(())
            }
        }
        other => Err(PointerError::Unexpected(format!(
            "the reply to a mouse command was {}, not an object",
            kind_of(other)
        ))),
    }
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
