//! The dock window's content (spec 6, 10.3 option C): the seat column, exactly
//! as wide as a seat, so the window has no empty area to click through. No
//! animation yet (step 6); the view never asks for a frame by itself.
use super::model::{DockPresentation, Seat, SeatId};
use super::placement::{AVATAR, PADDING, SLOT};
use super::status::{Badge, DockState};
use crate::monos::avatar::avatar;
use gpui::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, hsla,
    prelude::*, px, rgb,
};
use std::rc::Rc;

/// What the view asks of the controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DockAction {
    /// A click on a seat opens (or switches to) its floating panel.
    OpenPanel(SeatId),
}

/// Where the view sends its actions (the controller).
pub(crate) type ActionSink = Rc<dyn Fn(DockAction, &mut App)>;

pub(crate) struct DockView {
    sink: ActionSink,
    presentation: DockPresentation,
    scale: f32,
}

const AMBER: u32 = 0xf5a524;
const RED: u32 = 0xe5484d;

fn parse_color(color: &str) -> u32 {
    u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x6f84a3)
}

/// The mascot state for `avatar`: only a working seat plays its animation.
fn avatar_status(state: DockState) -> &'static str {
    if state == DockState::Working {
        "working"
    } else {
        "idle"
    }
}

impl DockView {
    pub(crate) fn new(sink: ActionSink, presentation: DockPresentation, scale: f32) -> Self {
        Self {
            sink,
            presentation,
            scale,
        }
    }

    /// Returns whether anything changed, so the caller notifies only then.
    pub(crate) fn set(&mut self, presentation: &DockPresentation, scale: f32) -> bool {
        if self.presentation == *presentation && self.scale == scale {
            return false;
        }
        self.presentation = presentation.clone();
        self.scale = scale;
        true
    }

    fn badge(&self, seat: &Seat) -> Option<AnyElement> {
        let s = self.scale;
        let size = 14. * s;
        let base = div()
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(size))
            .h(px(size))
            .rounded_full()
            .text_size(px(9. * s))
            .text_color(rgb(0xffffff))
            .border_1()
            .border_color(ring());
        match seat.badge {
            Badge::None => None,
            Badge::Bang => Some(
                base.debug_selector(|| "dock-badge-bang".into())
                    .bg(rgb(AMBER))
                    .child("!")
                    .into_any_element(),
            ),
            // A 1 px contrasting ring (base) tells it from the amber "!" without color alone.
            Badge::RedDot => Some(
                base.debug_selector(|| "dock-badge-failed".into())
                    .w(px(size * 0.7))
                    .min_w(px(size * 0.7))
                    .h(px(size * 0.7))
                    .bg(rgb(RED))
                    .into_any_element(),
            ),
            Badge::Clock => Some(
                base.debug_selector(|| "dock-badge-clock".into())
                    .bg(rgb(0x6b7280))
                    .child("\u{23f2}")
                    .into_any_element(),
            ),
            Badge::Count(_) => seat.badge.label().map(|label| {
                base.debug_selector(|| "dock-badge-count".into())
                    .px(px(3. * s))
                    .bg(rgb(0x3b82f6))
                    .child(label)
                    .into_any_element()
            }),
        }
    }

    fn seat(&self, seat: &Seat) -> AnyElement {
        let s = self.scale;
        let id = seat.id.clone();
        let key = match &seat.id {
            SeatId::Chief => "chief".to_string(),
            SeatId::Mono(id) => id.clone(),
        };
        let selector = format!("dock-seat-{key}");
        let waiting = seat.state == DockState::Waiting;
        let circle = div()
            .relative()
            .size(px(AVATAR * s))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(face())
            .border_2()
            .border_color(if waiting { rgb(AMBER).into() } else { ring() })
            .when(seat.state == DockState::Limit, |d| d.opacity(0.5))
            .child(avatar(
                &seat.mascot,
                parse_color(&seat.color),
                avatar_status(seat.state),
                AVATAR * 0.62 * s,
                true,
            ))
            .children(self.badge(seat));
        let sink = self.sink.clone();
        div()
            .id(gpui::SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .w(px(SLOT * s))
            .h(px(SLOT * s))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(circle)
            .on_click(move |_, _, cx| sink(DockAction::OpenPanel(id.clone()), cx))
            .into_any_element()
    }
}

fn face() -> Hsla {
    if crate::theme::is_light() {
        hsla(0., 0., 1., 0.96)
    } else {
        hsla(0.62, 0.15, 0.14, 0.96)
    }
}

fn ring() -> Hsla {
    if crate::theme::is_light() {
        hsla(0., 0., 0., 0.18)
    } else {
        hsla(0., 0., 1., 0.22)
    }
}

impl Render for DockView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let seats: Vec<AnyElement> = self
            .presentation
            .seats
            .iter()
            .map(|seat| self.seat(seat))
            .collect();
        // The column scrolls inside the window when the seats do not fit the
        // work area (6.1.1). The window never grows past the work area.
        div()
            .id("dock-column")
            .size_full()
            .pt(px(PADDING * 0.5 * self.scale))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(seats)
    }
}

/// The ghost frame's content (8.2): one rounded rectangle in the panel's
/// colors, with no chat inside. Only the window around it changes size.
pub(crate) struct GhostView;

impl Render for GhostView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("dock-ghost")
            .size_full()
            .rounded(px(12.))
            .bg(crate::theme::floating_fill())
            .border_1()
            .border_color(ring())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::model::{SeatInput, build_presentation};
    use crate::agent_dock::status::SeatFlags;
    use gpui::TestAppContext;
    use std::cell::RefCell;

    fn input(id: &str, flags: SeatFlags) -> SeatInput {
        SeatInput {
            id: SeatId::Mono(id.into()),
            name: id.into(),
            mascot: "cat".into(),
            color: "#6f84a3".into(),
            flags,
        }
    }

    fn presentation(inputs: &[SeatInput]) -> DockPresentation {
        build_presentation(true, inputs, None)
    }

    fn sink() -> (ActionSink, Rc<RefCell<Vec<DockAction>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        (sink, seen)
    }

    #[gpui::test]
    fn every_badge_has_its_own_marker(cx: &mut TestAppContext) {
        let p = presentation(&[
            input(
                "w",
                SeatFlags {
                    waiting: true,
                    ..Default::default()
                },
            ),
            input(
                "f",
                SeatFlags {
                    failed: true,
                    ..Default::default()
                },
            ),
            input(
                "l",
                SeatFlags {
                    limit: true,
                    ..Default::default()
                },
            ),
            input(
                "u",
                SeatFlags {
                    count: 120,
                    ..Default::default()
                },
            ),
            input("i", SeatFlags::default()),
        ]);
        let (sink, _) = sink();
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        for marker in [
            "dock-badge-bang",
            "dock-badge-failed",
            "dock-badge-clock",
            "dock-badge-count",
        ] {
            assert!(cx.debug_bounds(marker).is_some(), "{marker}");
        }
        // The idle seat has a seat marker and no badge of its own.
        assert!(cx.debug_bounds("dock-seat-i").is_some());
    }

    #[gpui::test]
    fn a_seat_with_no_failure_has_no_red_dot(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (sink, _) = sink();
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        assert!(cx.debug_bounds("dock-badge-failed").is_none());
    }

    #[gpui::test]
    fn a_click_on_a_seat_opens_its_panel(cx: &mut TestAppContext) {
        let p = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let (sink, seen) = sink();
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let bounds = cx.debug_bounds("dock-seat-b").unwrap();
        cx.simulate_click(bounds.center(), Default::default());
        assert_eq!(
            *seen.borrow(),
            vec![DockAction::OpenPanel(SeatId::Mono("b".into()))]
        );
    }

    #[gpui::test]
    fn the_view_notifies_only_when_the_presentation_changes(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (sink, _) = sink();
        let (view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p.clone(), 1.));
        view.update(cx, |view, _| {
            assert!(!view.set(&p, 1.));
            assert!(view.set(&p, 1.2));
            let other = presentation(&[input("b", SeatFlags::default())]);
            assert!(view.set(&other, 1.2));
        });
    }

    #[gpui::test]
    fn seats_keep_their_size_when_they_do_not_fit(cx: &mut TestAppContext) {
        let inputs: Vec<SeatInput> = (0..30)
            .map(|i| input(&i.to_string(), SeatFlags::default()))
            .collect();
        let (sink, _) = sink();
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, presentation(&inputs), 1.));
        let first = cx.debug_bounds("dock-seat-0").unwrap();
        assert_eq!(first.size.height, gpui::px(SLOT));
    }
}
