//! Points and the per-tab coordinate map (design spec section 6.0).
//!
//! Tool parameters are CSS pixels of the layout viewport ([`CssPoint`]). `ardia browse mouse` may
//! want something else ([`DevicePoint`]); the gate converts through a [`CoordMap`] it measured by
//! calibration, never one it assumed.
use super::adapter::PointerError;
use super::resolve::ViewState;

/// A point in CSS pixels of the layout viewport (what `elementsFromPoint` takes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CssPoint {
    pub x: f64,
    pub y: f64,
}

/// A point in whatever unit `ardia browse mouse` takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevicePoint {
    pub x: f64,
    pub y: f64,
}

/// A rectangle in CSS pixels of the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn centre(&self) -> CssPoint {
        CssPoint {
            x: self.x + self.w / 2.0,
            y: self.y + self.h / 2.0,
        }
    }
    /// Half open: the left and top edges are inside, the right and bottom edges are not.
    pub fn contains(&self, p: CssPoint) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }
    /// The empty space between two boxes along their larger axis gap (0 when they overlap).
    pub fn gap(&self, other: &Rect) -> f64 {
        let dx = (self.x - other.right())
            .max(other.x - self.right())
            .max(0.0);
        let dy = (self.y - other.bottom())
            .max(other.y - self.bottom())
            .max(0.0);
        dx.max(dy)
    }
    /// The rect rounded to whole pixels, for the identity comparison.
    pub fn rounded(&self) -> [i64; 4] {
        [
            self.x.round() as i64,
            self.y.round() as i64,
            self.w.round() as i64,
            self.h.round() as i64,
        ]
    }
}

/// Which convention a [`CoordMap`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapKind {
    /// `mouse` takes CSS pixels.
    Identity,
    /// `mouse` takes device pixels (CSS pixels times `devicePixelRatio`).
    DevicePixels,
    /// `mouse` takes window coordinates (CSS pixels plus the window chrome).
    WindowOffset,
}

/// `device = css * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoordMap {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl CoordMap {
    pub fn identity() -> Self {
        Self {
            scale: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }
    pub fn device_pixels(dpr: f64) -> Self {
        Self {
            scale: dpr,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }
    /// The chrome around the viewport: half the width difference on the left, the whole height
    /// difference on top (the toolbar), never negative.
    pub fn window_offset(outer_w: f64, outer_h: f64, inner_w: f64, inner_h: f64) -> Self {
        Self {
            scale: 1.0,
            offset_x: ((outer_w - inner_w).max(0.0)) / 2.0,
            offset_y: (outer_h - inner_h).max(0.0),
        }
    }
    pub fn apply(&self, p: CssPoint) -> DevicePoint {
        DevicePoint {
            x: p.x * self.scale + self.offset_x,
            y: p.y * self.scale + self.offset_y,
        }
    }
    /// Where a device point lands in CSS pixels, if this map is the real one.
    pub fn invert(&self, p: DevicePoint) -> CssPoint {
        CssPoint {
            x: (p.x - self.offset_x) / self.scale,
            y: (p.y - self.offset_y) / self.scale,
        }
    }
}

/// The maps calibration tries, in order: identity, device pixels, window offset. A map that equals
/// identity (`devicePixelRatio` 1, no chrome) is left out, since it could never be told apart.
/// `outer` is `(outerWidth, outerHeight)` from the calibration script, when it could read them.
pub fn candidates(view: &ViewState, outer: Option<(f64, f64)>) -> Vec<(MapKind, CoordMap)> {
    let mut maps = vec![(MapKind::Identity, CoordMap::identity())];
    if view.dpr.is_finite() && view.dpr > 0.0 && (view.dpr - 1.0).abs() > 1e-6 {
        maps.push((MapKind::DevicePixels, CoordMap::device_pixels(view.dpr)));
    }
    if let Some((ow, oh)) = outer {
        let m = CoordMap::window_offset(ow, oh, view.inner_w, view.inner_h);
        if m.offset_x > 0.0 || m.offset_y > 0.0 {
            maps.push((MapKind::WindowOffset, m));
        }
    }
    maps
}

/// Validates a tool's `x` and `y`: finite numbers inside the viewport (`0..inner`, exclusive).
pub fn css_point(x: f64, y: f64, view: &ViewState) -> Result<CssPoint, PointerError> {
    if !x.is_finite() || !y.is_finite() {
        return Err(PointerError::BadNumber(
            "x and y must be finite numbers".into(),
        ));
    }
    if x < 0.0 || y < 0.0 || x >= view.inner_w || y >= view.inner_h {
        return Err(PointerError::OutsideViewport);
    }
    Ok(CssPoint { x, y })
}
