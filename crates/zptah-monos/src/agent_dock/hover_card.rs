//! The hover card of a seat (spec 10.6, D9): the Mono's name and a generic
//! status, in its own never-key, mouse-transparent helper window beside the
//! seat, so the dock window can stay exactly as wide as the seats.
//!
//! `HoverMachine` decides when the card shows and hides. It is pure: the
//! controller feeds it events and the one "delay elapsed" signal, and applies
//! what it reports. No test waits for a clock.
use super::AgentDock;
use super::feed::failure_key;
use super::placement::{Rect, Size, hover_card_rect};
use super::platform;
use gpui::{
    App, Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, WindowBounds,
    WindowKind, WindowOptions, div, prelude::*, px,
};
use std::time::Duration;

const HOVER_APP_ID: &str = "app.zptah.desktop.agent-dock-hover";
/// How long the pointer rests on a seat before its card shows (10.6).
pub(crate) const SHOW_DELAY: Duration = Duration::from_millis(300);

/// Room around the card inside its window, where its shadow falls: a window
/// cannot draw outside itself.
pub(crate) const CARD_PAD: f32 = 8.;
/// Height of the card itself with the name only and with a status line.
const NAME_ONLY_CARD_H: f32 = 32.;
const WITH_STATUS_CARD_H: f32 = 52.;
const NAME_ONLY_H: f32 = NAME_ONLY_CARD_H + 2. * CARD_PAD;
const WITH_STATUS_H: f32 = WITH_STATUS_CARD_H + 2. * CARD_PAD;
const MIN_W: f32 = 96. + 2. * CARD_PAD;
const MAX_W: f32 = 220. + 2. * CARD_PAD;
/// A rough glyph width (wide enough for 13 px semibold text), to size the window before it
/// is drawn. A longer name is truncated with an ellipsis.
const CHAR_W: f32 = 8.5;
/// Horizontal padding inside the card, both sides together.
const PAD_X: f32 = 24.;
const CARD_RADIUS: f32 = 10.;

/// The size of the card's window for `name` and the optional status line: the
/// card plus `CARD_PAD` of room for its shadow on every side.
pub(crate) fn card_size(name: &str, status: Option<&str>) -> Size {
    let chars = name
        .chars()
        .count()
        .max(status.map_or(0, |s| s.chars().count())) as f32;
    Size {
        w: (chars * CHAR_W + PAD_X + 2. * CARD_PAD).clamp(MIN_W, MAX_W),
        h: if status.is_some() {
            WITH_STATUS_H
        } else {
            NAME_ONLY_H
        },
    }
}

/// How the card is painted: a solid fill a little lighter than the dock's,
/// a hairline border, the primary and secondary text colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardStyle {
    pub fill: Hsla,
    pub border: Hsla,
    pub name: Hsla,
    pub status: Hsla,
}

/// The dock's fill with `amount` of the theme's ink mixed in, opaque.
fn lifted_fill(amount: f32) -> Hsla {
    let base = super::look::dock_fill().to_rgb();
    let ink = crate::theme::content(1.).to_rgb();
    let mix = |b: f32, i: f32| b + (i - b) * amount;
    gpui::Rgba {
        r: mix(base.r, ink.r),
        g: mix(base.g, ink.g),
        b: mix(base.b, ink.b),
        a: 1.,
    }
    .into()
}

pub(crate) fn card_style() -> CardStyle {
    CardStyle {
        fill: lifted_fill(0.08),
        border: crate::theme::content(0.16),
        name: crate::theme::content(0.95),
        status: crate::theme::content(0.62),
    }
}

/// The shadow's blur is a Gaussian sigma: it reaches about `3 * sigma` past the
/// card, plus the vertical offset. Both together must fit in `CARD_PAD`, or
/// the window would cut the shadow off with a hard edge.
const SHADOW_BLUR: f32 = 2.;
const SHADOW_DY: f32 = 2.;

/// The soft shadow under the card; it fits in `CARD_PAD`.
fn card_shadow() -> Vec<gpui::BoxShadow> {
    let alpha = if crate::theme::is_light() { 0.16 } else { 0.45 };
    vec![
        gpui::BoxShadow::new(px(0.), px(SHADOW_DY), crate::theme::black(alpha))
            .blur_radius(px(SHADOW_BLUR)),
    ]
}

/// What the dock window reports about the pointer. `Enter` and `Leave` carry
/// the seat's key (`failure_key`), so a late `Leave` of the old seat never
/// cancels the card of the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoverEvent {
    Enter(String),
    Leave(String),
    /// A mouse down on a seat (a click or the start of a drag), or the menu.
    Click,
    /// Sent by the drag session (a separate change); a mouse down already
    /// hides the card, so this only keeps it hidden for a drag with no click.
    DragStart,
    Scroll,
    /// A panel opens or closes (the ghost frame runs).
    PanelAnimating(bool),
}

/// What an event changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The card to show changed: show, move, or hide.
    pub changed: bool,
    /// A new wait started: call `timer_fired(epoch)` after the delay.
    pub arm: Option<(u64, Duration)>,
}

#[derive(Debug, Default)]
pub(crate) struct HoverMachine {
    hovered: Option<String>,
    /// A click or drag hides the card until the pointer leaves and returns.
    blocked: bool,
    animating: bool,
    shown: Option<String>,
    /// Bumped whenever a wait starts or is cancelled, so a stale timer is ignored.
    epoch: u64,
}

impl HoverMachine {
    /// The seat whose card is visible.
    pub(crate) fn visible(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    /// Forgets the hover and the card but keeps `epoch` monotonic, so a timer
    /// armed before the reset can never match a later wait.
    fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch + 1,
            ..Self::default()
        };
    }

    fn can_show(&self) -> bool {
        self.hovered.is_some() && !self.blocked && !self.animating
    }

    fn start_wait(&mut self) -> Option<(u64, Duration)> {
        self.epoch += 1;
        self.can_show().then_some((self.epoch, SHOW_DELAY))
    }

    /// Cancels any wait and hides the card; whether the card was visible.
    fn hide(&mut self) -> bool {
        self.epoch += 1;
        self.shown.take().is_some()
    }

    pub(crate) fn event(&mut self, event: HoverEvent) -> Outcome {
        match event {
            HoverEvent::Enter(seat) => {
                self.hovered = Some(seat.clone());
                self.blocked = false;
                if self.animating {
                    return Outcome::default();
                }
                // A visible card follows the pointer to the next seat at once.
                if self.shown.is_some() {
                    let changed = self.shown.as_deref() != Some(&seat);
                    self.shown = Some(seat);
                    return Outcome { changed, arm: None };
                }
                Outcome {
                    changed: false,
                    arm: self.start_wait(),
                }
            }
            HoverEvent::Leave(seat) => {
                if self.hovered.as_deref() != Some(&seat) {
                    return Outcome::default();
                }
                self.hovered = None;
                self.blocked = false;
                Outcome {
                    changed: self.hide(),
                    arm: None,
                }
            }
            HoverEvent::Click | HoverEvent::DragStart => {
                self.blocked = true;
                Outcome {
                    changed: self.hide(),
                    arm: None,
                }
            }
            HoverEvent::Scroll => {
                // The seats move under the pointer, so what it rests on is
                // unknown: hide, and wait for the next Enter to show again.
                self.hovered = None;
                Outcome {
                    changed: self.hide(),
                    arm: None,
                }
            }
            HoverEvent::PanelAnimating(animating) => {
                self.animating = animating;
                // No card while a panel runs, and none appears after it: the card
                // sits where the panel grows, and the click that opened it also
                // blocked the card.
                Outcome {
                    changed: animating && self.hide(),
                    arm: None,
                }
            }
        }
    }

    /// The delay of the wait armed with `epoch` has passed.
    pub(crate) fn timer_fired(&mut self, epoch: u64) -> Outcome {
        if epoch != self.epoch || self.shown.is_some() || !self.can_show() {
            return Outcome::default();
        }
        self.shown = self.hovered.clone();
        Outcome {
            changed: true,
            arm: None,
        }
    }
}

/// The controller's part: the machine and the helper window.
#[derive(Default)]
pub(crate) struct HoverCard {
    machine: HoverMachine,
    window: Option<gpui::WindowHandle<HoverCardView>>,
    /// The window is ordered in now.
    on_screen: bool,
}

/// The card's content: the name and the generic status (D9). Nothing else can
/// reach it.
pub(crate) struct HoverCardView {
    name: String,
    status: Option<&'static str>,
}

impl HoverCardView {
    fn new() -> Self {
        Self {
            name: String::new(),
            status: None,
        }
    }

    fn set(&mut self, name: &str, status: Option<&'static str>) -> bool {
        if self.name == name && self.status == status {
            return false;
        }
        self.name = name.to_string();
        self.status = status;
        true
    }
}

impl Render for HoverCardView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let style = card_style();
        // The window is transparent: the card is inset by `CARD_PAD`, where
        // its shadow can fall.
        div()
            .id("dock-hover-card")
            .size_full()
            .p(px(CARD_PAD))
            .child(
                div()
                    .debug_selector(|| "dock-hover-surface".into())
                    .size_full()
                    .px(px(PAD_X / 2.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(1.))
                    .overflow_hidden()
                    .rounded(px(CARD_RADIUS))
                    .bg(style.fill)
                    .border_1()
                    .border_color(style.border)
                    .shadow(card_shadow())
                    .child(
                        div()
                            .debug_selector(|| "dock-hover-name".into())
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(style.name)
                            .truncate()
                            .child(self.name.clone()),
                    )
                    .children(self.status.map(|status| {
                        div()
                            .debug_selector(|| "dock-hover-status".into())
                            .text_size(px(11.))
                            .text_color(style.status)
                            .truncate()
                            .child(status)
                    })),
            )
    }
}

impl AgentDock {
    /// The card's window, made once with the dock and reused: never key, level
    /// 24, mouse-transparent for its whole life, ordered out until a seat is
    /// hovered, excluded from the pulse clock and from capture like the dock.
    pub(super) fn open_hover_card(
        &mut self,
        display: Option<gpui::DisplayId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        capture_hidden: bool,
        cx: &mut Context<Self>,
    ) {
        self.close_hover_card(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            can_become_key: false,
            display_id: display,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            app_id: Some(HOVER_APP_ID.into()),
            ..Default::default()
        };
        let result = cx.open_window(options, |window, cx| {
            platform::platform().configure_hover_card(window, capture_hidden);
            crate::pulse::exclude_window(window.window_handle().window_id(), cx);
            cx.new(|_| HoverCardView::new())
        });
        match result {
            Ok(handle) => self.hover.window = Some(handle),
            Err(error) => log::warn!("agent dock hover card failed to open: {error}"),
        }
    }

    /// Closes the card's window and its pulse exclusion, and forgets the hover.
    pub(super) fn close_hover_card(&mut self, cx: &mut App) {
        self.hover.machine.reset();
        self.hover.on_screen = false;
        if let Some(window) = self.hover.window.take() {
            crate::pulse::include_window(window.window_id(), cx);
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    pub(super) fn set_hover_card_capture(&mut self, hidden: bool, cx: &mut App) {
        if let Some(window) = self.hover.window {
            let _ = window.update(cx, |_, window, _| {
                platform::platform().set_capture_hidden(window, hidden);
            });
        }
    }

    /// The pointer or the user did something that the card follows (10.6).
    pub(crate) fn hover_event(&mut self, event: HoverEvent, cx: &mut Context<Self>) {
        // A panel animates for as long as the step loop runs.
        let animating = self.driving;
        let mut outcome = self
            .hover
            .machine
            .event(HoverEvent::PanelAnimating(animating));
        let next = self.hover.machine.event(event);
        outcome.changed |= next.changed;
        outcome.arm = next.arm;
        self.apply_hover(outcome, cx);
    }

    /// The panel step loop of `generation` stopped: the machine hears it, so a
    /// later enter can show the card again.
    pub(super) fn hover_panel_stopped(&mut self, generation: u64, cx: &mut Context<Self>) {
        // A newer loop owns the flag.
        if generation != self.drive_gen || self.driving {
            return;
        }
        let outcome = self.hover.machine.event(HoverEvent::PanelAnimating(false));
        self.apply_hover(outcome, cx);
    }

    /// The panel loop started: the card steps aside.
    pub(super) fn hover_panel_started(&mut self, cx: &mut Context<Self>) {
        let outcome = self.hover.machine.event(HoverEvent::PanelAnimating(true));
        self.apply_hover(outcome, cx);
    }

    /// Hides the card now, whatever the pointer does (the dock hides).
    pub(super) fn hover_hide(&mut self, cx: &mut Context<Self>) {
        let outcome = self.hover.machine.event(HoverEvent::Click);
        self.apply_hover(outcome, cx);
    }

    fn apply_hover(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        if let Some((epoch, delay)) = outcome.arm {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |dock, cx| {
                    let outcome = dock.hover.machine.timer_fired(epoch);
                    dock.apply_hover(outcome, cx);
                });
            })
            .detach();
        }
        if outcome.changed {
            self.show_hover_card(cx);
        }
    }

    /// Brings the card window in line with the machine.
    fn show_hover_card(&mut self, cx: &mut Context<Self>) {
        let Some(window) = self.hover.window else {
            return;
        };
        let target = self
            .hover
            .machine
            .visible()
            .and_then(|key| self.card_for(key));
        let Some((name, status, rect)) = target else {
            if self.hover.on_screen {
                self.hover.on_screen = false;
                // Ordering a window runs AppKit callbacks that update GPUI.
                cx.spawn(async move |_, cx| {
                    cx.update(|cx| {
                        let _ = window.update(cx, |_, window, _| {
                            platform::platform().set_visible(window, false)
                        });
                    });
                })
                .detach();
            }
            return;
        };
        self.hover.on_screen = true;
        let display = self.geometry.and_then(|g| g.display);
        cx.spawn(async move |_, cx| {
            cx.update(|cx| {
                let _ = window.update(cx, |view, window, cx| {
                    if view.set(&name, status) {
                        cx.notify();
                    }
                    let platform = platform::platform();
                    super::set_window_frame(window, display, rect, cx);
                    platform.set_visible(window, true);
                });
            });
        })
        .detach();
    }

    /// The name, status line and rect of the card of the seat `key`.
    fn card_for(&self, key: &str) -> Option<(String, Option<&'static str>, Rect)> {
        let geometry = self.geometry?;
        let index = self
            .presentation
            .seats
            .iter()
            .position(|s| failure_key(&s.id) == key)?;
        let seat = &self.presentation.seats[index];
        let seat_rect = super::drawn_seat_rect(
            &geometry,
            &self.drawn.borrow(),
            key,
            index,
            self.scroll_px(),
        );
        let card = card_size(&seat.name, seat.hover);
        Some((
            seat.name.clone(),
            seat.hover,
            hover_card_rect(geometry.work, seat_rect, geometry.edge, card),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hover_visible_for_test(&self) -> Option<String> {
        self.hover.machine.visible().map(str::to_string)
    }

    /// The card's target for a seat, as `show_hover_card` computes it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hover_card_for_test(
        &self,
        key: &str,
    ) -> Option<(String, Option<&'static str>, Rect)> {
        self.card_for(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enter(m: &mut HoverMachine, seat: &str) -> Outcome {
        m.event(HoverEvent::Enter(seat.into()))
    }

    /// Enter a seat and let its delay pass.
    fn hover(m: &mut HoverMachine, seat: &str) {
        let (epoch, _) = enter(m, seat).arm.expect("a wait starts");
        assert!(m.timer_fired(epoch).changed);
        assert_eq!(m.visible(), Some(seat));
    }

    #[test]
    fn a_timer_armed_before_a_reset_does_not_show_after_reopen() {
        let mut m = HoverMachine::default();
        let (stale, _) = enter(&mut m, "a").arm.unwrap();
        m.reset();
        let (fresh, _) = enter(&mut m, "a").arm.unwrap();
        assert_ne!(stale, fresh);
        assert_eq!(m.timer_fired(stale), Outcome::default());
        assert_eq!(m.visible(), None);
        assert!(m.timer_fired(fresh).changed);
    }

    #[test]
    fn the_card_waits_300_ms_before_it_shows() {
        let mut m = HoverMachine::default();
        let out = enter(&mut m, "a");
        assert_eq!(out.arm.map(|(_, d)| d), Some(Duration::from_millis(300)));
        assert!(!out.changed);
        assert_eq!(m.visible(), None, "nothing shows before the delay");
        let (epoch, _) = out.arm.unwrap();
        assert!(m.timer_fired(epoch).changed);
        assert_eq!(m.visible(), Some("a"));
    }

    #[test]
    fn leaving_before_the_delay_cancels_the_card() {
        let mut m = HoverMachine::default();
        let (epoch, _) = enter(&mut m, "a").arm.unwrap();
        m.event(HoverEvent::Leave("a".into()));
        assert_eq!(m.timer_fired(epoch), Outcome::default());
        assert_eq!(m.visible(), None);
    }

    #[test]
    fn leaving_hides_a_shown_card() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        let out = m.event(HoverEvent::Leave("a".into()));
        assert!(out.changed);
        assert_eq!(m.visible(), None);
    }

    #[test]
    fn a_late_leave_of_the_old_seat_keeps_the_new_one() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        // The pointer moves from a to b and the enter comes first.
        let out = enter(&mut m, "b");
        assert!(out.changed && out.arm.is_none(), "the card moves at once");
        assert_eq!(m.visible(), Some("b"));
        assert_eq!(m.event(HoverEvent::Leave("a".into())), Outcome::default());
        assert_eq!(m.visible(), Some("b"));
    }

    #[test]
    fn a_click_hides_the_card_until_the_pointer_comes_back() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        assert!(m.event(HoverEvent::Click).changed);
        assert_eq!(m.visible(), None);
        // A stale timer never shows it again.
        assert_eq!(m.timer_fired(1), Outcome::default());
        m.event(HoverEvent::Leave("a".into()));
        hover(&mut m, "a");
    }

    #[test]
    fn a_click_before_the_delay_cancels_the_wait() {
        let mut m = HoverMachine::default();
        let (epoch, _) = enter(&mut m, "a").arm.unwrap();
        m.event(HoverEvent::Click);
        assert_eq!(m.timer_fired(epoch), Outcome::default());
        assert_eq!(m.visible(), None);
    }

    #[test]
    fn a_drag_start_hides_the_card_and_blocks_it() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        assert!(m.event(HoverEvent::DragStart).changed);
        assert_eq!(m.visible(), None);
        let epoch = m.epoch;
        assert_eq!(
            m.timer_fired(epoch),
            Outcome::default(),
            "blocked while the drag lasts"
        );
        assert_eq!(m.visible(), None);
    }

    #[test]
    fn a_scroll_hides_the_card_and_waits_for_the_next_enter() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        let out = m.event(HoverEvent::Scroll);
        assert!(out.changed);
        assert_eq!(
            out.arm, None,
            "no re-arm: the seat under the pointer is unknown"
        );
        assert_eq!(m.visible(), None);
        // A stale timer shows nothing, and a leave for the old seat is ignored.
        assert_eq!(m.timer_fired(m.epoch), Outcome::default());
        assert_eq!(m.event(HoverEvent::Leave("a".into())), Outcome::default());
        // The next enter shows a card again after the delay.
        hover(&mut m, "b");
    }

    #[test]
    fn a_scroll_with_no_hover_arms_nothing() {
        let mut m = HoverMachine::default();
        assert_eq!(m.event(HoverEvent::Scroll), Outcome::default());
    }

    #[test]
    fn no_card_shows_while_a_panel_animates() {
        let mut m = HoverMachine::default();
        hover(&mut m, "a");
        let out = m.event(HoverEvent::PanelAnimating(true));
        assert!(out.changed);
        assert_eq!(m.visible(), None);
        // Entering a seat while it runs arms nothing.
        assert_eq!(enter(&mut m, "b"), Outcome::default());
        assert_eq!(m.visible(), None);
        // After it ends the card does not pop up over the panel by itself.
        assert_eq!(
            m.event(HoverEvent::PanelAnimating(false)),
            Outcome::default()
        );
        assert_eq!(m.visible(), None);
        // A fresh enter shows it again.
        m.event(HoverEvent::Leave("b".into()));
        hover(&mut m, "b");
    }

    #[test]
    fn a_panel_that_stopped_lets_the_next_enter_arm_a_wait() {
        let mut m = HoverMachine::default();
        m.event(HoverEvent::PanelAnimating(true));
        assert_eq!(enter(&mut m, "a").arm, None, "no wait while it runs");
        m.event(HoverEvent::PanelAnimating(false));
        m.event(HoverEvent::Leave("a".into()));
        hover(&mut m, "a");
    }

    #[test]
    fn a_timer_that_fires_during_an_animation_shows_nothing() {
        let mut m = HoverMachine::default();
        let (epoch, _) = enter(&mut m, "a").arm.unwrap();
        m.event(HoverEvent::PanelAnimating(true));
        assert_eq!(m.timer_fired(epoch), Outcome::default());
        assert_eq!(m.visible(), None);
    }

    #[test]
    fn a_second_enter_restarts_the_wait_and_only_the_last_timer_counts() {
        let mut m = HoverMachine::default();
        let (first, _) = enter(&mut m, "a").arm.unwrap();
        m.event(HoverEvent::Leave("a".into()));
        let (second, _) = enter(&mut m, "b").arm.unwrap();
        assert_ne!(first, second);
        assert_eq!(m.timer_fired(first), Outcome::default());
        assert!(m.timer_fired(second).changed);
        assert_eq!(m.visible(), Some("b"));
    }

    #[test]
    fn a_12_character_name_fits_without_truncation() {
        let size = card_size("MonoInvaders", Some("Working"));
        // The room the text gets inside the card: 12 glyphs of 13 px semibold
        // text (up to about 8.4 px each) must fit and the width must not clamp.
        let room = size.w - 2. * CARD_PAD - PAD_X;
        assert!(room >= 12. * 8.4, "{room}");
        assert!(size.w < MAX_W);
    }

    #[test]
    fn the_card_size_fits_the_text_within_bounds() {
        let short = card_size("Ed", None);
        assert_eq!((short.w, short.h), (MIN_W, NAME_ONLY_H));
        let long = card_size(&"n".repeat(80), Some("Working"));
        assert_eq!((long.w, long.h), (MAX_W, WITH_STATUS_H));
        let mid = card_size("Researcher", Some("Waiting for you"));
        assert!(mid.w > MIN_W && mid.w < MAX_W);
    }

    #[test]
    fn the_shadow_fits_in_the_room_around_the_card() {
        const { assert!(3. * SHADOW_BLUR + SHADOW_DY <= CARD_PAD) };
    }

    #[test]
    fn the_card_has_an_opaque_fill_that_differs_from_the_dock_and_readable_text() {
        let style = card_style();
        assert_eq!(style.fill.a, 1., "a card with no see-through");
        assert_ne!(style.fill, super::super::look::dock_fill());
        assert!(style.border.a > 0.);
        // The name is stronger than the status line.
        assert!(style.name.a > style.status.a);
        assert!(style.status.a >= 0.5);
        // The window has room for the shadow on every side.
        let card = card_size("Ed", Some("Working"));
        assert_eq!(card.h, WITH_STATUS_CARD_H + 2. * CARD_PAD);
    }

    #[gpui::test]
    fn the_card_draws_a_surface_inset_by_the_shadow_room_with_both_lines(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_view, cx) = cx.add_window_view(|_, _| {
            let mut view = HoverCardView::new();
            view.set("Mono 1", Some("Working"));
            view
        });
        let window = cx.update(|window, _| window.viewport_size());
        let surface = cx.debug_bounds("dock-hover-surface").unwrap();
        assert_eq!(surface.origin.x.as_f32(), CARD_PAD);
        assert_eq!(surface.origin.y.as_f32(), CARD_PAD);
        assert_eq!(surface.size.width, window.width - px(2. * CARD_PAD));
        assert!(cx.debug_bounds("dock-hover-name").is_some());
        assert!(cx.debug_bounds("dock-hover-status").is_some());
    }
}
