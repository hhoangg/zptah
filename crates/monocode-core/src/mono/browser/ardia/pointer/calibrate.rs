//! Run-time calibration of the coordinate map and the verify-after-move check
//! (design spec sections 6.0 and 6.5).
//!
//! The map from CSS pixels to what `mouse` takes is measured, never assumed: the gate moves the
//! pointer to a probe, reads the deepest `:hover` element, and compares it EXACTLY with the element
//! `elementsFromPoint` returned for the same CSS point. A child or a parent is a mismatch.
use std::collections::HashMap;

use super::adapter::PointerError;
use super::coord::{candidates, CoordMap, CssPoint, DevicePoint, MapKind, Rect};
use super::resolve::{hover_matches, same_identity, PointInfo, Probe, ProbeSet, ViewState};

/// The side of the largest probe, in CSS px.
pub const MAX_PROBE_SIDE: f64 = 120.0;
/// The largest share of the viewport a probe may cover.
pub const MAX_PROBE_AREA_SHARE: f64 = 0.02;
/// The least space between two probes, in CSS px.
pub const MIN_PROBE_GAP: f64 = 40.0;
/// Probes used for one calibration.
const MAX_PROBES: usize = 3;
/// Probes needed.
const MIN_PROBES: usize = 2;

/// What the calibration needs from the page and from Ardia (a fake in tests).
pub trait PointerIo {
    /// Runs `PROBE_SCRIPT`.
    fn probes(&mut self) -> Result<ProbeSet, PointerError>;
    /// Runs `POINT_SCRIPT` for a CSS point.
    fn resolve(&mut self, p: CssPoint) -> Result<PointInfo, PointerError>;
    /// Sends `mouse move` alone.
    fn move_to(&mut self, p: DevicePoint) -> Result<(), PointerError>;
    /// Runs `HOVER_SCRIPT`: the path of the deepest `:hover` element.
    fn hover_path(&mut self) -> Result<Option<String>, PointerError>;
}

/// A measured coordinate map for one tab at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    pub map: CoordMap,
    pub kind: MapKind,
    /// The view the map was measured for.
    pub view: ViewState,
    /// A probe centre in device units, for the release that ends a stopped drag (spec section 15).
    pub neutral: DevicePoint,
}

/// Why calibration did not produce a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalibrationError {
    /// Fewer than two probes that tell the maps apart.
    NothingToCalibrateOn,
    /// No candidate map made `:hover` land on every probe. The feature is off for the tab.
    NoMapMatches,
    /// A step failed.
    Io(PointerError),
}

impl std::fmt::Display for CalibrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingToCalibrateOn => write!(f, "this page has nothing to calibrate on"),
            Self::NoMapMatches => write!(
                f,
                "zptah could not match the pointer to the page (hover did not land where expected), so coordinate actions are off for this tab"
            ),
            Self::Io(e) => write!(f, "pointer calibration failed: {e}"),
        }
    }
}

impl std::error::Error for CalibrationError {}

impl From<PointerError> for CalibrationError {
    fn from(e: PointerError) -> Self {
        Self::Io(e)
    }
}

/// Probe size and place rules, re-checked here although the script filters too.
fn probe_fits(p: &Probe, view: &ViewState) -> bool {
    let r = p.rect;
    r.w > 0.0
        && r.h > 0.0
        && r.w <= MAX_PROBE_SIDE
        && r.h <= MAX_PROBE_SIDE
        && r.w * r.h <= MAX_PROBE_AREA_SHARE * view.inner_w * view.inner_h
        && r.x >= 0.0
        && r.y >= 0.0
        && r.right() <= view.inner_w
        && r.bottom() <= view.inner_h
        && r.contains(p.centre)
}

/// Whether a wrong mapping would also hit the probe. Whatever the real map is, trying another
/// candidate lands the pointer at `real.invert(tried.apply(centre))`; if that is inside the probe's
/// own rect the probe cannot tell the two apart.
fn discriminates(p: &Probe, maps: &[(MapKind, CoordMap)]) -> bool {
    maps.iter().all(|(real_kind, real)| {
        maps.iter()
            .filter(|(k, _)| k != real_kind)
            .all(|(_, tried)| !p.rect.contains(real.invert(tried.apply(p.centre))))
    })
}

/// The probes calibration can use: they fit, are far enough apart and tell the maps apart.
fn usable_probes(set: &ProbeSet, maps: &[(MapKind, CoordMap)]) -> Vec<Probe> {
    let mut kept: Vec<Probe> = Vec::new();
    for p in &set.probes {
        let apart = kept.iter().all(|k| apart_enough(&k.rect, &p.rect));
        if kept.len() < MAX_PROBES && probe_fits(p, &set.view) && apart && discriminates(p, maps) {
            kept.push(p.clone());
        }
    }
    kept
}

fn apart_enough(a: &Rect, b: &Rect) -> bool {
    a.gap(b) >= MIN_PROBE_GAP
}

/// Whether, under `map`, the pointer lands exactly on every probe.
fn map_matches<I: PointerIo>(
    io: &mut I,
    probes: &[Probe],
    map: &CoordMap,
) -> Result<bool, CalibrationError> {
    for p in probes {
        io.move_to(map.apply(p.centre))?;
        let hover = io.hover_path()?;
        let info = io.resolve(p.centre)?;
        let Some(top) = info.top.as_ref() else {
            return Ok(false);
        };
        if top.path != p.path || !hover_matches(&top.path, hover.as_deref()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Spec 6.0, steps 1 to 4: pick probes, drop the ones a wrong map would also hit, try the
/// candidate maps in order (identity, device pixels, window offset) and keep the first that lands
/// exactly on every probe. Fail closed: no map, no coordinate actions.
pub fn calibrate<I: PointerIo>(io: &mut I) -> Result<Calibration, CalibrationError> {
    let set = io.probes()?;
    let maps = candidates(&set.view, set.outer);
    let probes = usable_probes(&set, &maps);
    if probes.len() < MIN_PROBES {
        return Err(CalibrationError::NothingToCalibrateOn);
    }
    for (kind, map) in maps {
        if map_matches(io, &probes, &map)? {
            return Ok(Calibration {
                map,
                kind,
                view: set.view.clone(),
                neutral: map.apply(probes[0].centre),
            });
        }
    }
    Err(CalibrationError::NoMapMatches)
}

/// The calibrations of a run, one per tab.
#[derive(Debug, Default)]
pub struct CalibrationCache {
    by_tab: HashMap<String, Calibration>,
}

impl CalibrationCache {
    pub fn insert(&mut self, tab: &str, calibration: Calibration) {
        self.by_tab.insert(tab.to_string(), calibration);
    }
    pub fn forget(&mut self, tab: &str) {
        self.by_tab.remove(tab);
    }
    /// The tab's calibration, only while `devicePixelRatio`, `innerWidth` and `innerHeight` are
    /// what it was measured for (spec 6.0, "again whenever ...").
    pub fn valid_for(&self, tab: &str, view: &ViewState) -> Option<&Calibration> {
        let c = self.by_tab.get(tab)?;
        (c.view.dpr == view.dpr
            && c.view.inner_w == view.inner_w
            && c.view.inner_h == view.inner_h)
            .then_some(c)
    }
}

/// Why the check after the move failed. Both say the same to the Mono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyFailure {
    /// The element, the chain or the view changed since the check before the card.
    Changed,
    /// `:hover` is not exactly the resolved element (a child, a parent or nothing).
    HoverMismatch,
}

impl std::fmt::Display for VerifyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the element changed, take a new snapshot")
    }
}

impl std::error::Error for VerifyFailure {}

/// Spec 6.5 step 4 (and 6.0 step 3): after the move the chain and identity must equal the earlier
/// resolve, and the deepest `:hover` element must be exactly the resolved top element.
pub fn verify_after_move(
    before: &PointInfo,
    after: &PointInfo,
    hover: Option<&str>,
) -> Result<(), VerifyFailure> {
    if !same_identity(before, after) {
        return Err(VerifyFailure::Changed);
    }
    let top = after.top.as_ref().ok_or(VerifyFailure::Changed)?;
    if hover_matches(&top.path, hover) {
        Ok(())
    } else {
        Err(VerifyFailure::HoverMismatch)
    }
}
