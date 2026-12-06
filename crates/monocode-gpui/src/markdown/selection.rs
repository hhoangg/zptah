//! Select the rendered text, retaining byte anchors instead of shaped history.
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, MouseButton, Pixels, Point, SharedString, TextLayout, Window, div, prelude::*, px,
    size,
};
use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Position {
    pub(crate) row: (usize, usize),
    pub(crate) byte: usize,
}
#[derive(Clone, Copy)]
pub(crate) enum Granularity {
    Character,
    Word,
    Paragraph,
}
pub(crate) struct Drag {
    pub(crate) origin: Point<Pixels>,
    pub(crate) anchor: Range<Position>,
    pub(crate) granularity: Granularity,
    pub(crate) moved: bool,
    /// Pressed outside any text run: the anchor is resolved to the nearest
    /// text position once the pointer starts dragging, so a plain click on
    /// a margin, gap or control selects nothing.
    pub(crate) pending: bool,
}
#[derive(Default)]
pub(crate) struct State {
    pub(crate) anchor: Option<Position>,
    pub(crate) head: Option<Position>,
    pub(crate) response: usize,
    pub(crate) quote: bool,
    pub(crate) drag: Option<Drag>,
    pub(crate) menu: Option<Point<Pixels>>,
    pub(crate) layouts: HashMap<((usize, usize), usize, usize), Fragment>,
}
pub(crate) struct Fragment {
    pub(crate) row: (usize, usize),
    pub(crate) response: usize,
    pub(crate) offset: usize,
    pub(crate) quote: bool,
    pub(crate) text: SharedString,
    pub(crate) row_text: SharedString,
    pub(crate) layout: TextLayout,
}
/// The text position closest to `point`, as a browser resolves a press
/// beside the text: the nearest run vertically, then the line and character
/// under the point (a line's start or end when the point lies left or right
/// of it, the run's start or end when the point lies above or below it).
pub(crate) fn nearest(
    layouts: &HashMap<((usize, usize), usize, usize), Fragment>,
    response: Option<usize>,
    point: Point<Pixels>,
) -> Option<(&Fragment, usize)> {
    let fragment = layouts
        .values()
        .filter(|f| response.is_none_or(|r| f.response == r))
        .min_by(|a, b| {
            let distance = |f: &Fragment| {
                let bounds = f.layout.bounds();
                let dx = (bounds.left() - point.x)
                    .max(px(0.))
                    .max(point.x - bounds.right());
                let dy = (bounds.top() - point.y)
                    .max(px(0.))
                    .max(point.y - bounds.bottom());
                f32::from(dy) * 10000. + f32::from(dx)
            };
            distance(a)
                .total_cmp(&distance(b))
                // Deterministic among equals: the earlier text wins.
                .then((a.row, a.offset).cmp(&(b.row, b.offset)))
        })?;
    // Inside the run's vertical span this resolves the line under the
    // point; above or below it, the run's start or end. So a drag that
    // leaves the text vertically keeps boundary semantics (through the end
    // of the last line, or back to the start of the first), and a point in
    // the gap between two runs falls to the nearer run's edge.
    let byte = fragment
        .layout
        .index_for_position(point)
        .unwrap_or_else(|ix| ix);
    Some((fragment, byte))
}
/// The selection state of one selectable surface: the transcript, or any
/// other view that renders Markdown rows (the notes preview).
#[derive(Clone, Default)]
pub(crate) struct Selection(pub(crate) Rc<RefCell<State>>);
/// Runs after a press on a text run: focuses the owning view so Copy and
/// Escape reach it, and asks it to redraw.
pub(crate) type Pressed = Rc<dyn Fn(&mut Window, &mut App)>;
#[derive(Clone)]
pub(crate) struct TextSelection {
    pub(crate) state: Selection,
    pub(crate) pressed: Pressed,
    pub(crate) row: (usize, usize),
    pub(crate) response: usize,
    pub(crate) offset: usize,
    pub(crate) quote: bool,
    pub(crate) row_text: Option<SharedString>,
    pub(crate) cursor: gpui::CursorStyle,
}
impl Selection {
    pub(crate) fn hide_menu(&self) {
        let mut state = self.0.borrow_mut();
        state.menu = None;
        state.drag = None;
    }
    /// A left press that no text run claimed (a margin, the gap between
    /// lines or blocks, beside a short line). Arms a pending drag; the
    /// selection starts at the nearest text once the pointer moves.
    pub(crate) fn press_outside(&self, event: &gpui::MouseDownEvent) {
        if self.dragging() {
            // A text run already started a selection for this press.
            return;
        }
        self.clear();
        if event.click_count != 1 || event.modifiers.shift {
            return;
        }
        let origin = Position {
            row: (0, 0),
            byte: 0,
        };
        self.0.borrow_mut().drag = Some(Drag {
            origin: event.position,
            anchor: origin..origin,
            granularity: Granularity::Character,
            moved: false,
            pending: true,
        });
    }
    /// A margin press is waiting for the pointer to move.
    pub(crate) fn pending(&self) -> bool {
        self.0
            .borrow()
            .drag
            .as_ref()
            .is_some_and(|drag| drag.pending)
    }
    pub(crate) fn active(&self) -> bool {
        let state = self.0.borrow();
        state.drag.is_some() || state.menu.is_some() || state.anchor != state.head
    }
    #[cfg(test)]
    pub(crate) fn mark_for_test(&self) {
        let mut state = self.0.borrow_mut();
        state.anchor = Some(Position {
            row: (0, 0),
            byte: 0,
        });
        state.head = Some(Position {
            row: (0, 0),
            byte: 3,
        });
    }
    pub(crate) fn clear(&self) {
        let mut state = self.0.borrow_mut();
        state.anchor = None;
        state.head = None;
        state.drag = None;
        state.menu = None;
        state.layouts.clear();
    }
    pub(crate) fn begin_frame(&self) {
        self.0.borrow_mut().layouts.clear();
    }
    pub(crate) fn dragging(&self) -> bool {
        self.0.borrow().drag.is_some()
    }
    /// Select from the start of `first` to `end` bytes into `last`, within
    /// one response (a document has a single one).
    pub(crate) fn select_rows(
        &self,
        response: usize,
        first: (usize, usize),
        last: (usize, usize),
        end: usize,
    ) {
        let mut state = self.0.borrow_mut();
        state.response = response;
        state.anchor = Some(Position {
            row: first,
            byte: 0,
        });
        state.head = Some(Position {
            row: last,
            byte: end,
        });
        state.drag = None;
        state.menu = None;
    }
    /// The selected text of `rows` (key, response, selectable text), in order.
    pub(crate) fn text_of(
        &self,
        rows: impl IntoIterator<Item = ((usize, usize), usize, String)>,
    ) -> Option<String> {
        let state = self.0.borrow();
        let (a, b) = (state.anchor?, state.head?);
        if a == b {
            return None;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        let mut parts = Vec::new();
        for (key, response, text) in rows {
            if key < a.row || key > b.row || response != state.response {
                continue;
            }
            let start = if key == a.row { snap(&text, a.byte) } else { 0 };
            let end = if key == b.row {
                snap(&text, b.byte)
            } else {
                text.len()
            };
            if start <= end {
                parts.push(text[start..end].to_owned())
            }
        }
        let text = parts.join("\n").trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
    /// Extend a drag to `point`, as the transcript's `move_selection` does.
    /// True when the selection changed and the view should redraw.
    pub(crate) fn drag_to(&self, point: Point<Pixels>, pressed: bool) -> bool {
        let mut state = self.0.borrow_mut();
        let Some(drag) = state.drag.as_mut() else {
            return false;
        };
        if !pressed {
            state.drag = None;
            return false;
        }
        if !drag.moved {
            let delta = point - drag.origin;
            if delta.x.abs().max(delta.y.abs()) < px(3.) {
                return false;
            }
            drag.moved = true;
        }
        let started = drag.pending;
        if started {
            let origin = drag.origin;
            let Some((fragment, byte)) = nearest(&state.layouts, None, origin) else {
                return false;
            };
            let at = Position {
                row: fragment.row,
                byte: snap(&fragment.row_text, fragment.offset + byte),
            };
            let (response, quote) = (fragment.response, fragment.quote);
            let drag = state.drag.as_mut().unwrap();
            drag.pending = false;
            drag.anchor = at..at;
            state.response = response;
            state.quote = quote;
            state.anchor = Some(at);
            state.head = Some(at);
            state.menu = None;
        }
        let drag = state.drag.as_ref().unwrap();
        let (anchor, granularity, response) =
            (drag.anchor.clone(), drag.granularity, state.response);
        let Some((fragment, byte)) = nearest(&state.layouts, Some(response), point) else {
            return false;
        };
        let range = unit(&fragment.row_text, fragment.offset + byte, granularity);
        let row = fragment.row;
        let (start, end) = (
            Position {
                row,
                byte: range.start,
            },
            Position {
                row,
                byte: range.end,
            },
        );
        let (anchor, head) = if start < anchor.start {
            (anchor.end, start)
        } else {
            (anchor.start, end)
        };
        if state.anchor == Some(anchor) && state.head == Some(head) {
            return started;
        }
        state.anchor = Some(anchor);
        state.head = Some(head);
        true
    }
    /// End a drag. True when one was in progress.
    pub(crate) fn finish_drag(&self) -> bool {
        self.0.borrow_mut().drag.take().is_some()
    }
    pub(crate) fn range(
        &self,
        row: (usize, usize),
        response: usize,
        offset: usize,
        len: usize,
    ) -> Range<usize> {
        let s = self.0.borrow();
        let (Some(a), Some(b)) = (s.anchor, s.head) else {
            return 0..0;
        };
        if response != s.response {
            return 0..0;
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if row < a.row || row > b.row {
            return 0..0;
        }
        let start = if row == a.row {
            a.byte.saturating_sub(offset).min(len)
        } else {
            0
        };
        let end = if row == b.row {
            b.byte.saturating_sub(offset).min(len)
        } else {
            len
        };
        start.min(end)..end
    }
}
pub(crate) const MENU_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
/// The top centre of the selection's first line, as React anchors to the
/// range's first client rect rather than the pointer.
pub(crate) fn menu_anchor(state: &State) -> Option<Point<Pixels>> {
    let (a, b) = (state.anchor?, state.head?);
    let (start, end) = if a < b { (a, b) } else { (b, a) };
    let fragment = state.layouts.values().find(|f| {
        f.response == state.response
            && f.row == start.row
            && f.offset <= start.byte
            && start.byte < f.offset + f.text.len()
    })?;
    let top = fragment
        .layout
        .position_for_index(start.byte - fragment.offset)?;
    let right = (end.row == start.row && end.byte <= fragment.offset + fragment.text.len())
        .then(|| {
            fragment
                .layout
                .position_for_index(end.byte - fragment.offset)
        })
        .flatten()
        .filter(|p| p.y == top.y)
        .map_or(fragment.layout.bounds().right(), |p| p.x);
    Some(gpui::point((top.x + right) / 2., top.y))
}
fn snap(text: &str, byte: usize) -> usize {
    if byte >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(ix, _)| ix)
        .take_while(|ix| *ix <= byte)
        .last()
        .unwrap_or(0)
}
fn word(text: &str, byte: usize) -> Range<usize> {
    let at = if byte >= text.len() {
        text.grapheme_indices(true)
            .next_back()
            .map_or(0, |(ix, _)| ix)
    } else {
        snap(text, byte)
    };
    text.split_word_bound_indices()
        .find(|(ix, s)| *ix <= at && at < *ix + s.len())
        .map(|(ix, s)| ix..ix + s.len())
        .unwrap_or(at..at)
}
fn unit(text: &str, byte: usize, granularity: Granularity) -> Range<usize> {
    let byte = snap(text, byte);
    match granularity {
        Granularity::Character => byte..byte,
        Granularity::Word => word(text, byte),
        Granularity::Paragraph => {
            let start = text[..byte].rfind(['\n', '\t']).map_or(0, |ix| ix + 1);
            let end = text[byte..]
                .find(['\n', '\t'])
                .map_or(text.len(), |ix| byte + ix);
            start..end
        }
    }
}
impl TextSelection {
    /// A run of row `row` in a single-response surface outside the
    /// transcript. `pressed` focuses and redraws the owning view.
    pub(crate) fn new(
        state: &Selection,
        row: (usize, usize),
        pressed: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            state: state.clone(),
            pressed: Rc::new(pressed),
            row,
            response: 0,
            offset: 0,
            quote: false,
            row_text: None,
            cursor: gpui::CursorStyle::IBeam,
        }
    }
    pub(crate) fn with_text(mut self, text: SharedString) -> Self {
        self.row_text = Some(text);
        self
    }
    pub(crate) fn with_cursor(mut self, cursor: gpui::CursorStyle) -> Self {
        self.cursor = cursor;
        self
    }
    pub(crate) fn offset(&self, offset: usize) -> Self {
        let mut next = self.clone();
        next.offset += offset;
        next
    }
    pub(crate) fn has_selection(&self) -> bool {
        let state = self.state.0.borrow();
        state.anchor != state.head || state.drag.as_ref().is_some_and(|drag| drag.moved)
    }
    pub(crate) fn wrap(
        &self,
        text: SharedString,
        layout: TextLayout,
        child: AnyElement,
    ) -> AnyElement {
        let selection = self.clone();
        let click_layout = layout.clone();
        let click_text = text.clone();
        let row_text = self.row_text.clone().unwrap_or_else(|| text.clone());
        div()
            .relative()
            .cursor(self.cursor)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let byte = click_layout
                    .index_for_position(event.position)
                    .unwrap_or_else(|ix| ix);
                let byte = snap(&click_text, byte);
                let granularity = if event.click_count >= 3 {
                    Granularity::Paragraph
                } else if event.click_count == 2 {
                    Granularity::Word
                } else {
                    Granularity::Character
                };
                let range = unit(&row_text, selection.offset + byte, granularity);
                {
                    let mut state = selection.state.0.borrow_mut();
                    let start = Position {
                        row: selection.row,
                        byte: range.start,
                    };
                    let end = Position {
                        row: selection.row,
                        byte: range.end,
                    };
                    let extend = event.modifiers.shift
                        && state.anchor.is_some()
                        && state.response == selection.response;
                    let anchor = if extend {
                        let anchor = state.anchor.unwrap();
                        anchor..anchor
                    } else {
                        start..end
                    };
                    state.anchor = Some(anchor.start);
                    state.head = Some(if start < anchor.start { start } else { end });
                    state.response = selection.response;
                    state.quote = selection.quote;
                    state.drag = Some(Drag {
                        origin: event.position,
                        anchor,
                        granularity,
                        moved: false,
                        pending: false,
                    });
                    state.menu = None;
                    drop(state);
                    (selection.pressed)(window, cx);
                }
            })
            .child(SelectedText {
                context: self.clone(),
                text,
                layout,
                child,
            })
            .into_any_element()
    }
}
struct SelectedText {
    context: TextSelection,
    text: SharedString,
    layout: TextLayout,
    child: AnyElement,
}
impl IntoElement for SelectedText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for SelectedText {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
        self.context.state.0.borrow_mut().layouts.insert(
            (self.context.row, self.context.response, self.context.offset),
            Fragment {
                row: self.context.row,
                response: self.context.response,
                offset: self.context.offset,
                quote: self.context.quote,
                text: self.text.clone(),
                row_text: self
                    .context
                    .row_text
                    .clone()
                    .unwrap_or_else(|| self.text.clone()),
                layout: self.layout.clone(),
            },
        );
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let selected = self.context.state.range(
            self.context.row,
            self.context.response,
            self.context.offset,
            self.text.len(),
        );
        if !selected.is_empty() {
            let bounds = self.layout.bounds();
            let height = self.layout.line_height();
            if let (Some(a), Some(b)) = (
                self.layout.position_for_index(selected.start),
                self.layout.position_for_index(selected.end),
            ) {
                let mut y = a.y;
                while y <= b.y {
                    let left = if y == a.y { a.x } else { bounds.left() };
                    let right = if y == b.y { b.x } else { bounds.right() };
                    if right > left {
                        window.paint_quad(gpui::fill(
                            Bounds::new(gpui::point(left, y), size(right - left, height)),
                            crate::theme::text_selection(),
                        ))
                    }
                    y += height;
                }
            }
        }
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
impl Selection {
    /// Whether the selection menu is open, and whether it offers quoting.
    pub(crate) fn menu_for_test(&self) -> (bool, bool) {
        let state = self.0.borrow();
        (state.menu.is_some(), state.quote)
    }
    /// The window point of `byte` in the drawn run of `row`, nudged into the
    /// line so a press there resolves to that byte.
    pub(crate) fn point_for_test(&self, row: (usize, usize), byte: usize) -> Point<Pixels> {
        let state = self.0.borrow();
        let fragment = state
            .layouts
            .values()
            .filter(|f| f.row == row && f.offset <= byte && byte <= f.offset + f.text.len())
            .min_by_key(|f| f.offset)
            .unwrap_or_else(|| panic!("row {row:?} byte {byte} is not drawn"));
        let at = fragment
            .layout
            .position_for_index(byte - fragment.offset)
            .unwrap();
        gpui::point(at.x + px(1.), at.y + fragment.layout.line_height() / 2.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_ranges_are_direction_independent_and_response_scoped() {
        let selection = Selection::default();
        {
            let mut state = selection.0.borrow_mut();
            state.response = 5;
            state.anchor = Some(Position {
                row: (5, 2),
                byte: 8,
            });
            state.head = Some(Position {
                row: (5, 0),
                byte: 3,
            });
        }
        assert_eq!(selection.range((5, 0), 5, 0, 10), 3..10);
        assert_eq!(selection.range((5, 1), 5, 0, 20), 0..20);
        assert_eq!(selection.range((5, 2), 5, 4, 20), 0..4);
        assert_eq!(selection.range((5, 1), 6, 0, 20), 0..0);
    }
    #[test]
    fn unicode_anchors_do_not_split_composed_graphemes() {
        assert_eq!(snap("e\u{301}🙂", 2), 0);
        assert_eq!(snap("e\u{301}🙂", 4), 3);
        assert_eq!(word("hello café", 7), 6..11);
    }
}
