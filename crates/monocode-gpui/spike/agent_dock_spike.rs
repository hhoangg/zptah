//! THROWAWAY Agent Dock phase 0 spike (docs/superpowers/specs/2026-12-02-agent-dock.md, section 14).
//! Never merged. Usage:
//!   agent-dock-spike --scenario <name> [--mode a|b|c] [--key vendor|fallback] [--anim ghost|fade|resize]
//!                    [--seats N] [--secs N] [--c8 off|on|excluded]
//! Scenarios: clickthru, keys, anim, idle, working, c8, capture, live.
//! Logs go to /tmp/agent-dock-spike/<scenario>.log and stderr.
#![allow(dead_code, unused_imports, clippy::all)]

fn main() {
    #[cfg(target_os = "macos")]
    imp::main();
    #[cfg(not(target_os = "macos"))]
    eprintln!("macOS only");
}

#[cfg(target_os = "macos")]
#[path = "pulse_spike.rs"]
mod pulse;

#[cfg(target_os = "macos")]
mod imp {
    use super::pulse;
    use gpui::{prelude::*, *};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{DefinedClass, MainThreadMarker, msg_send};
    use objc2_app_kit::{
        NSApplication, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem,
        NSView, NSWindow, NSWindowButton, NSWindowCollectionBehavior, NSWorkspace,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Write;
    use std::rc::Rc;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    const SEAT: f64 = 44.;
    const PANEL_W: f64 = 440.;
    const PANEL_H: f64 = 560.;
    const LEVEL_DOCK: isize = 24;
    const LEVEL_PANEL: isize = 25;

    static START: OnceLock<Instant> = OnceLock::new();
    static LOGFILE: OnceLock<std::sync::Mutex<std::fs::File>> = OnceLock::new();
    static PANEL_RENDERS: AtomicU64 = AtomicU64::new(0);
    static GHOST_PAINTS: std::sync::Mutex<Vec<Instant>> = std::sync::Mutex::new(Vec::new());
    static DOCK_BECAME_KEY: AtomicU64 = AtomicU64::new(0);
    static CARD_BECAME_KEY: AtomicU64 = AtomicU64::new(0);
    static GHOST_BECAME_KEY: AtomicU64 = AtomicU64::new(0);
    static MOVES: AtomicU64 = AtomicU64::new(0);
    static SCROLLS: AtomicU64 = AtomicU64::new(0);
    static CLICKS: AtomicU64 = AtomicU64::new(0);
    static PANEL_KEYS: AtomicU64 = AtomicU64::new(0);

    pub fn log(msg: impl std::fmt::Display) {
        let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
        let line = format!("[+{t:8.3}s] {msg}");
        eprintln!("{line}");
        if let Some(f) = LOGFILE.get() {
            let _ = writeln!(f.lock().unwrap(), "{line}");
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Mode {
        A,
        B,
        C,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum KeyMode {
        Vendor,
        Fallback,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Anim {
        Ghost,
        Fade,
        Resize,
    }
    #[derive(Clone, Debug)]
    struct Args {
        scenario: String,
        mode: Mode,
        key: KeyMode,
        anim: Anim,
        seats: usize,
        secs: u64,
        c8: String,
        working: bool,
    }

    fn parse() -> Args {
        let mut a = Args {
            scenario: "live".into(),
            mode: Mode::C,
            key: KeyMode::Vendor,
            anim: Anim::Ghost,
            seats: 12,
            secs: 30,
            c8: "off".into(),
            working: false,
        };
        let v: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < v.len() {
            let next = v.get(i + 1).cloned().unwrap_or_default();
            match v[i].as_str() {
                "--scenario" => a.scenario = next,
                "--mode" => {
                    a.mode = match next.as_str() {
                        "a" => Mode::A,
                        "b" => Mode::B,
                        _ => Mode::C,
                    }
                }
                "--key" => {
                    a.key = if next == "fallback" {
                        KeyMode::Fallback
                    } else {
                        KeyMode::Vendor
                    }
                }
                "--anim" => {
                    a.anim = match next.as_str() {
                        "fade" => Anim::Fade,
                        "resize" => Anim::Resize,
                        _ => Anim::Ghost,
                    }
                }
                "--seats" => a.seats = next.parse().unwrap_or(12),
                "--secs" => a.secs = next.parse().unwrap_or(30),
                "--c8" => a.c8 = next,
                "--working" => {
                    a.working = true;
                    i -= 1;
                }
                _ => i -= 1,
            }
            i += 2;
        }
        a
    }

    /// Global top-left rect (GPUI coordinates, y down from the primary display's top).
    #[derive(Clone, Copy, Debug, Default)]
    struct R {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }
    impl R {
        fn lerp(a: R, b: R, p: f64) -> R {
            let l = |u: f64, v: f64| u + (v - u) * p;
            R {
                x: l(a.x, b.x),
                y: l(a.y, b.y),
                w: l(a.w, b.w),
                h: l(a.h, b.h),
            }
        }
        fn contains(&self, x: f64, y: f64) -> bool {
            x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
        }
    }

    struct State {
        args: Args,
        primary_h: f64,
        vis: R,
        dock_rect: R,
        dock: Option<Retained<NSWindow>>,
        panel: Option<Retained<NSWindow>>,
        ghost: Option<Retained<NSWindow>>,
        card: Option<Retained<NSWindow>>,
        panel_handle: Option<WindowHandle<Panel>>,
        card_handle: Option<WindowHandle<Card>>,
        names: HashMap<isize, &'static str>,
        selected: Option<usize>,
        busy_anim: bool,
        hover_gen: u64,
        menu: Option<Retained<NSMenu>>,
        menu_open: bool,
        a_toggles: u64,
    }
    thread_local! { static ST: RefCell<Option<State>> = const { RefCell::new(None) }; }
    fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
        ST.with(|s| f(s.borrow_mut().as_mut().expect("state")))
    }

    fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let view = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
        let win = view.window()?;
        let v: Retained<NSView> =
            unsafe { Retained::retain(appkit.ns_view.as_ptr().cast::<NSView>()) }?;
        GPUI_VIEWS.with(|m| m.borrow_mut().push((&*win as *const NSWindow as usize, v)));
        Some(win)
    }
    thread_local! { static GPUI_VIEWS: RefCell<Vec<(usize, Retained<NSView>)>> = const { RefCell::new(Vec::new()) }; }
    fn gpui_view(win: &NSWindow) -> Option<Retained<NSView>> {
        GPUI_VIEWS.with(|m| {
            m.borrow()
                .iter()
                .find(|(p, _)| *p == win as *const NSWindow as usize)
                .map(|(_, v)| v.clone())
        })
    }

    fn to_ns(r: R, primary_h: f64) -> NSRect {
        NSRect::new(
            NSPoint::new(r.x, primary_h - (r.y + r.h)),
            NSSize::new(r.w, r.h),
        )
    }

    /// What `traffic_lights::floating_panel` does, with the level as a parameter.
    fn configure(win: &NSWindow, level: isize, never_key: bool, ignores_mouse: bool) {
        if std::env::var_os("SPIKE_NOCONFIG").is_some() {
            return;
        }
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(b) = win.standardWindowButton(kind) {
                b.setHidden(true);
            }
        }
        win.setLevel(level);
        win.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        win.setHasShadow(false);
        win.setIgnoresMouseEvents(ignores_mouse);
        if never_key {
            gpui_macos::set_can_become_key(
                win as *const NSWindow as *mut NSWindow as *mut std::ffi::c_void,
                false,
            );
        }
    }

    /// The measurements are only meaningful on an unlocked, awake session (a locked screen makes
    /// AppKit report every window as occluded and GPUI stops animating them).
    fn session_locked() -> bool {
        unsafe {
            let d = CGSessionCopyCurrentDictionary();
            if d.is_null() {
                return false;
            }
            let key = NSString::from_str("CGSSessionScreenIsLocked");
            let v: *mut AnyObject = msg_send![d, objectForKey: &*key];
            !v.is_null()
        }
    }

    fn key_window_name() -> String {
        let mtm = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(mtm);
        match app.keyWindow() {
            Some(w) => name_of_ptr(&*w as *const NSWindow as usize).to_string(),
            None => "none".into(),
        }
    }
    fn name_of_ptr(p: usize) -> &'static str {
        with(|s| {
            for (n, w) in [
                ("dock", &s.dock),
                ("panel", &s.panel),
                ("ghost", &s.ghost),
                ("card", &s.card),
            ] {
                if let Some(w) = w {
                    if &**w as *const NSWindow as usize == p {
                        return n;
                    }
                }
            }
            "OTHER"
        })
    }
    fn name_of_number(no: isize) -> &'static str {
        with(|s| {
            for (n, w) in [
                ("dock", &s.dock),
                ("panel", &s.panel),
                ("ghost", &s.ghost),
                ("card", &s.card),
            ] {
                if let Some(w) = w {
                    if w.windowNumber() == no {
                        return n;
                    }
                }
            }
            "OTHER/none"
        })
    }
    fn frontmost() -> String {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|a| a.bundleIdentifier())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "?".into())
    }
    fn app_active() -> bool {
        NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).isActive()
    }
    fn snapshot(tag: &str) {
        log(format!(
            "STATE {tag}: keyWindow={} appActive={} frontmost={}",
            key_window_name(),
            app_active(),
            frontmost()
        ));
    }

    // ---------------------------------------------------------------- views

    struct Dock {
        seats: usize,
        mode: Mode,
        working: bool,
        blink: bool,
        hover: Option<usize>,
        scroll: ScrollHandle,
    }
    impl Render for Dock {
        fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let blink = self.blink;
            let working = self.working;
            let tiles = (0..self.seats).map(|i| {
                let color = rgb(0x4a7bd0 + (i as u32 * 0x0b1a05));
                let body = if working {
                    pulse::looping(
                        ("w", i as u32),
                        Duration::from_millis(900),
                        pulse::Rate::Half,
                        move |p| {
                            let hop = (p * 6.28).sin().abs() as f32 * 6.;
                            div()
                                .mt(px(6. - hop))
                                .size(px(30.))
                                .rounded_full()
                                .bg(color)
                        },
                    )
                    .into_any_element()
                } else {
                    div()
                        .size(px(if blink { 28. } else { 32. }))
                        .rounded_full()
                        .bg(color)
                        .into_any_element()
                };
                div()
                    .id(("seat", i))
                    .w(px(SEAT as f32))
                    .h(px(SEAT as f32))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x20202cd0))
                    .on_mouse_move(|_, _, _| {
                        MOVES.fetch_add(1, Ordering::Relaxed);
                    })
                    .on_scroll_wheel(|_, _, _| {
                        SCROLLS.fetch_add(1, Ordering::Relaxed);
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
                        if *hovered {
                            this.hover = Some(i);
                            let gen_ = with(|s| {
                                s.hover_gen += 1;
                                s.hover_gen
                            });
                            cx.spawn(async move |_, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(300))
                                    .await;
                                cx.update(|cx| show_card(gen_, i, cx));
                            })
                            .detach();
                        } else {
                            this.hover = None;
                            with(|s| s.hover_gen += 1);
                            hide_card();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_this, _e: &MouseDownEvent, window, cx| {
                            CLICKS.fetch_add(1, Ordering::Relaxed);
                            log(format!(
                                "dock got left click seat {i}; keyWindow={}",
                                key_window_name()
                            ));
                            pick(i, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |_this, _e: &MouseDownEvent, _window, cx| {
                            log(format!("dock got right click seat {i}"));
                            cx.defer(move |_| show_menu(i));
                        }),
                    )
                    .child(body)
            });
            div()
                .size_full()
                .flex()
                .flex_row()
                .justify_end()
                .on_mouse_down(MouseButton::Left, |e, _, _| {
                    log(format!(
                        "ROOT down at {:?} first_mouse={}",
                        e.position, e.first_mouse
                    ))
                })
                .child(
                    div()
                        .id("column")
                        .w(px(SEAT as f32))
                        .h_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .flex()
                        .flex_col()
                        .children(tiles),
                )
        }
    }

    struct Panel {
        selected: usize,
        typed: String,
        focus: FocusHandle,
    }
    impl Render for Panel {
        fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            PANEL_RENDERS.fetch_add(1, Ordering::Relaxed);
            let rows = (0..400).map(|i| {
                div().px_3().py_1().child(format!(
                    "Message {i}: the quick brown fox jumps over the lazy dog, then keeps going for a long \
                     while so that this paragraph wraps over several lines of the transcript at 440 px."
                ))
            });
            div()
                .id("panel")
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                    PANEL_KEYS.fetch_add(1, Ordering::Relaxed);
                    log(format!(
                        "PANEL got key '{}' (keyWindow={})",
                        ev.keystroke.key,
                        key_window_name()
                    ));
                    this.typed.push_str(&ev.keystroke.key);
                    cx.notify();
                }))
                .size_full()
                .bg(rgb(0x1b1b24))
                .text_color(rgb(0xdddddd))
                .rounded(px(12.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .p_3()
                        .child(format!("Mono {} | typed: {}", self.selected, self.typed)),
                )
                .child(
                    div()
                        .id("transcript")
                        .flex_1()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .children(rows),
                )
        }
    }

    struct Ghost;
    impl Render for Ghost {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    GHOST_PAINTS.lock().unwrap().push(Instant::now());
                    let mut q = fill(bounds, rgba(0x2a2a3af0));
                    q.corner_radii = Corners::all(px(14.));
                    window.paint_quad(q);
                },
            )
            .size_full()
        }
    }

    struct Target;
    impl Render for Target {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgba(0x44aa4488))
                .on_mouse_down(MouseButton::Left, |e, _, _| {
                    log(format!("TARGET (app below the dock) got click at {:?}", e.position))
                })
        }
    }

    struct Card(usize);
    impl Render for Card {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .rounded(px(8.))
                .bg(rgb(0x33334a))
                .text_color(rgb(0xffffff))
                .p_2()
                .child(format!("Mono {} - idle", self.0))
        }
    }

    struct Spinner;
    impl Render for Spinner {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            if std::env::var_os("SPIKE_NOSPIN").is_some() {
                return div().size_full().into_any_element();
            }
            div().size_full().flex().gap_2().children((0..3).map(|i| {
                pulse::looping(
                    ("sp", i as u32),
                    Duration::from_millis(900),
                    pulse::Rate::Half,
                    |p| {
                        div()
                            .size(px(20. + 10. * (p * 6.28).sin().abs()))
                            .bg(rgb(0xcc5555))
                    },
                )
            }))
            .into_any_element()
        }
    }

    // ------------------------------------------------------------- actions

    fn seat_rect(i: usize) -> R {
        with(|s| R {
            x: s.dock_rect.x + s.dock_rect.w - SEAT,
            y: s.dock_rect.y + i as f64 * SEAT,
            w: SEAT,
            h: SEAT,
        })
    }
    fn panel_rect_for(i: usize) -> R {
        with(|s| {
            let seat = R {
                x: s.dock_rect.x + s.dock_rect.w - SEAT,
                y: s.dock_rect.y + i as f64 * SEAT,
                w: SEAT,
                h: SEAT,
            };
            let y = (seat.y - 100.)
                .max(s.vis.y)
                .min(s.vis.y + s.vis.h - PANEL_H);
            R {
                x: seat.x - 8. - PANEL_W,
                y,
                w: PANEL_W,
                h: PANEL_H,
            }
        })
    }

    fn pick(i: usize, window: &mut Window, cx: &mut App) {
        let _ = window;
        cx.defer(move |cx| open_panel(i, cx));
    }

    /// Opens (or switches) the dock panel at seat `i`: the 8.2 flow.
    fn open_panel(i: usize, cx: &mut App) {
        let (anim, key, handle, already) =
            with(|s| (s.args.anim, s.args.key, s.panel_handle, s.selected));
        let Some(handle) = handle else { return };
        let from = seat_rect(i);
        let to = panel_rect_for(i);
        if already == Some(i) {
            // Second click on the open seat closes (hide), as in 8.3.
            close_panel(i, cx);
            return;
        }
        with(|s| {
            s.selected = Some(i);
            s.busy_anim = true;
        });
        let _ = handle.update(cx, |p, _w, cx| {
            p.selected = i;
            cx.notify();
        });
        let (panel, ghost, ph) = with(|s| {
            (
                s.panel.clone().unwrap(),
                s.ghost.clone().unwrap(),
                s.primary_h,
            )
        });
        // The real panel goes to its final place and size, hidden (alpha 0), not ordered out.
        match anim {
            Anim::Ghost => {
                panel.setAlphaValue(0.);
                panel.setFrame_display(to_ns(to, ph), false);
                ghost.setFrame_display(to_ns(from, ph), false);
                ghost.orderFrontRegardless();
            }
            Anim::Fade => {
                panel.setAlphaValue(0.);
                let start = R {
                    x: to.x + 24.,
                    ..to
                };
                panel.setFrame_display(to_ns(start, ph), false);
            }
            Anim::Resize => {
                panel.setAlphaValue(1.);
                panel.setFrame_display(to_ns(from, ph), false);
            }
        }
        panel.orderFrontRegardless();
        // Key at the moment it is shown (floating.rs:671), without activating the app.
        let _ = handle.update(cx, |_p, w, cx| {
            w.activate_window();
            let f = _p.focus.clone();
            w.focus(&f, cx);
        });
        if key == KeyMode::Fallback {
            // 10.1 fallback: hand key back at once.
            panel.makeKeyAndOrderFront(None);
        }
        log(format!(
            "opened panel at seat {i}; keyWindow={}",
            key_window_name()
        ));
        run_anim(anim, from, to, true, cx);
    }

    fn close_panel(i: usize, cx: &mut App) {
        let anim = with(|s| s.args.anim);
        let from = seat_rect(i);
        let to = panel_rect_for(i);
        with(|s| {
            s.selected = None;
            s.busy_anim = true;
        });
        run_anim(anim, from, to, false, cx);
    }

    #[derive(Default, Clone, Debug)]
    pub struct AnimResult {
        pub ticks: usize,
        pub tick_ms: Vec<f64>,
        pub panel_renders: u64,
        pub ghost_paints: usize,
        pub worst_paint_gap_ms: f64,
        pub hitches_gt2: usize,
        pub duration_ms: f64,
    }
    thread_local! { static LAST_ANIM: RefCell<Option<AnimResult>> = const { RefCell::new(None) }; }

    fn run_anim(anim: Anim, from: R, to: R, open: bool, cx: &mut App) {
        cx.spawn(async move |cx| {
            let (panel, ghost, ph) = cx.update(|_| with(|s| (s.panel.clone().unwrap(), s.ghost.clone().unwrap(), s.primary_h)));
            let (k, c) = if open { (190.0f64, 19.0f64) } else { (280.0, 33.0) };
            let (mut x, mut v) = (0.0f64, 0.0f64);
            let t0 = Instant::now();
            let renders0 = PANEL_RENDERS.load(Ordering::Relaxed);
            GHOST_PAINTS.lock().unwrap().clear();
            gpui::frame_stats::enable();
            let _ = gpui::frame_stats::take();
            let mut ticks = Vec::new();
            let mut prog: Vec<(Instant, f64)> = Vec::new();
            let travel = (to.w - from.w).abs().max((to.h - from.h).abs()).max((to.x - from.x).abs()).max((to.y - from.y).abs());
            let mut last = Instant::now();
            let mut crossed: Option<Instant> = None;
            loop {
                cx.background_executor().timer(Duration::from_millis(4)).await;
                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f64().min(0.05);
                if dt < 0.0075 {
                    continue;
                }
                last = now;
                let mut left = dt;
                while left > 0. {
                    let h = left.min(0.001);
                    let a = -k * (x - 1.) - c * v;
                    v += a * h;
                    x += v * h;
                    left -= h;
                }
                let work = Instant::now();
                let p = if open { x } else { 1. - x };
                let elapsed = now.duration_since(t0).as_secs_f64();
                match anim {
                    Anim::Ghost => {
                        ghost.setFrame_display(to_ns(R::lerp(from, to, p), ph), true);
                        let fade_in = if open { ((p - 0.86) / 0.1).clamp(0., 1.) } else { ((p - 0.14) / 0.1).clamp(0., 1.) };
                        panel.setAlphaValue(fade_in);
                        if crossed.is_none() && fade_in > 0. {
                            crossed = Some(now);
                        }
                    }
                    Anim::Fade => {
                        let f = (elapsed / 0.12).clamp(0., 1.);
                        let a = if open { f } else { 1. - f };
                        panel.setAlphaValue(a);
                        let off = 24. * if open { 1. - f } else { f };
                        panel.setFrame_display(to_ns(R { x: to.x + off, ..to }, ph), false);
                    }
                    Anim::Resize => {
                        panel.setFrame_display(to_ns(R::lerp(from, to, p), ph), true);
                    }
                }
                ticks.push(work.elapsed().as_secs_f64() * 1000.);
                prog.push((now, p));
                let settled = (x - 1.).abs() < 0.0015 && v.abs() < 0.02;
                let fade_done = anim == Anim::Fade && elapsed > 0.13;
                if (anim != Anim::Fade && settled) || fade_done || elapsed > 3. {
                    break;
                }
            }
            cx.update(|_| {
                if open {
                    panel.setAlphaValue(1.);
                    panel.setFrame_display(to_ns(to, ph), false);
                } else {
                    panel.setAlphaValue(0.);
                    panel.orderOut(None);
                }
                if anim == Anim::Ghost {
                    ghost.orderOut(None);
                }
            });
            // Let the last frames land, then read the frame stats.
            cx.background_executor().timer(Duration::from_millis(60)).await;
            let stats = gpui::frame_stats::take();
            let paints = GHOST_PAINTS.lock().unwrap().clone();
            let mut worst = 0f64;
            let mut worst_idx = 0usize;
            let mut hitches = 0;
            let mut gaps: Vec<f64> = Vec::new();
            for (i, w) in paints.windows(2).enumerate() {
                let g = w[1].duration_since(w[0]).as_secs_f64() * 1000.;
                gaps.push(g);
                if g > worst {
                    worst = g;
                    worst_idx = i;
                }
                if g > 25. {
                    hitches += 1;
                }
            }
            let first_paint_delay = paints.first().map(|p| p.duration_since(t0).as_secs_f64() * 1000.).unwrap_or(-1.);
            // Gaps in which the ghost rect actually moved by 2 px or more (a gap with no visible
            // motion is the settled spring tail, not a hitch).
            let mut moving_hitches = 0usize;
            let mut worst_moving = 0f64;
            for w in paints.windows(2) {
                let g = w[1].duration_since(w[0]).as_secs_f64() * 1000.;
                let at = |t: Instant| prog.iter().rev().find(|(pt, _)| *pt <= t).map(|(_, p)| *p).unwrap_or(0.);
                let moved = (at(w[1]) - at(w[0])).abs() * travel;
                if moved >= 2. && g > 25. {
                    moving_hitches += 1;
                }
                if moved >= 2. {
                    worst_moving = worst_moving.max(g);
                }
            }
            let n_body = gaps.len().saturating_sub(4);
            let worst_body = gaps.iter().take(n_body).cloned().fold(0., f64::max);
            let hitches_body = gaps.iter().take(n_body).filter(|g| **g > 25.).count();
            let mut sg = gaps.clone();
            sg.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med_gap = sg.get(sg.len() / 2).copied().unwrap_or(0.);
            let hitches_excl_first = gaps.iter().enumerate().filter(|(i, g)| **g > 25. && *i != 0).count();
            let res = AnimResult {
                ticks: ticks.len(),
                tick_ms: ticks.clone(),
                panel_renders: PANEL_RENDERS.load(Ordering::Relaxed) - renders0,
                ghost_paints: paints.len(),
                worst_paint_gap_ms: worst,
                hitches_gt2: hitches,
                duration_ms: t0.elapsed().as_secs_f64() * 1000.,
            };
            let mean = ticks.iter().sum::<f64>() / ticks.len().max(1) as f64;
            let max = ticks.iter().cloned().fold(0., f64::max);
            let mut sorted = ticks.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let p95 = sorted.get(sorted.len() * 95 / 100).copied().unwrap_or(0.);
            log(format!(
                "ANIM {anim:?} {} ticks={} mean_ms={mean:.3} p95_ms={p95:.3} max_ms={max:.3} \
                 gpui_frames={} layout={} paint={} refresh={} draw_avg_ms={:.3} draw_max_ms={:.3} \
                 panel_renders={} ghost_paints={} worst_paint_gap_ms={worst:.1} hitches>2fr={hitches} hitches_excl_first_gap={hitches_excl_first} worst_gap_idx={worst_idx}/{} moving_hitches={moving_hitches} worst_moving_gap_ms={worst_moving:.1} worst_gap_excl_last4_ms={worst_body:.1} hitches_excl_last4={hitches_body} median_gap_ms={med_gap:.1} first_paint_after_start_ms={first_paint_delay:.1} dur_ms={:.0}",
                if open { "open" } else { "close" },
                ticks.len(),
                stats.frames,
                stats.layout_frames,
                stats.paint_frames,
                stats.refresh_frames,
                stats.draw_time.as_secs_f64() * 1000. / stats.frames.max(1) as f64,
                stats.max_draw.as_secs_f64() * 1000.,
                res.panel_renders,
                res.ghost_paints,
                gaps.len(),
                res.duration_ms
            ));
            LAST_ANIM.with(|l| *l.borrow_mut() = Some(res));
            cx.update(|_| with(|s| s.busy_anim = false));
        })
        .detach();
    }

    fn show_card(gen_: u64, i: usize, cx: &mut App) {
        let ok = with(|s| s.hover_gen == gen_ && !s.busy_anim);
        if !ok {
            return;
        }
        let (card, ph) = with(|s| (s.card.clone().unwrap(), s.primary_h));
        let seat = seat_rect(i);
        let r = R {
            x: seat.x - 8. - 150.,
            y: seat.y + 4.,
            w: 150.,
            h: 36.,
        };
        card.setFrame_display(to_ns(r, ph), false);
        card.orderFrontRegardless();
        if let Some(h) = with(|s| s.card_handle) {
            let _ = h.update(cx, |c, _, cx| {
                c.0 = i;
                cx.notify();
            });
        }
        log(format!(
            "HOVER CARD shown for seat {i} after 300 ms (keyWindow={})",
            key_window_name()
        ));
    }
    fn hide_card() {
        if let Some(card) = with(|s| s.card.clone()) {
            card.orderOut(None);
        }
    }

    // --------------------------------------------------------- native menu

    objc2::define_class!(
        #[unsafe(super(NSMenuItem))]
        #[name = "SpikeMenuItem"]
        #[thread_kind = objc2::MainThreadOnly]
        #[ivars = String]
        struct Item;
        impl Item {
            #[unsafe(method(runSpike:))]
            fn run(&self, _: Option<&AnyObject>) {
                log(format!("MENU item picked: {}", self.ivars()));
            }
        }
    );
    impl Item {
        fn new(mtm: MainThreadMarker, title: &str) -> Retained<Self> {
            use objc2::{AnyThread, sel};
            let this = mtm.alloc().set_ivars(title.to_string());
            let item: Retained<Self> = unsafe {
                msg_send![super(this), initWithTitle: &*NSString::from_str(title), action: Some(sel!(runSpike:)), keyEquivalent: &*NSString::from_str("")]
            };
            unsafe { item.setTarget(Some(&item)) };
            item
        }
    }

    fn show_menu(i: usize) {
        let mtm = MainThreadMarker::new().unwrap();
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        for t in ["Open in main window", "Hide dock", "Dock settings"] {
            menu.addItem(&Item::new(mtm, t));
        }
        let (dock, ph) = with(|s| (s.dock.clone().unwrap(), s.primary_h));
        let seat = seat_rect(i);
        let view = dock.contentView().unwrap();
        // Window local point of the seat's centre (NSView is not flipped for the content view).
        let d = with(|s| s.dock_rect);
        let pt = NSPoint::new(seat.x + 22. - d.x, d.h - (seat.y + 22. - d.y));
        let _ = ph;
        snapshot("menu before");
        with(|s| {
            s.menu = Some(menu.clone());
            s.menu_open = true;
        });
        if with(|s| s.args.scenario == "keys") {
            // Close it by itself after 700 ms so the automated run does not hang.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                unsafe {
                    dispatch_async_f(
                        &raw const _dispatch_main_q,
                        std::ptr::null_mut(),
                        cancel_menu,
                    );
                }
            });
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                unsafe {
                    dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), menu_mid);
                }
            });
        }
        menu.popUpMenuPositioningItem_atLocation_inView(None, pt, Some(&view));
        with(|s| s.menu_open = false);
        snapshot("menu after close");
    }
    unsafe extern "C" {
        static _dispatch_main_q: std::ffi::c_void;
        fn dispatch_async_f(
            q: *const std::ffi::c_void,
            ctx: *mut std::ffi::c_void,
            f: extern "C" fn(*mut std::ffi::c_void),
        );
        fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
        fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
    }
    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    extern "C" fn cancel_menu(_: *mut std::ffi::c_void) {
        if let Some(m) = with(|s| s.menu.clone()) {
            m.cancelTracking();
        }
    }
    extern "C" fn menu_mid(_: *mut std::ffi::c_void) {
        snapshot("menu open (tracking)");
    }

    // --------------------------------------------------- event injection

    fn inject_mouse(win: &NSWindow, kind: NSEventType, gx: f64, gy: f64, clicks: isize) {
        let ph = with(|s| s.primary_h);
        let f = win.frame();
        let lx = gx - f.origin.x;
        let ly = (ph - gy) - f.origin.y;
        let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            NSPoint::new(lx, ly),
            NSEventModifierFlags::empty(),
            0.0,
            win.windowNumber(),
            None,
            0,
            clicks,
            1.0,
        );
        if let Some(ev) = ev {
            // AppKit drops synthetic mouse events for a window of an inactive app, so the event is
            // handed straight to GPUI's content view (the view's own handlers still run).
            let view = gpui_view(win).unwrap();
            match kind {
                NSEventType::MouseMoved => unsafe {
                    let _: () = msg_send![&*view, mouseMoved: &*ev];
                },
                NSEventType::LeftMouseDown => unsafe {
                    let _: () = msg_send![&*view, mouseDown: &*ev];
                },
                NSEventType::LeftMouseUp => unsafe {
                    let _: () = msg_send![&*view, mouseUp: &*ev];
                },
                NSEventType::RightMouseDown => unsafe {
                    let _: () = msg_send![&*view, rightMouseDown: &*ev];
                },
                NSEventType::RightMouseUp => unsafe {
                    let _: () = msg_send![&*view, rightMouseUp: &*ev];
                },
                _ => {}
            }
        }
    }
    fn kind_of_click(_r: bool) {}
    fn click(win: &NSWindow, gx: f64, gy: f64, right: bool) {
        if win.canBecomeKeyWindow() && matches!(kind_of_click(right), _) {
            // AppKit makes a key-capable non-activating panel key on a click.
            win.makeKeyWindow();
        }
        // Move first so GPUI's hit-test knows the pointer position, like a real pointer.
        inject_mouse(win, NSEventType::MouseMoved, gx, gy, 0);
        let (d, u) = if right {
            (NSEventType::RightMouseDown, NSEventType::RightMouseUp)
        } else {
            (NSEventType::LeftMouseDown, NSEventType::LeftMouseUp)
        };
        inject_mouse(win, d, gx, gy, 1);
        inject_mouse(win, u, gx, gy, 1);
    }

    fn open_finder() {
        let _ = std::process::Command::new("open")
            .args(["-a", "Finder"])
            .status();
    }

    // --------------------------------------------------------------- setup

    fn cpu_secs() -> f64 {
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
        let t = |tv: libc::timeval| tv.tv_sec as f64 + tv.tv_usec as f64 / 1e6;
        t(ru.ru_utime) + t(ru.ru_stime)
    }

    fn opts(bounds: R, display: Option<DisplayId>, id: &str) -> WindowOptions {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(bounds.x as f32), px(bounds.y as f32)),
                size: size(px(bounds.w as f32), px(bounds.h as f32)),
            })),
            display_id: display,
            kind: WindowKind::PopUp,
            titlebar: None,
            is_resizable: false,
            is_minimizable: false,
            is_movable: std::env::var_os("SPIKE_MOVABLE").is_some(),
            window_background: if std::env::var_os("SPIKE_OPAQUE").is_some() {
                WindowBackgroundAppearance::Opaque
            } else {
                WindowBackgroundAppearance::Transparent
            },
            window_min_size: Some(size(px(10.), px(10.))),
            app_id: Some(format!("app.zptah.desktop.spike.{id}")),
            ..Default::default()
        }
    }

    pub fn main() {
        let args = parse();
        let _ = std::fs::create_dir_all("/tmp/agent-dock-spike");
        let f =
            std::fs::File::create(format!("/tmp/agent-dock-spike/{}.log", args.scenario)).unwrap();
        let _ = LOGFILE.set(std::sync::Mutex::new(f));
        START.get_or_init(Instant::now);
        log(format!(
            "SESSION screen locked: {} (results are INVALID for visibility, CPU, key and frame items while locked)",
            session_locked()
        ));
        log(format!(
            "args {args:?}; profile={}",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
        ));
        let platform = gpui_platform::current_platform(false);
        Application::with_platform(platform).run(move |cx: &mut App| {
            setup(args, cx);
        });
    }

    fn setup(args: Args, cx: &mut App) {
        let mtm = MainThreadMarker::new().unwrap();
        let display = cx.primary_display().expect("display");
        let vb = display.visible_bounds();
        let vis = R {
            x: vb.origin.x.into(),
            y: vb.origin.y.into(),
            w: vb.size.width.into(),
            h: vb.size.height.into(),
        };
        let primary_h: f64 = display.bounds().size.height.into();
        let rows = args.seats.min(12);
        let dock_w = if args.mode == Mode::C { SEAT } else { 220. };
        let dock_h = rows as f64 * SEAT;
        let dock_rect = R {
            x: vis.x + vis.w - dock_w - 8.,
            y: vis.y + (vis.h - dock_h) / 2.,
            w: dock_w,
            h: dock_h,
        };
        log(format!(
            "display visible={vis:?} primary_h={primary_h} dock={dock_rect:?} (NSScreen max fps hint: {})",
            "ProMotion built-in"
        ));
        ST.with(|s| {
            *s.borrow_mut() = Some(State {
                args: args.clone(),
                primary_h,
                vis,
                dock_rect,
                dock: None,
                panel: None,
                ghost: None,
                card: None,
                panel_handle: None,
                card_handle: None,
                names: HashMap::new(),
                selected: None,
                busy_anim: false,
                hover_gen: 0,
                menu: None,
                menu_open: false,
                a_toggles: 0,
            })
        });

        // Key-window observer: every transition, exact.
        {
            use objc2_foundation::NSNotificationCenter;
            let center = NSNotificationCenter::defaultCenter();
            let block =
                block2::RcBlock::new(|n: std::ptr::NonNull<objc2_foundation::NSNotification>| {
                    let obj = unsafe { n.as_ref().object() };
                    if let Some(obj) = obj {
                        let name = name_of_ptr(&*obj as *const AnyObject as usize);
                        match name {
                            "dock" => {
                                DOCK_BECAME_KEY.fetch_add(1, Ordering::Relaxed);
                            }
                            "ghost" => {
                                GHOST_BECAME_KEY.fetch_add(1, Ordering::Relaxed);
                            }
                            "card" => {
                                CARD_BECAME_KEY.fetch_add(1, Ordering::Relaxed);
                            }
                            _ => {}
                        }
                        log(format!(
                            "KEY: {name} became key window (appActive={} frontmost={})",
                            app_active(),
                            frontmost()
                        ));
                    }
                });
            unsafe {
                let _ = center.addObserverForName_object_queue_usingBlock(
                    Some(&NSString::from_str("NSWindowDidBecomeKeyNotification")),
                    None,
                    None,
                    &block,
                );
            }
            std::mem::forget(block);
        }

        let did = Some(display.id());
        let scenario = args.scenario.clone();
        let c8 = args.c8.clone();

        // C8 scenario builds its own windows.
        if scenario == "c8" {
            c8_setup(&args, cx, did);
            return;
        }

        // The dock.
        let seats = args.seats;
        let mode = args.mode;
        let working = args.working || scenario == "working";
        let dock_h_view = cx
            .open_window(opts(dock_rect, did, "dock"), move |window, cx| {
                let win = ns_window(window).unwrap();
                let never_key = with(|s| s.args.key == KeyMode::Vendor);
                configure(&win, LEVEL_DOCK, never_key, mode == Mode::A);
                with(|s| s.dock = Some(win));
                cx.new(|_| Dock {
                    seats,
                    mode,
                    working,
                    blink: false,
                    hover: None,
                    scroll: ScrollHandle::new(),
                })
            })
            .expect("dock");
        // The panel (real, hidden).
        let panel_rect = panel_rect_for(0);
        let panel_h = cx
            .open_window(
                WindowOptions {
                    is_resizable: true,
                    ..opts(panel_rect, did, "panel")
                },
                |window, cx| {
                    let win = ns_window(window).unwrap();
                    configure(&win, LEVEL_PANEL, false, false);
                    win.setMinSize(NSSize::new(10., 10.));
                    win.setHasShadow(true);
                    win.setAlphaValue(0.);
                    win.orderOut(None);
                    with(|s| s.panel = Some(win));
                    let focus = cx.focus_handle();
                    cx.new(|_| Panel {
                        selected: 0,
                        typed: String::new(),
                        focus,
                    })
                },
            )
            .expect("panel");
        with(|s| s.panel_handle = Some(panel_h));
        // The ghost.
        let _ = cx
            .open_window(opts(seat_rect(0), did, "ghost"), |window, cx| {
                let win = ns_window(window).unwrap();
                configure(&win, LEVEL_PANEL, true, true);
                win.setMinSize(NSSize::new(1., 1.));
                win.orderOut(None);
                with(|s| s.ghost = Some(win));
                cx.new(|_| Ghost)
            })
            .expect("ghost");
        // The hover card.
        let card_h = cx
            .open_window(
                opts(
                    R {
                        x: 0.,
                        y: 0.,
                        w: 150.,
                        h: 36.,
                    },
                    did,
                    "card",
                ),
                |window, cx| {
                    let win = ns_window(window).unwrap();
                    configure(&win, LEVEL_DOCK, true, true);
                    win.orderOut(None);
                    with(|s| s.card = Some(win));
                    cx.new(|_| Card(0))
                },
            )
            .expect("card");
        with(|s| s.card_handle = Some(card_h));
        if mode != Mode::C {
            // A stand-in for "the app below": must receive clicks on the dock's empty area.
            let r = R {
                x: dock_rect.x,
                y: dock_rect.y,
                w: dock_rect.w - SEAT,
                h: dock_rect.h,
            };
            let _ = cx.open_window(opts(r, did, "target"), |window, cx| {
                let win = ns_window(window).unwrap();
                configure(&win, 10, false, false);
                cx.new(|_| Target)
            });
        }
        if mode == Mode::A {
            install_a_monitors();
        }
        let _ = (dock_h_view, c8);
        snapshot("after setup");
        cx.spawn(async move |cx| run_scenario(args, cx).await)
            .detach();
    }

    // ---- option A: ignoresMouseEvents toggled from the pointer position

    fn a_update() {
        let loc = NSEvent::mouseLocation();
        let ph = with(|s| s.primary_h);
        let (gx, gy) = (loc.x, ph - loc.y);
        let n = with(|s| s.args.seats.min(12));
        let inside = (0..n).any(|i| seat_rect(i).contains(gx, gy));
        if let Some(dock) = with(|s| s.dock.clone()) {
            let want_ignore = !inside;
            if dock.ignoresMouseEvents() != want_ignore {
                dock.setIgnoresMouseEvents(want_ignore);
                with(|s| s.a_toggles += 1);
            }
        }
    }
    fn install_a_monitors() {
        let global = block2::RcBlock::new(|_ev: std::ptr::NonNull<NSEvent>| a_update());
        let local = block2::RcBlock::new(|ev: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
            a_update();
            ev.as_ptr()
        });
        let g = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::MouseMoved,
            &global,
        );
        let l = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::MouseMoved, &local)
        };
        std::mem::forget((global, local, g, l));
        log("A: global and local mouse-moved monitors installed (pointer source)");
    }

    // ------------------------------------------------------------ scenarios

    async fn sleep(cx: &mut AsyncApp, ms: u64) {
        cx.background_executor()
            .timer(Duration::from_millis(ms))
            .await;
    }

    async fn run_scenario(args: Args, cx: &mut AsyncApp) {
        match args.scenario.as_str() {
            "clickthru" => clickthru(&args, cx).await,
            "keys" => keys(&args, cx).await,
            "anim" => anim(&args, cx).await,
            "idle" | "working" => idle(&args, cx).await,
            "capture" => capture(&args, cx).await,
            "keyhold" => keyhold(&args, cx).await,
            _ => live(&args, cx).await,
        }
        log("scenario done");
        cx.update(|cx| cx.quit());
    }

    async fn clickthru(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 500).await;
        let n = args.seats.min(12);
        let (dock_no, d, ph) = cx.update(|_| {
            with(|s| {
                (
                    s.dock.as_ref().unwrap().windowNumber(),
                    s.dock_rect,
                    s.primary_h,
                )
            })
        });
        log(format!(
            "CLICKTHRU mode={:?} dockWindowNo={dock_no} dock={d:?}",
            args.mode
        ));
        // Points in global top-left coords.
        let seat_pt = (d.x + d.w - 22., d.y + 22.);
        let gap_pt = (d.x + 4., d.y + 100.); // empty dock area (A/B only; in C there is none)
        let above = (d.x + d.w - 22., d.y - 10.);
        let probe = |label: &str, pt: (f64, f64)| {
            let ns = NSPoint::new(pt.0, ph - pt.1);
            let mtm = MainThreadMarker::new().unwrap();
            let no = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(ns, 0, mtm);
            let name = name_of_number(no);
            log(format!(
                "  hit-test {label} at {pt:?}: windowNumberAtPoint={no} -> {name} (ignoresMouseEvents={})",
                with(|s| s.dock.as_ref().unwrap().ignoresMouseEvents())
            ));
        };
        if args.mode == Mode::A {
            // Pointer far away: dock must ignore events everywhere.
            unsafe { CGWarpMouseCursorPosition(CGPoint { x: 100., y: 100. }) };
            sleep(cx, 100).await;
            cx.update(|_| a_update());
            probe("A pointer far, seat point", seat_pt);
            probe("A pointer far, empty point", gap_pt);
            // Pointer on a seat: dock must accept.
            unsafe {
                CGWarpMouseCursorPosition(CGPoint {
                    x: seat_pt.0,
                    y: seat_pt.1,
                })
            };
            sleep(cx, 100).await;
            let toggles_before = with(|s| s.a_toggles);
            log(format!(
                "  A: monitor-driven toggles after warp (no manual call) = {toggles_before}"
            ));
            let t_toggle = Instant::now();
            cx.update(|_| a_update());
            // How long until the window server routes the seat point to the dock?
            let mut flip_ms = -1.0;
            for _ in 0..400 {
                let ns = NSPoint::new(seat_pt.0, ph - seat_pt.1);
                let no = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                    ns,
                    0,
                    MainThreadMarker::new().unwrap(),
                );
                if no == dock_no {
                    flip_ms = t_toggle.elapsed().as_secs_f64() * 1000.;
                    break;
                }
                sleep(cx, 1).await;
            }
            log(format!(
                "  A: setIgnoresMouseEvents(false) -> window server routes the seat point to the dock after {flip_ms:.1} ms (-1 = never within 400 ms)"
            ));
            probe("A pointer on seat, seat point", seat_pt);
            probe("A pointer on seat, empty point", gap_pt);
            unsafe { CGWarpMouseCursorPosition(CGPoint { x: 100., y: 100. }) };
            sleep(cx, 50).await;
            let t_toggle = Instant::now();
            cx.update(|_| a_update());
            let mut flip_ms = -1.0;
            for _ in 0..400 {
                let ns = NSPoint::new(seat_pt.0, ph - seat_pt.1);
                let no = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
                    ns,
                    0,
                    MainThreadMarker::new().unwrap(),
                );
                if no != dock_no {
                    flip_ms = t_toggle.elapsed().as_secs_f64() * 1000.;
                    break;
                }
                sleep(cx, 1).await;
            }
            log(format!(
                "  A: setIgnoresMouseEvents(true) -> seat point passes through after {flip_ms:.1} ms"
            ));
        } else {
            probe("seat point", seat_pt);
            if args.mode == Mode::B {
                probe("empty dock area", gap_pt);
            }
            probe("just above the column (outside dock)", above);
            for i in 0..n {
                let g = (d.x + d.w - 1., d.y + i as f64 * SEAT + 0.5);
                let _ = g;
            }
            // Corners of the first seat tile, to see whether rounded/transparent corners leak.
            probe(
                "seat tile top-left corner (1px in)",
                (d.x + d.w - SEAT + 1., d.y + 1.),
            );
        }
        // Does a click on an empty area reach the window below? Check what receives it.
        if args.mode != Mode::C {
            let before = CLICKS.load(Ordering::Relaxed);
            let dock = with(|s| s.dock.clone().unwrap());
            inject_mouse(&dock, NSEventType::LeftMouseDown, gap_pt.0, gap_pt.1, 1);
            inject_mouse(&dock, NSEventType::LeftMouseUp, gap_pt.0, gap_pt.1, 1);
            sleep(cx, 100).await;
            log(format!(
                "  injected click on empty area delivered to a seat handler: {}",
                CLICKS.load(Ordering::Relaxed) > before
            ));
        }
    }

    async fn keys(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 500).await;
        // Another app (whatever the owner has in front) stays frontmost; the spike never activates itself.
        sleep(cx, 500).await;
        cx.update(|_| snapshot("baseline (another app frontmost)"));
        let mut anim_note = String::new();
        let dock = cx.update(|_| with(|s| s.dock.clone().unwrap()));
        let d = cx.update(|_| with(|s| s.dock_rect));
        let seat_xy = |i: usize| (d.x + d.w - 22., d.y + 22. + i as f64 * SEAT);
        let sample_task_stop = std::rc::Rc::new(std::cell::Cell::new(false));
        // 1 ms sampler of the key window while clicking.
        let stop = sample_task_stop.clone();
        let sampler = cx.spawn(async move |cx| {
            let mut last = String::new();
            while !stop.get() {
                sleep(cx, 1).await;
                let (kw, act) = cx.update(|_| (key_window_name(), app_active()));
                let cur = format!("{kw}/active={act}");
                if cur != last {
                    log(format!("SAMPLE keyWindow={kw} appActive={act}"));
                    last = cur;
                }
            }
        });
        for (step, seat) in [0usize, 5, 5, 2].into_iter().enumerate() {
            let (x, y) = seat_xy(seat);
            log(format!("--- step {step}: injected click on seat {seat}"));
            click(&dock, x, y, false);
            // While the panel animates and after: keyWindow must be the panel.
            for t in [20u64, 100, 300, 700] {
                sleep(cx, t.saturating_sub(if t == 20 { 0 } else { 0 })).await;
                cx.update(|_| snapshot(&format!("step {step} +{t}ms")));
            }
            let _ = &mut anim_note;
        }
        // Right-click menu on seat 3 (closes itself after 700 ms).
        let (x, y) = seat_xy(3);
        log("--- right-click menu on seat 3");
        cx.update(|_| snapshot("before menu"));
        click(&dock, x, y, true);
        sleep(cx, 1500).await;
        cx.update(|_| snapshot("after menu closed"));
        sample_task_stop.set(true);
        drop(sampler);
        log(format!(
            "KEYS SUMMARY key={:?}: dock became key {} time(s), ghost {} time(s), card {} time(s)",
            args.key,
            DOCK_BECAME_KEY.load(Ordering::Relaxed),
            GHOST_BECAME_KEY.load(Ordering::Relaxed),
            CARD_BECAME_KEY.load(Ordering::Relaxed),
        ));
        let _ = args;
    }

    async fn keyhold(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 800).await;
        let dock = cx.update(|_| with(|s| s.dock.clone().unwrap()));
        let d = cx.update(|_| with(|s| s.dock_rect));
        click(&dock, d.x + d.w - 22., d.y + 22., false);
        let t0 = Instant::now();
        let mut last = String::new();
        while t0.elapsed() < Duration::from_secs(8) {
            sleep(cx, 50).await;
            let cur = cx.update(|_| {
                format!(
                    "keyWindow={} appActive={} frontmost={}",
                    key_window_name(),
                    app_active(),
                    frontmost()
                )
            });
            if cur != last {
                log(format!(
                    "KEYHOLD t={:.2}s {cur}",
                    t0.elapsed().as_secs_f64()
                ));
                last = cur;
            }
        }
        log("KEYHOLD end");
        let _ = args;
    }

    async fn anim(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 800).await;
        let d = cx.update(|_| with(|s| s.dock_rect));
        let dock = cx.update(|_| with(|s| s.dock.clone().unwrap()));
        let seat_xy = |i: usize| (d.x + d.w - 22., d.y + 22. + i as f64 * SEAT);
        let cycles = 20;
        // 20 open/close cycles, switching seats every other cycle.
        let mut all_ms: Vec<f64> = Vec::new();
        let mut worst_gap = 0f64;
        let mut hitches = 0;
        let mut renders = 0;
        for c in 0..cycles {
            let seat = [1usize, 4, 7][c % 3];
            let (x, y) = seat_xy(seat);
            click(&dock, x, y, false); // open
            sleep(cx, 1100).await;
            if c % 2 == 1 {
                let (x2, y2) = seat_xy((seat + 3) % 12);
                click(&dock, x2, y2, false); // switch seat while open
                sleep(cx, 1100).await;
                let sel = cx.update(|_| with(|s| s.selected));
                if let Some(sel) = sel {
                    let (x3, y3) = seat_xy(sel);
                    click(&dock, x3, y3, false); // close
                }
            } else {
                click(&dock, x, y, false); // close
            }
            sleep(cx, 900).await;
            if let Some(r) = LAST_ANIM.with(|l| l.borrow().clone()) {
                all_ms.extend(r.tick_ms.iter());
                worst_gap = worst_gap.max(r.worst_paint_gap_ms);
                hitches += r.hitches_gt2;
                renders += r.panel_renders;
            }
        }
        all_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = all_ms.iter().sum::<f64>() / all_ms.len().max(1) as f64;
        let p99 = all_ms.get(all_ms.len() * 99 / 100).copied().unwrap_or(0.);
        let max = all_ms.last().copied().unwrap_or(0.);
        log(format!(
            "ANIM TOTAL anim={:?} (last of each cycle only for gap/hitch/render sums) driver_ticks={} per-tick main-thread ms: mean={mean:.3} p99={p99:.3} max={max:.3}; \
             worst ghost paint gap={worst_gap:.1} ms; hitches>2 frames (gap>25 ms)={hitches}; panel renders during close anims={renders}",
            args.anim,
            all_ms.len()
        ));
    }

    async fn idle(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 1000).await;
        // Blink: a timer every 5.2 s asks for about 150 ms of frames.
        let dock = cx.update(|cx| cx.windows().into_iter().find_map(|w| w.downcast::<Dock>()));
        let blink_dock = dock;
        let working = args.working || args.scenario == "working";
        if !working {
            if let Some(h) = blink_dock {
                cx.spawn(async move |cx| {
                    loop {
                        sleep(cx, 5200).await;
                        let t0 = Instant::now();
                        while t0.elapsed() < Duration::from_millis(150) {
                            let _ = cx.update(|cx| {
                                h.update(cx, |d, _w, cx| {
                                    d.blink = !d.blink;
                                    cx.notify();
                                })
                            });
                            sleep(cx, 16).await;
                        }
                        let _ = cx.update(|cx| {
                            h.update(cx, |d, _w, cx| {
                                d.blink = false;
                                cx.notify();
                            })
                        });
                    }
                })
                .detach();
            }
        }
        cx.update(|_| {
            gpui::frame_stats::enable();
            let _ = gpui::frame_stats::take();
        });
        let (c0, t0) = (cpu_secs(), Instant::now());
        sleep(cx, args.secs * 1000).await;
        let wall = t0.elapsed().as_secs_f64();
        let cpu = cpu_secs() - c0;
        let stats = cx.update(|_| gpui::frame_stats::take());
        log(format!(
            "CPU {} seats={} wall={wall:.0}s cpu={cpu:.3}s avg={:.3}% frames={} ({:.2}/s) draw_avg_ms={:.3}",
            args.scenario,
            args.seats,
            cpu / wall * 100.,
            stats.frames,
            stats.frames as f64 / wall,
            stats.draw_time.as_secs_f64() * 1000. / stats.frames.max(1) as f64
        ));
    }

    // ------------------------------------------------------------------ C8

    fn c8_setup(args: &Args, cx: &mut App, did: Option<DisplayId>) {
        let main_rect = R {
            x: 100.,
            y: 100.,
            w: 300.,
            h: 100.,
        };
        let hidden_cfg = args.c8.clone();
        let secs = args.secs;
        let main_h = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(100.), px(100.)),
                        size: size(px(300.), px(100.)),
                    })),
                    ..Default::default()
                },
                |_w, cx| cx.new(|_| Spinner),
            )
            .expect("main");
        let _ = (main_rect, did);
        let mut dock_id = None;
        if hidden_cfg != "off" {
            let r = R {
                x: 1500.,
                y: 200.,
                w: 44.,
                h: 12. * 44.,
            };
            let h = cx
                .open_window(opts(r, did, "c8dock"), |window, cx| {
                    let win = ns_window(window).unwrap();
                    configure(&win, LEVEL_DOCK, false, false);
                    cx.new(|_| Dock {
                        seats: 12,
                        mode: Mode::C,
                        working: false,
                        blink: false,
                        hover: None,
                        scroll: ScrollHandle::new(),
                    })
                })
                .expect("c8dock");
            dock_id = Some(h.window_id());
            if hidden_cfg == "excluded" {
                pulse::exclude_window(h.window_id());
            }
        }
        let _ = dock_id;
        cx.spawn(async move |cx| {
            sleep(cx, 1500).await;
            cx.update(|cx| {
                let v = cx
                    .windows()
                    .into_iter()
                    .map(|w| {
                        w.update(cx, |_, w, _| {
                            (
                                w.is_visible(),
                                ns_window(w).map(|n| n.occlusionState().bits()),
                            )
                        })
                        .unwrap()
                    })
                    .collect::<Vec<_>>();
                log(format!(
                    "C8 before hiding: (gpui is_visible, occlusion bits) = {v:?}"
                ));
            });
            // "Close to tray": hide the main window.
            let mtm_hide = cx.update(|cx| {
                main_h
                    .update(cx, |_, w, _| ns_window(w).map(|n| n.orderOut(None)))
                    .ok();
            });
            let _ = mtm_hide;
            sleep(cx, 1000).await;
            cx.update(|cx| {
                let v = cx
                    .windows()
                    .into_iter()
                    .map(|w| w.update(cx, |_, w, _| w.is_visible()).unwrap_or(false))
                    .collect::<Vec<_>>();
                log(format!(
                    "C8 config={hidden_cfg}: windows visible after hiding main = {v:?}"
                ));
            });
            gpui::frame_stats::enable();
            let _ = cx.update(|_| gpui::frame_stats::take());
            let (c0, t0) = (cpu_secs(), Instant::now());
            sleep(cx, secs * 1000).await;
            let wall = t0.elapsed().as_secs_f64();
            let cpu = cpu_secs() - c0;
            let st = cx.update(|_| gpui::frame_stats::take());
            log(format!(
                "C8 CPU config={hidden_cfg} wall={wall:.0}s cpu={cpu:.3}s avg={:.3}% gpui_frames={} ({:.1}/s)",
                cpu / wall * 100.,
                st.frames,
                st.frames as f64 / wall
            ));
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // -------------------------------------------------------------- capture

    async fn capture(args: &Args, cx: &mut AsyncApp) {
        sleep(cx, 800).await;
        for share in [1usize, 0] {
            let dock = cx.update(|_| with(|s| s.dock.clone().unwrap()));
            cx.update(|_| {
                let _: () = unsafe { msg_send![&*dock, setSharingType: share] };
            });
            sleep(cx, 400).await;
            let no = dock.windowNumber();
            let out = std::process::Command::new(format!(
                "{}/winlist",
                std::env::var("SPIKE_TOOLS").unwrap_or_else(|_| "/tmp/spk".into())
            ))
            .output();
            let txt = out
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            let line = txt
                .lines()
                .find(|l| l.contains(&format!("\"num\":{no},")))
                .unwrap_or("(dock not listed)");
            log(format!(
                "CAPTURE sharingType={share} (0=none 1=read-only): {line}"
            ));
            let path = format!("/tmp/agent-dock-spike/shot-sharing{share}.png");
            let st = std::process::Command::new("screencapture")
                .args(["-x", &path])
                .status();
            log(format!("  screencapture -x {path}: {st:?}"));
        }
        let _ = args;
    }

    async fn live(args: &Args, cx: &mut AsyncApp) {
        // Owner session: dock and panel stay up; counters are printed every 5 s.
        let t0 = Instant::now();
        sleep(cx, 1500).await;
        cx.update(|cx| {
            let ws = cx.windows();
            for w in ws {
                let r = w.update(cx, |_, window, _| {
                    let n = ns_window(window).unwrap();
                    let name = name_of_ptr(&*n as *const NSWindow as usize);
                    let occ = n.occlusionState().bits();
                    format!("{name}: gpui is_visible={} NSWindow.isVisible={} occlusionState={occ} (2 = visible) alpha={} level={}", window.is_visible(), n.isVisible(), n.alphaValue(), n.level())
                });
                log(format!("WINDOW {:?}", r));
            }
        });
        while t0.elapsed() < Duration::from_secs(args.secs) {
            sleep(cx, 5000).await;
            cx.update(|_| {
                log(format!(
                    "LIVE moves={} scrolls={} clicks={} panelKeys={} dockBecameKey={} keyWindow={} appActive={} frontmost={}",
                    MOVES.load(Ordering::Relaxed),
                    SCROLLS.load(Ordering::Relaxed),
                    CLICKS.load(Ordering::Relaxed),
                    PANEL_KEYS.load(Ordering::Relaxed),
                    DOCK_BECAME_KEY.load(Ordering::Relaxed),
                    key_window_name(),
                    app_active(),
                    frontmost()
                ));
            });
        }
    }
}
