//! Choosing the display (spec 7.1) and per-display offsets (7.4). Pure data.
use super::placement::{DEFAULT_OFFSET, Rect, clamp_offset};
use serde::{Deserialize, Serialize};

pub(crate) type DisplayId = u32;

/// At most this many saved offsets; the oldest are dropped.
pub(crate) const MAX_OFFSETS: usize = 16;

/// Recognises a display across unplug and replug. The uuid can be missing
/// (the platform call can fail), so the bounds always travel with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct DisplayKey {
    pub uuid: Option<String>,
    pub bounds: Rect,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DisplayChoice {
    /// The display that holds the main zptah window.
    #[default]
    Follow,
    /// The primary display (the menu bar display on macOS).
    Main,
    Specific(DisplayKey),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DisplayInfo {
    pub id: DisplayId,
    pub key: DisplayKey,
    pub bounds: Rect,
    /// The work area: excludes the menu bar and the Dock.
    pub visible_bounds: Rect,
    pub primary: bool,
}

fn primary(displays: &[DisplayInfo]) -> Option<DisplayId> {
    displays
        .iter()
        .find(|d| d.primary)
        .or_else(|| displays.first())
        .map(|d| d.id)
}

fn follow_main(displays: &[DisplayInfo], main_display: Option<DisplayId>) -> Option<DisplayId> {
    main_display
        .filter(|id| displays.iter().any(|d| d.id == *id))
        .or_else(|| primary(displays))
}

/// The display with the same uuid, else the one display whose bounds equal
/// the key's. Two displays with the same bounds (mirroring) match neither.
pub(crate) fn match_key<'a>(
    key: &DisplayKey,
    displays: &'a [DisplayInfo],
) -> Option<&'a DisplayInfo> {
    if let Some(uuid) = &key.uuid
        && let Some(d) = displays
            .iter()
            .find(|d| d.key.uuid.as_deref() == Some(uuid.as_str()))
    {
        return Some(d);
    }
    let mut same_bounds = displays.iter().filter(|d| d.key.bounds == key.bounds);
    match (same_bounds.next(), same_bounds.next()) {
        (Some(d), None) => Some(d),
        _ => None,
    }
}

/// Where the dock goes. `main_display` is the display of the main window, or
/// `None` when there is no main window. A specific display that is not
/// connected gives the follow-main result; the caller keeps the saved choice
/// so the dock returns with the display. `None` only when there are no
/// displays at all.
pub(crate) fn resolve_display(
    choice: &DisplayChoice,
    displays: &[DisplayInfo],
    main_display: Option<DisplayId>,
) -> Option<DisplayId> {
    match choice {
        DisplayChoice::Follow => follow_main(displays, main_display),
        DisplayChoice::Main => primary(displays),
        DisplayChoice::Specific(key) => match_key(key, displays)
            .map(|d| d.id)
            .or_else(|| follow_main(displays, main_display)),
    }
}

// ---- Per-display offsets (7.4) ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct DisplayOffset {
    pub key: DisplayKey,
    pub offset: f32,
}

fn uuid_connected(uuid: &Option<String>, displays: &[DisplayInfo]) -> bool {
    uuid.as_ref()
        .is_some_and(|u| displays.iter().any(|d| d.key.uuid.as_ref() == Some(u)))
}

/// The entry for `current`: (1) the same uuid, (2) the same bounds among
/// entries whose uuid is not connected, and only when those bounds identify
/// exactly one connected display (an entry whose bounds match two displays
/// picks neither). The newest matching entry wins.
fn find_entry(
    entries: &[DisplayOffset],
    displays: &[DisplayInfo],
    current: &DisplayInfo,
) -> Option<usize> {
    if let Some(uuid) = &current.key.uuid
        && let Some(i) = entries
            .iter()
            .rposition(|e| e.key.uuid.as_ref() == Some(uuid))
    {
        return Some(i);
    }
    entries.iter().rposition(|e| {
        !uuid_connected(&e.key.uuid, displays)
            && e.key.bounds == current.key.bounds
            && displays
                .iter()
                .filter(|d| d.key.bounds == e.key.bounds)
                .count()
                == 1
    })
}

/// The saved offset of `current`, or the default 0.5.
pub(crate) fn lookup_offset(
    entries: &[DisplayOffset],
    displays: &[DisplayInfo],
    current: &DisplayInfo,
) -> f32 {
    find_entry(entries, displays, current)
        .map(|i| clamp_offset(entries[i].offset))
        .unwrap_or(DEFAULT_OFFSET)
}

/// Saves `offset` for `current`. The entry becomes the newest and carries the
/// display's current key; entries of unplugged displays are kept and the
/// oldest beyond `MAX_OFFSETS` are dropped.
pub(crate) fn set_offset(
    entries: &mut Vec<DisplayOffset>,
    displays: &[DisplayInfo],
    current: &DisplayInfo,
    offset: f32,
) {
    if let Some(i) = find_entry(entries, displays, current) {
        entries.remove(i);
    }
    entries.push(DisplayOffset {
        key: current.key.clone(),
        offset: clamp_offset(offset),
    });
    if entries.len() > MAX_OFFSETS {
        let extra = entries.len() - MAX_OFFSETS;
        entries.drain(..extra);
    }
}

/// "Reset position": forgets the offset of the current display only.
pub(crate) fn reset_offset(
    entries: &mut Vec<DisplayOffset>,
    displays: &[DisplayInfo],
    current: &DisplayInfo,
) {
    if let Some(i) = find_entry(entries, displays, current) {
        entries.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(id: DisplayId, uuid: Option<&str>, x: f32, primary: bool) -> DisplayInfo {
        let bounds = Rect::new(x, 0., 1440., 900.);
        DisplayInfo {
            id,
            key: DisplayKey {
                uuid: uuid.map(str::to_string),
                bounds,
            },
            bounds,
            visible_bounds: Rect::new(x, 25., 1440., 805.),
            primary,
        }
    }

    fn two() -> Vec<DisplayInfo> {
        vec![
            display(1, Some("uuid-a"), 0., true),
            display(2, Some("uuid-b"), 1440., false),
        ]
    }

    #[test]
    fn follow_uses_the_main_window_display() {
        let d = two();
        assert_eq!(
            resolve_display(&DisplayChoice::Follow, &d, Some(2)),
            Some(2)
        );
    }

    #[test]
    fn main_choice_is_the_primary_display() {
        let d = two();
        assert_eq!(resolve_display(&DisplayChoice::Main, &d, Some(2)), Some(1));
    }

    #[test]
    fn no_main_window_falls_back_to_primary() {
        let d = two();
        assert_eq!(resolve_display(&DisplayChoice::Follow, &d, None), Some(1));
    }

    #[test]
    fn a_main_display_that_is_gone_falls_back_to_primary() {
        let d = two();
        assert_eq!(
            resolve_display(&DisplayChoice::Follow, &d, Some(9)),
            Some(1)
        );
    }

    #[test]
    fn no_displays_resolves_to_nothing() {
        assert_eq!(resolve_display(&DisplayChoice::Main, &[], None), None);
    }

    #[test]
    fn specific_connected_display_by_uuid() {
        let d = two();
        let choice = DisplayChoice::Specific(d[1].key.clone());
        assert_eq!(resolve_display(&choice, &d, Some(1)), Some(2));
    }

    #[test]
    fn specific_survives_a_new_display_id() {
        let mut d = two();
        let choice = DisplayChoice::Specific(d[1].key.clone());
        d[1].id = 77;
        assert_eq!(resolve_display(&choice, &d, Some(1)), Some(77));
    }

    #[test]
    fn specific_without_uuid_matches_by_bounds() {
        let d = two();
        let choice = DisplayChoice::Specific(DisplayKey {
            uuid: None,
            bounds: d[1].key.bounds,
        });
        assert_eq!(resolve_display(&choice, &d, Some(1)), Some(2));
    }

    #[test]
    fn specific_with_a_new_uuid_matches_by_bounds() {
        let d = two();
        let choice = DisplayChoice::Specific(DisplayKey {
            uuid: Some("uuid-old".into()),
            bounds: d[1].key.bounds,
        });
        assert_eq!(resolve_display(&choice, &d, Some(1)), Some(2));
    }

    #[test]
    fn specific_disconnected_follows_main_and_keeps_the_choice() {
        let d = vec![display(1, Some("uuid-a"), 0., true)];
        let choice = DisplayChoice::Specific(DisplayKey {
            uuid: Some("uuid-gone".into()),
            bounds: Rect::new(1440., 0., 1920., 1080.),
        });
        let saved = choice.clone();
        assert_eq!(resolve_display(&choice, &d, Some(1)), Some(1));
        assert_eq!(resolve_display(&choice, &d, None), Some(1));
        assert_eq!(choice, saved);
    }

    #[test]
    fn specific_with_ambiguous_bounds_matches_nothing() {
        let d = vec![
            display(1, Some("uuid-a"), 0., true),
            display(2, Some("uuid-b"), 0., false),
            display(3, Some("uuid-c"), 5000., false),
        ];
        let choice = DisplayChoice::Specific(DisplayKey {
            uuid: None,
            bounds: d[0].key.bounds,
        });
        assert_eq!(resolve_display(&choice, &d, Some(3)), Some(3));
    }

    #[test]
    fn choice_serializes_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&DisplayChoice::Follow).unwrap(),
            "\"follow\""
        );
        assert_eq!(
            serde_json::to_string(&DisplayChoice::Main).unwrap(),
            "\"main\""
        );
        let d = two();
        let choice = DisplayChoice::Specific(d[1].key.clone());
        let back: DisplayChoice =
            serde_json::from_str(&serde_json::to_string(&choice).unwrap()).unwrap();
        assert_eq!(back, choice);
    }

    // ---- offsets ----

    fn entry(uuid: Option<&str>, x: f32, offset: f32) -> DisplayOffset {
        DisplayOffset {
            key: display(0, uuid, x, false).key,
            offset,
        }
    }

    #[test]
    fn unknown_display_gets_the_default() {
        let d = two();
        assert_eq!(lookup_offset(&[], &d, &d[0]), 0.5);
    }

    #[test]
    fn lookup_by_uuid() {
        let d = two();
        let entries = vec![
            entry(Some("uuid-a"), 0., 0.2),
            entry(Some("uuid-b"), 1440., 0.8),
        ];
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.2);
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.8);
    }

    #[test]
    fn uuid_wins_over_bounds() {
        let d = two();
        // The entry for uuid-b has the bounds of display a; uuid still wins.
        let entries = vec![entry(Some("uuid-b"), 0., 0.9)];
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.9);
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.5);
    }

    #[test]
    fn lookup_by_bounds_when_the_uuid_is_new() {
        let d = two();
        let entries = vec![entry(Some("uuid-old"), 1440., 0.3)];
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.3);
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.5);
    }

    #[test]
    fn lookup_by_bounds_for_an_entry_without_uuid() {
        let d = two();
        let entries = vec![entry(None, 1440., 0.4)];
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.4);
    }

    #[test]
    fn an_entry_whose_uuid_is_connected_is_not_matched_by_bounds() {
        let d = two();
        // uuid-b is connected at x=1440; this entry claims the bounds of a.
        let entries = vec![entry(Some("uuid-b"), 0., 0.9)];
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.5);
    }

    #[test]
    fn an_entry_whose_bounds_match_two_displays_picks_neither() {
        let d = vec![
            display(1, Some("uuid-a"), 0., true),
            display(2, Some("uuid-b"), 0., false),
        ];
        let entries = vec![entry(Some("uuid-old"), 0., 0.9)];
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.5);
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.5);
    }

    #[test]
    fn set_offset_adds_then_updates_the_same_entry() {
        let d = two();
        let mut entries = Vec::new();
        set_offset(&mut entries, &d, &d[0], 0.1);
        set_offset(&mut entries, &d, &d[1], 0.7);
        set_offset(&mut entries, &d, &d[0], 0.3);
        assert_eq!(entries.len(), 2);
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.3);
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.7);
    }

    #[test]
    fn set_offset_refreshes_the_key_of_a_recognised_display() {
        let d = two();
        let mut entries = vec![entry(Some("uuid-old"), 1440., 0.3)];
        set_offset(&mut entries, &d, &d[1], 0.6);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key.uuid.as_deref(), Some("uuid-b"));
        assert_eq!(entries[0].offset, 0.6);
    }

    #[test]
    fn set_offset_clamps() {
        let d = two();
        let mut entries = Vec::new();
        set_offset(&mut entries, &d, &d[0], 4.);
        assert_eq!(entries[0].offset, 1.);
    }

    #[test]
    fn the_list_is_capped_at_16_dropping_the_oldest() {
        let d = two();
        let mut entries = Vec::new();
        for i in 0..20 {
            let uuid = format!("uuid-{i}");
            let current = display(1, Some(&uuid), 5000. + i as f32 * 10., false);
            set_offset(&mut entries, &d, &current, 0.1);
        }
        assert_eq!(entries.len(), 16);
        assert_eq!(entries[0].key.uuid.as_deref(), Some("uuid-4"));
        assert_eq!(entries[15].key.uuid.as_deref(), Some("uuid-19"));
    }

    #[test]
    fn entries_of_unplugged_displays_are_kept() {
        let d = two();
        let mut entries = vec![entry(Some("uuid-gone"), 9000., 0.9)];
        set_offset(&mut entries, &d, &d[0], 0.2);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key.uuid.as_deref(), Some("uuid-gone"));
    }

    #[test]
    fn reset_clears_only_the_current_display() {
        let d = two();
        let mut entries = vec![
            entry(Some("uuid-a"), 0., 0.2),
            entry(Some("uuid-b"), 1440., 0.8),
        ];
        reset_offset(&mut entries, &d, &d[0]);
        assert_eq!(entries.len(), 1);
        assert_eq!(lookup_offset(&entries, &d, &d[0]), 0.5);
        assert_eq!(lookup_offset(&entries, &d, &d[1]), 0.8);
    }

    #[test]
    fn reset_of_an_unknown_display_changes_nothing() {
        let d = two();
        let mut entries = vec![entry(Some("uuid-b"), 1440., 0.8)];
        reset_offset(&mut entries, &d, &d[0]);
        assert_eq!(entries.len(), 1);
    }
}
