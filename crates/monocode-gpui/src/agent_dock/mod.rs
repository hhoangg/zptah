//! The Agent Dock: an always-visible edge dock for the Monos (spec
//! `docs/superpowers/specs/2026-12-02-agent-dock.md`). This step holds the pure
//! logic, the platform window layer and the dock window with its seats and
//! badges, with no animation (springs are step 6, the panel and ghost step 5).
// Some pure helpers wait for the later steps; until then only the tests use them.
#![allow(dead_code)]

pub(crate) mod displays;
pub(crate) mod feed;
pub(crate) mod model;
pub(crate) mod motion;
pub(crate) mod placement;
pub(crate) mod platform;
pub(crate) mod settings;
pub(crate) mod status;
pub(crate) mod view;

use crate::monos::Monos;
use displays::{DisplayId, DisplayInfo, DisplayKey};
use feed::{DockSnapshot, Failures, Plan};
use gpui::{
    App, AppContext, Bounds, Context, Entity, Subscription, WeakEntity, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, point, px, size,
};
use model::{DockPresentation, SeatId, build_presentation};
use placement::Rect;
use platform::{DockWindowOptions, DockWindowPlatform};
use view::{DockAction, DockView};

const APP_ID: &str = "app.zptah.desktop.agent-dock";

/// The controller: owns the dock window, rebuilds the presentation when the
/// `Monos` entity or the displays change (5.2, no IPC).
pub(crate) struct AgentDock {
    monos: WeakEntity<Monos>,
    platform: Box<dyn DockWindowPlatform>,
    failures: Failures,
    last: Option<DockSnapshot>,
    presentation: DockPresentation,
    main_display: Option<gpui::DisplayId>,
    window: Option<WindowHandle<DockView>>,
    capture_hidden: bool,
    /// The display the window was opened on; a change reopens it.
    window_display: Option<gpui::DisplayId>,
    /// What the last placement was computed from.
    last_displays: Vec<DisplayInfo>,
    last_main: Option<gpui::DisplayId>,
    /// A coalesced sync is already queued (chat observers fire per token).
    sync_queued: bool,
    chat_subscriptions: std::collections::HashMap<String, Subscription>,
    subscriptions: Vec<Subscription>,
}

fn rect_of(bounds: Bounds<gpui::Pixels>) -> Rect {
    Rect::new(
        bounds.origin.x.as_f32(),
        bounds.origin.y.as_f32(),
        bounds.size.width.as_f32(),
        bounds.size.height.as_f32(),
    )
}

/// The connected displays as the pure model sees them. A `DisplayInfo` id is
/// the index into the returned GPUI ids.
pub(crate) fn display_infos(cx: &App) -> (Vec<gpui::DisplayId>, Vec<DisplayInfo>) {
    let primary = cx.primary_display().map(|d| d.id());
    let displays = cx.displays();
    let ids = displays.iter().map(|d| d.id()).collect();
    let infos = displays
        .iter()
        .enumerate()
        .map(|(index, d)| {
            let bounds = rect_of(d.bounds());
            DisplayInfo {
                id: index as DisplayId,
                key: DisplayKey {
                    uuid: d.uuid().ok().map(|u| u.to_string()),
                    bounds,
                },
                bounds,
                visible_bounds: rect_of(d.visible_bounds()),
                primary: Some(d.id()) == primary,
            }
        })
        .collect();
    (ids, infos)
}

impl AgentDock {
    pub(crate) fn new(monos: &Entity<Monos>, cx: &mut Context<Self>) -> Self {
        let weak = cx.weak_entity();
        let displays = cx.observe_displays(move |_, cx| {
            let _ = weak.update(cx, |this, cx| this.sync(cx));
        });
        let observe = cx.observe(monos, |this, _, cx| this.sync(cx));
        // The first sync waits until the `Monos` update that created us ends.
        Self::sync_later(cx);
        Self {
            monos: monos.downgrade(),
            platform: platform::platform(),
            failures: Failures::default(),
            last: None,
            presentation: DockPresentation::default(),
            main_display: None,
            window: None,
            capture_hidden: false,
            window_display: None,
            last_displays: Vec::new(),
            last_main: None,
            sync_queued: false,
            chat_subscriptions: Default::default(),
            subscriptions: vec![displays, observe],
        }
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> Option<WindowHandle<DockView>> {
        self.window
    }

    #[cfg(test)]
    pub(crate) fn main_display(&self) -> Option<gpui::DisplayId> {
        self.main_display
    }

    #[cfg(test)]
    pub(crate) fn presentation(&self) -> &DockPresentation {
        &self.presentation
    }

    /// Syncs once the current update, which may hold `Monos`, is over.
    fn sync_later(cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| this.sync(cx));
        });
    }

    /// The display of the main zptah window (D6 "Follow the main window").
    pub(crate) fn set_main_display(&mut self, id: Option<gpui::DisplayId>, cx: &mut Context<Self>) {
        if self.main_display != id {
            self.main_display = id;
            // Not inside the `Monos` update that is calling us.
            Self::sync_later(cx);
        }
    }

    /// Closes the window and drops the observers (the dock is off, D10).
    pub(crate) fn shutdown(&mut self, cx: &mut Context<Self>) {
        self.subscriptions.clear();
        self.chat_subscriptions.clear();
        self.close(cx);
    }

    fn close(&mut self, cx: &mut App) {
        if let Some(handle) = self.window.take() {
            // The window leaves the excluded set with it (11.1).
            crate::pulse::include_window(handle.window_id(), cx);
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        self.window_display = None;
    }

    /// Rebuilds the presentation and brings the window in line with it.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.subscriptions.is_empty() {
            return;
        }
        let Some(monos) = self.monos.upgrade() else {
            self.close(cx);
            return;
        };
        self.watch_chats(&monos, cx);
        let snapshot = monos.read(cx).dock_snapshot(cx);
        let (ids, infos) = display_infos(cx);
        if self.last.as_ref() == Some(&snapshot)
            && self.window.is_some()
            && self.last_displays == infos
            && self.last_main == self.main_display
        {
            return;
        }
        self.last_displays = infos.clone();
        self.last_main = self.main_display;
        let prefs = snapshot.prefs.clone();
        let (chief, inputs) = feed::seat_inputs(&snapshot, &mut self.failures);
        self.presentation = build_presentation(snapshot.monos_enabled, &inputs, chief);
        self.last = Some(snapshot);
        let main = self
            .main_display
            .and_then(|id| ids.iter().position(|d| *d == id))
            .map(|i| i as DisplayId);
        let plan = (prefs.agent_dock && self.platform.supported())
            .then(|| feed::plan(&prefs, &infos, main, self.presentation.seats.len()))
            .flatten();
        let Some(plan) = plan else {
            self.close(cx);
            return;
        };
        let display = ids.get(plan.display as usize).copied();
        // The rect is relative to its display, so another display reopens.
        if self.window.is_some() && self.window_display != display {
            self.close(cx);
            self.last_displays = infos;
            self.last_main = self.main_display;
        }
        let bounds = Bounds {
            origin: point(px(plan.rect.x), px(plan.rect.y)),
            size: size(px(plan.rect.w), px(plan.rect.h)),
        };
        let scale = prefs.scale();
        let hide = prefs.agent_dock_hide_capture;
        if let Some(handle) = self.window {
            let presentation = self.presentation.clone();
            let capture_changed = hide != self.capture_hidden;
            let updated = handle
                .update(cx, |view, window, cx| {
                    if capture_changed {
                        platform::platform().set_capture_hidden(window, hide);
                    }
                    if view.set(&presentation, scale) {
                        cx.notify();
                    }
                })
                .is_ok();
            if !updated {
                // The window is gone (closed behind our back): start over.
                crate::pulse::include_window(handle.window_id(), cx);
                self.window = None;
                self.window_display = None;
                self.sync(cx);
                return;
            }
            self.capture_hidden = hide;
            // Resizing runs AppKit callbacks that update GPUI, so it waits
            // until no entity or window update is on the stack.
            cx.spawn(async move |_, cx| {
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, window, _| {
                        platform::platform().set_frame(window, bounds)
                    });
                });
            })
            .detach();
            return;
        }
        self.open(&plan, display, bounds, cx);
    }

    /// Syncs when a chat changes, not only when `Monos` does: a background
    /// Mono that starts working or asks for approval does not notify `Monos`.
    fn watch_chats(&mut self, monos: &Entity<Monos>, cx: &mut Context<Self>) {
        let chats = monos.read(cx).dock_chats();
        self.chat_subscriptions
            .retain(|id, _| chats.iter().any(|(c, _)| c == id));
        for (id, chat) in chats {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.chat_subscriptions.entry(id)
            {
                slot.insert(cx.observe(&chat, |this, _, cx| this.queue_sync(cx)));
            }
        }
    }

    /// One sync per effect cycle however many chats changed.
    fn queue_sync(&mut self, cx: &mut Context<Self>) {
        if self.sync_queued {
            return;
        }
        self.sync_queued = true;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| {
                this.sync_queued = false;
                this.sync(cx);
            });
        });
    }

    fn open(
        &mut self,
        _plan: &Plan,
        display: Option<gpui::DisplayId>,
        bounds: Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let prefs = self
            .last
            .as_ref()
            .map(|s| s.prefs.clone())
            .unwrap_or_default();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            is_minimizable: false,
            // With no titlebar the top 36 px would swallow clicks as a drag zone.
            is_movable: false,
            // The dock is never the key window (C9): typing stays in the panel.
            can_become_key: false,
            display_id: display,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            app_id: Some(APP_ID.into()),
            ..Default::default()
        };
        let controller = cx.weak_entity();
        // The click runs inside the dock window's own event: the controller
        // must not touch that window until the event is over.
        let sink: view::ActionSink = std::rc::Rc::new(move |action, cx| {
            let controller = controller.clone();
            cx.defer(move |cx| {
                let _ = controller.update(cx, |dock, cx| dock.act(action, cx));
            });
        });
        let presentation = self.presentation.clone();
        let scale = prefs.scale();
        let window_options = DockWindowOptions::new(prefs.agent_dock_hide_capture);
        let result = cx.open_window(options, |window, cx| {
            platform::platform().configure(window, window_options);
            // The dock is always visible: it must not count for the pulse
            // clock's visibility and focus checks (C8).
            crate::pulse::exclude_window(window.window_handle().window_id(), cx);
            cx.new(|_| DockView::new(sink, presentation, scale))
        });
        match result {
            Ok(handle) => {
                self.window = Some(handle);
                self.window_display = display;
                self.capture_hidden = prefs.agent_dock_hide_capture;
            }
            Err(error) => log::warn!("agent dock window failed to open: {error}"),
        }
    }

    /// The user looks at a Mono (opened its panel from the dock, the tray or the
    /// hotkey): its failed dot clears until a newer failure, all four sources of
    /// 6.2.1 at once. `key` is the Mono's id, or `CHIEF_ID`.
    pub(crate) fn acknowledge(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.last else {
            return;
        };
        let Some(seat) = snapshot
            .chief
            .iter()
            .chain(&snapshot.monos)
            .find(|s| feed::failure_key(&s.input.id) == key)
        else {
            return;
        };
        self.failures.acknowledge(key, seat);
        // The acknowledgment alone changes no `Monos` state.
        self.last = None;
        Self::sync_later(cx);
    }

    pub(crate) fn act(&mut self, action: DockAction, cx: &mut Context<Self>) {
        match action {
            DockAction::OpenPanel(seat) => {
                let id = feed::failure_key(&seat);
                self.acknowledge(&id, cx);
                let Some(monos) = self.monos.upgrade() else {
                    return;
                };
                monos.update(cx, |monos, cx| match seat {
                    SeatId::Chief => monos.open_chief_panel(cx),
                    SeatId::Mono(id) => monos.open_floating(id, cx),
                });
            }
        }
    }
}
