//! The Agent Dock preferences (spec section 12) as a standalone serde struct.
//! Step 3 flattens these fields into `Preferences`; until then this type owns
//! the defaults, the clamping and the offset helpers.
use super::displays::{
    DisplayChoice, DisplayId, DisplayInfo, DisplayOffset, lookup_offset, match_key, reset_offset,
    resolve_display, set_offset,
};
use super::placement::Edge;
use serde::{Deserialize, Deserializer, Serialize};

pub(crate) const SIZE_MIN: u32 = 70;
pub(crate) const SIZE_MAX: u32 = 140;
pub(crate) const SIZE_DEFAULT: u32 = 100;

fn default_true() -> bool {
    true
}

fn default_edge() -> Edge {
    Edge::Right
}

fn default_size() -> u32 {
    SIZE_DEFAULT
}

fn clamp_size(size: u32) -> u32 {
    size.clamp(SIZE_MIN, SIZE_MAX)
}

/// Reads one field leniently: a value of the wrong type (a negative size, an
/// unknown edge) falls back to `fallback` instead of failing the whole blob.
fn lenient<'de, D, T>(d: D, fallback: T) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or(fallback))
}

fn read_size<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    lenient(d, SIZE_DEFAULT).map(clamp_size)
}

fn read_edge<'de, D: Deserializer<'de>>(d: D) -> Result<Edge, D::Error> {
    lenient(d, default_edge())
}

fn read_true<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lenient(d, true)
}

fn read_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lenient(d, false)
}

fn read_display<'de, D: Deserializer<'de>>(d: D) -> Result<DisplayChoice, D::Error> {
    lenient(d, DisplayChoice::Follow)
}

/// One bad entry (a wrong type or a missing field) makes the whole list fail
/// to parse, so every saved offset is dropped and the list falls back to
/// empty. That is intended: an offset is only a position, and the dock then
/// returns to the default one.
fn read_offsets<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<DisplayOffset>, D::Error> {
    lenient(d, Vec::new())
}

/// The default edge for a build (spec 6.3): a Dev build uses the left edge so
/// it never overlaps an installed zptah. The caller passes whether the build
/// is Dev; applying it to a fresh preference is wired in a later step.
pub(crate) fn default_edge_for_build(dev_build: bool) -> Edge {
    if dev_build { Edge::Left } else { Edge::Right }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DockPrefs {
    #[serde(deserialize_with = "read_false")]
    pub agent_dock: bool,
    #[serde(deserialize_with = "read_display")]
    pub agent_dock_display: DisplayChoice,
    #[serde(deserialize_with = "read_edge", default = "default_edge")]
    pub agent_dock_edge: Edge,
    /// Percent, 70..=140. Out-of-range values are clamped when read.
    #[serde(deserialize_with = "read_size", default = "default_size")]
    pub agent_dock_size: u32,
    #[serde(deserialize_with = "read_true", default = "default_true")]
    pub agent_dock_hide_fullscreen: bool,
    #[serde(deserialize_with = "read_false")]
    pub agent_dock_hide_capture: bool,
    /// Tuck the dock against its edge while the pointer is away (spec 9, 10.3).
    #[serde(deserialize_with = "read_false")]
    pub agent_dock_autohide: bool,
    /// Keep a thin strip at the edge while the dock is tucked (macOS). Off: the
    /// tucked dock is fully hidden and the pointer resting at the edge brings
    /// it back.
    #[serde(deserialize_with = "read_false")]
    pub agent_dock_edge_strip: bool,
    #[serde(deserialize_with = "read_offsets")]
    pub agent_dock_offsets: Vec<DisplayOffset>,
}

impl Default for DockPrefs {
    fn default() -> Self {
        Self {
            agent_dock: false,
            agent_dock_display: DisplayChoice::Follow,
            agent_dock_edge: default_edge(),
            agent_dock_size: SIZE_DEFAULT,
            agent_dock_hide_fullscreen: true,
            agent_dock_hide_capture: false,
            agent_dock_autohide: false,
            agent_dock_edge_strip: false,
            agent_dock_offsets: Vec::new(),
        }
    }
}

impl DockPrefs {
    /// The size as a multiplier for `placement::dock_rect`.
    pub(crate) fn scale(&self) -> f32 {
        clamp_size(self.agent_dock_size) as f32 / 100.
    }

    /// The offset along the edge for `current`.
    pub(crate) fn offset_for(&self, displays: &[DisplayInfo], current: &DisplayInfo) -> f32 {
        lookup_offset(&self.agent_dock_offsets, displays, current)
    }

    /// Saves the offset after a drag.
    pub(crate) fn save_offset(
        &mut self,
        displays: &[DisplayInfo],
        current: &DisplayInfo,
        offset: f32,
    ) {
        set_offset(&mut self.agent_dock_offsets, displays, current, offset);
    }

    /// "Reset position" from Settings: clears the offset of the display the dock
    /// is on now (the one the Display choice resolves to), and only that one.
    pub(crate) fn reset_current_position(
        &mut self,
        displays: &[DisplayInfo],
        main_display: Option<DisplayId>,
    ) {
        let Some(id) = resolve_display(&self.agent_dock_display, displays, main_display) else {
            return;
        };
        if let Some(current) = displays.iter().find(|d| d.id == id) {
            self.reset_position(displays, current);
        }
    }

    /// "Reset position": clears the offset of the current display only.
    pub(crate) fn reset_position(&mut self, displays: &[DisplayInfo], current: &DisplayInfo) {
        reset_offset(&mut self.agent_dock_offsets, displays, current);
    }
}

/// The id of the tray menu item that toggles the dock (spec section 12). The
/// tray item and the Settings page are shown only when
/// `platform().supported()` says the dock exists on this platform.
pub(crate) const TRAY_ITEM_ID: &str = "agent-dock";

const VALUE_FOLLOW: &str = "follow";
const VALUE_MAIN: &str = "main";
const VALUE_SAVED: &str = "saved";
const VALUE_DISPLAY: &str = "display:";

/// The choices of the Display select: the two automatic ones, then each
/// connected display (spec 7.1, 12). A saved display that is not connected
/// stays selected as its own entry, so the preference is never rewritten
/// just by opening Settings.
pub(crate) fn display_options(
    choice: &DisplayChoice,
    displays: &[DisplayInfo],
) -> Vec<(String, String)> {
    let mut options = vec![
        (
            VALUE_FOLLOW.to_string(),
            "Follow the main window".to_string(),
        ),
        (VALUE_MAIN.to_string(), "Main display".to_string()),
    ];
    for display in displays {
        options.push((
            format!("{VALUE_DISPLAY}{}", display.id),
            format!(
                "Display {}, {} x {}{}",
                display.id + 1,
                display.bounds.w.round(),
                display.bounds.h.round(),
                if display.primary { " (main)" } else { "" }
            ),
        ));
    }
    if let DisplayChoice::Specific(key) = choice
        && match_key(key, displays).is_none()
    {
        options.push((
            VALUE_SAVED.to_string(),
            "Saved display (not connected)".to_string(),
        ));
    }
    options
}

/// The value of the Display select for `choice`.
pub(crate) fn display_value(choice: &DisplayChoice, displays: &[DisplayInfo]) -> String {
    match choice {
        DisplayChoice::Follow => VALUE_FOLLOW.to_string(),
        DisplayChoice::Main => VALUE_MAIN.to_string(),
        DisplayChoice::Specific(key) => match match_key(key, displays) {
            Some(display) => format!("{VALUE_DISPLAY}{}", display.id),
            None => VALUE_SAVED.to_string(),
        },
    }
}

/// The choice a select value stands for. `None` for the saved-but-absent
/// entry (picking it again changes nothing) and for an unknown value.
pub(crate) fn display_from_value(value: &str, displays: &[DisplayInfo]) -> Option<DisplayChoice> {
    match value {
        VALUE_FOLLOW => Some(DisplayChoice::Follow),
        VALUE_MAIN => Some(DisplayChoice::Main),
        _ => {
            let id: DisplayId = value.strip_prefix(VALUE_DISPLAY)?.parse().ok()?;
            displays
                .iter()
                .find(|d| d.id == id)
                .map(|d| DisplayChoice::Specific(d.key.clone()))
        }
    }
}

/// The label of the tray item for the current preference.
pub(crate) fn tray_title(shown: bool) -> &'static str {
    if shown {
        super::strings::TRAY_HIDE
    } else {
        super::strings::TRAY_SHOW
    }
}

impl DockPrefs {
    /// What the tray item does: the new value of `agent_dock`.
    pub(crate) fn toggled(&self) -> bool {
        !self.agent_dock
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::displays::DisplayKey;
    use crate::agent_dock::placement::Rect;

    fn display(uuid: &str, x: f32) -> DisplayInfo {
        let bounds = Rect::new(x, 0., 1440., 900.);
        DisplayInfo {
            id: 1,
            key: DisplayKey {
                uuid: Some(uuid.to_string()),
                bounds,
            },
            bounds,
            visible_bounds: bounds,
            primary: x == 0.,
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let p = DockPrefs::default();
        assert!(!p.agent_dock);
        assert_eq!(p.agent_dock_display, DisplayChoice::Follow);
        assert_eq!(p.agent_dock_edge, Edge::Right);
        assert_eq!(p.agent_dock_size, 100);
        assert!(p.agent_dock_hide_fullscreen);
        assert!(!p.agent_dock_hide_capture);
        assert!(!p.agent_dock_autohide);
        assert!(p.agent_dock_offsets.is_empty());
    }

    #[test]
    fn an_old_empty_blob_gets_the_defaults() {
        let p: DockPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, DockPrefs::default());
    }

    #[test]
    fn unrelated_old_preferences_are_ignored_and_defaults_apply() {
        let p: DockPrefs = serde_json::from_str(r#"{"sounds": true, "monos": true}"#).unwrap();
        assert_eq!(p, DockPrefs::default());
    }

    #[test]
    fn a_partial_blob_keeps_its_values_and_defaults_the_rest() {
        let p: DockPrefs =
            serde_json::from_str(r#"{"agent_dock": true, "agent_dock_edge": "left"}"#).unwrap();
        assert!(p.agent_dock);
        assert_eq!(p.agent_dock_edge, Edge::Left);
        assert_eq!(p.agent_dock_size, 100);
        assert!(p.agent_dock_hide_fullscreen);
    }

    #[test]
    fn a_wrong_typed_field_falls_back_without_breaking_the_blob() {
        for (raw, want) in [
            (r#""agent_dock_size": -5"#, 100),
            (r#""agent_dock_size": 100.5"#, 100),
            (r#""agent_dock_size": "big""#, 100),
            (r#""agent_dock_size": null"#, 100),
        ] {
            let p: DockPrefs =
                serde_json::from_str(&format!(r#"{{"agent_dock": true, {raw}}}"#)).unwrap();
            assert_eq!(p.agent_dock_size, want, "{raw}");
            assert!(p.agent_dock, "{raw}: the other fields are kept");
        }
        let p: DockPrefs = serde_json::from_str(
            r#"{"agent_dock": true, "agent_dock_edge": "top", "agent_dock_size": 80}"#,
        )
        .unwrap();
        assert_eq!(p.agent_dock_edge, Edge::Right);
        assert_eq!(p.agent_dock_size, 80);
        assert!(p.agent_dock);
    }

    #[test]
    fn every_field_falls_back_to_its_own_default() {
        let p: DockPrefs = serde_json::from_str(
            r#"{"agent_dock": 1, "agent_dock_display": "nowhere", "agent_dock_edge": 7,
                "agent_dock_size": [], "agent_dock_hide_fullscreen": "yes",
                "agent_dock_hide_capture": "no", "agent_dock_autohide": 3,
                "agent_dock_offsets": {"a": 1}}"#,
        )
        .unwrap();
        assert_eq!(p, DockPrefs::default());
    }

    #[test]
    fn the_edge_strip_is_off_by_default_and_round_trips() {
        assert!(!DockPrefs::default().agent_dock_edge_strip);
        let on: DockPrefs = serde_json::from_str(r#"{"agent_dock_edge_strip": true}"#).unwrap();
        assert!(on.agent_dock_edge_strip);
        let json = serde_json::to_value(&on).unwrap();
        assert_eq!(json["agent_dock_edge_strip"], serde_json::Value::Bool(true));
        let bad: DockPrefs = serde_json::from_str(r#"{"agent_dock_edge_strip": 1}"#).unwrap();
        assert!(!bad.agent_dock_edge_strip);
    }

    #[test]
    fn autohide_is_off_by_default_and_round_trips() {
        assert!(!DockPrefs::default().agent_dock_autohide);
        let on: DockPrefs = serde_json::from_str(r#"{"agent_dock_autohide": true}"#).unwrap();
        assert!(on.agent_dock_autohide);
        let json = serde_json::to_value(&on).unwrap();
        assert_eq!(json["agent_dock_autohide"], serde_json::Value::Bool(true));
        let bad: DockPrefs = serde_json::from_str(r#"{"agent_dock_autohide": "yes"}"#).unwrap();
        assert!(!bad.agent_dock_autohide);
    }

    #[test]
    fn size_is_clamped_on_read() {
        for (raw, want) in [
            (0, 70),
            (69, 70),
            (70, 70),
            (100, 100),
            (140, 140),
            (141, 140),
            (9999, 140),
        ] {
            let p: DockPrefs =
                serde_json::from_str(&format!(r#"{{"agent_dock_size": {raw}}}"#)).unwrap();
            assert_eq!(p.agent_dock_size, want, "raw {raw}");
        }
    }

    #[test]
    fn scale_is_the_size_percent() {
        let mut p = DockPrefs::default();
        assert_eq!(p.scale(), 1.0);
        p.agent_dock_size = 70;
        assert!((p.scale() - 0.7).abs() < 1e-6);
        p.agent_dock_size = 5000;
        assert!((p.scale() - 1.4).abs() < 1e-6);
    }

    #[test]
    fn a_specific_display_and_offsets_round_trip() {
        let a = display("uuid-a", 0.);
        let b = display("uuid-b", 1440.);
        let all = [a.clone(), b.clone()];
        let mut p = DockPrefs {
            agent_dock: true,
            agent_dock_display: DisplayChoice::Specific(b.key.clone()),
            agent_dock_edge: Edge::Left,
            agent_dock_size: 120,
            ..Default::default()
        };
        p.save_offset(&all, &a, 0.25);
        p.save_offset(&all, &b, 0.75);
        let json = serde_json::to_string(&p).unwrap();
        let back: DockPrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.offset_for(&all, &a), 0.25);
        assert_eq!(back.offset_for(&all, &b), 0.75);
    }

    #[test]
    fn reset_position_clears_only_the_current_display() {
        let a = display("uuid-a", 0.);
        let b = display("uuid-b", 1440.);
        let all = [a.clone(), b.clone()];
        let mut p = DockPrefs::default();
        p.save_offset(&all, &a, 0.25);
        p.save_offset(&all, &b, 0.75);
        p.reset_position(&all, &a);
        assert_eq!(p.offset_for(&all, &a), 0.5);
        assert_eq!(p.offset_for(&all, &b), 0.75);
    }

    #[test]
    fn dev_builds_default_to_the_left_edge() {
        assert_eq!(default_edge_for_build(true), Edge::Left);
        assert_eq!(default_edge_for_build(false), Edge::Right);
    }

    #[test]
    fn the_dock_is_off_by_default() {
        assert!(!DockPrefs::default().agent_dock);
        assert!(!crate::settings::Preferences::default().dock.agent_dock);
    }

    #[test]
    fn display_choices_round_trip_through_the_select_values() {
        let a = display("uuid-a", 0.);
        let b = display("uuid-b", 1440.);
        let all = [
            DisplayInfo { id: 0, ..a.clone() },
            DisplayInfo { id: 1, ..b.clone() },
        ];
        let values: Vec<String> = display_options(&DisplayChoice::Follow, &all)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(values, ["follow", "main", "display:0", "display:1"]);
        for choice in [
            DisplayChoice::Follow,
            DisplayChoice::Main,
            DisplayChoice::Specific(b.key.clone()),
        ] {
            let value = display_value(&choice, &all);
            assert_eq!(display_from_value(&value, &all), Some(choice));
        }
        assert_eq!(display_from_value("display:9", &all), None);
        assert_eq!(display_from_value("nonsense", &all), None);
    }

    #[test]
    fn a_saved_display_that_is_gone_keeps_its_own_entry() {
        let a = display("uuid-a", 0.);
        let gone = display("uuid-gone", 5000.);
        let choice = DisplayChoice::Specific(gone.key.clone());
        let options = display_options(&choice, std::slice::from_ref(&a));
        assert_eq!(options.last().unwrap().0, "saved");
        assert_eq!(display_value(&choice, std::slice::from_ref(&a)), "saved");
        assert_eq!(display_from_value("saved", std::slice::from_ref(&a)), None);
        // A connected one adds no extra entry.
        assert!(
            display_options(
                &DisplayChoice::Specific(a.key.clone()),
                std::slice::from_ref(&a)
            )
            .iter()
            .all(|(v, _)| v != "saved")
        );
    }

    #[test]
    fn reset_current_position_clears_the_display_the_dock_is_on() {
        let a = DisplayInfo {
            id: 0,
            ..display("uuid-a", 0.)
        };
        let b = DisplayInfo {
            id: 1,
            ..display("uuid-b", 1440.)
        };
        let all = [a.clone(), b.clone()];
        let mut p = DockPrefs::default();
        p.save_offset(&all, &a, 0.25);
        p.save_offset(&all, &b, 0.75);
        // Follow with the main window on b: b is reset, a is kept.
        p.reset_current_position(&all, Some(1));
        assert_eq!(p.offset_for(&all, &b), 0.5);
        assert_eq!(p.offset_for(&all, &a), 0.25);
        // Main display: a (the primary).
        p.agent_dock_display = DisplayChoice::Main;
        p.reset_current_position(&all, Some(1));
        assert_eq!(p.offset_for(&all, &a), 0.5);
        // No displays: nothing happens.
        p.reset_current_position(&[], None);
    }

    #[test]
    fn the_tray_title_follows_the_preference() {
        assert_eq!(tray_title(false), "Show Agent Dock");
        assert_eq!(tray_title(true), "Hide Agent Dock");
        let mut prefs = DockPrefs::default();
        assert!(prefs.toggled());
        prefs.agent_dock = prefs.toggled();
        assert_eq!(tray_title(prefs.agent_dock), "Hide Agent Dock");
        assert!(!prefs.toggled());
    }

    #[test]
    fn the_dock_fields_sit_flat_in_the_preferences_and_old_blobs_load() {
        use crate::settings::Preferences;
        let old: Preferences = serde_json::from_str(r#"{"sounds":false}"#).unwrap();
        assert!(!old.dock.agent_dock);
        assert_eq!(old.dock.agent_dock_size, SIZE_DEFAULT);
        let mut on = Preferences::default();
        on.dock.agent_dock = true;
        let json = serde_json::to_value(&on).unwrap();
        assert_eq!(json["agent_dock"], serde_json::Value::Bool(true));
        let back: Preferences = serde_json::from_value(json).unwrap();
        assert!(back.dock.agent_dock);
        let bad: Preferences = serde_json::from_str(r#"{"agent_dock":"yes"}"#).unwrap();
        assert!(!bad.dock.agent_dock);
    }
}
