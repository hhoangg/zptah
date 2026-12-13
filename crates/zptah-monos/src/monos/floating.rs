//! FloatingMonoChat.tsx: the menu bar's chat panel. It floats over other
//! apps without activating zptah, and its rail moves between Monos without
//! touching the workspace window's selection.
use super::channel_ui::{
    ChannelPanel, KEY_CONTEXT, NextThread, OpenThreadRequest, PreviousThread, Slot, Surface,
};
use super::chief_ui::CHIEF_ID;
use super::thread_page::{ThreadPage, ThreadPageEvent};
use super::*;
use gpui::{
    Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, size,
};
/// A 384pt conversation plus the 56pt Mono rail beside it (the dock panel is
/// the conversation only: 384pt).
const WIDTH: f32 = 440.;
const HEIGHT: f32 = 560.;
const MARGIN: f32 = 12.;
/// Where a panel opens (spec 8.1).
#[derive(Clone, Copy, Debug)]
pub enum Placement {
    /// Top right of the primary display: how the tray, the hotkey and the Chief
    /// open it.
    TopRight,
    /// Next to a dock seat.
    Dock(DockPlacement),
}
/// The panel's place next to a seat. The dock computes it with
/// `agent_dock::placement::panel_rect`; the rect is relative to its display,
/// like every window bound here.
#[derive(Clone, Copy, Debug)]
pub struct DockPlacement {
    pub display: Option<gpui::DisplayId>,
    pub panel: crate::agent_dock::placement::Rect,
    /// The dock animates the panel in: it is created, or shown, fully
    /// transparent so its layout is ready and nothing flashes (8.2).
    pub start_hidden: bool,
}
/// What `open_floating_at` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockOpen {
    /// No such Mono, or the Chief is off: nothing opened.
    Missing,
    /// The panel is, or is about to be, at its place.
    Placed,
    /// The Mono is shown in another panel (tray or hotkey): that one was
    /// focused and not moved (8.3).
    Focused,
}
fn dock_bounds(rect: crate::agent_dock::placement::Rect) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(rect.x), px(rect.y)),
        size: size(px(rect.w), px(rect.h)),
    }
}
pub struct Floating {
    owner: Entity<Monos>,
    pub selected: String,
    /// Hidden panels are kept for reuse; only a shown one owns its chat.
    shown: bool,
    /// The Mono whose composer last received focus here.
    focused: Option<String>,
    /// Made by the dock for its panel, so the very first draw (before
    /// `Monos::dock_panel` is stored) already knows it has no rail.
    dock_window: bool,
    /// The dock panel's chat: its opacity and its offset from its place, set by
    /// the dock's animation (a new chat fades in after a seat switch, the chat
    /// slides in while the panel opens). The panel's fill is not part of it, so
    /// it never blinks.
    content: (f32, (f32, f32)),
    /// The thread a Threads Mono's panel shows instead of its channel; kept across toggles.
    pub thread: Option<String>,
    /// The channel and the thread page, made when the panel first shows a Threads Mono.
    channel: Option<(String, Entity<ChannelPanel>)>,
    page: Option<(String, Entity<ThreadPage>)>,
    /// How many times the user moved this panel between a thread and the channel (see
    /// `open_thread` and `close_thread`). The app's own moves (a Mono switch, the dock opening
    /// the remembered thread) do not count: a background read compares it to tell them apart.
    user_moves: u64,
    _observe: Subscription,
}
fn hide(window: &mut Window) {
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    crate::traffic_lights::hide(window);
    #[cfg(any(not(target_os = "macos"), test, feature = "test-support"))]
    window.remove_window();
}
/// Blank chrome moves the panel, as `data-tauri-drag-region` does.
fn drag(window: &mut Window) {
    #[cfg(target_os = "macos")]
    window.start_window_move();
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}
/// A header button: 28pt, and it never starts a window move.
fn header_button(
    id: &'static str,
    label: &'static str,
    path: &'static str,
) -> gpui::Stateful<gpui::Div> {
    icon_button_hover(id, label, path, 0.08)
        .size(px(28.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}
fn status_label(state: &str) -> &'static str {
    match state {
        "working" => "Working",
        "needs-you" => "Needs you",
        _ => "Idle",
    }
}
/// MonoStatusDot and MonoStatus's dot: accent when it needs you, the Mono's
/// color while it works, grey at rest.
fn status_fill(state: &str, color: u32) -> gpui::Hsla {
    match state {
        "working" => rgb(color).into(),
        "needs-you" => accent_color(),
        _ => content(0.3),
    }
}
impl Floating {
    pub fn select(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected != id {
            self.thread = None;
            // The thread page and the channel belong to one Mono.
            self.page = None;
            self.channel = None;
        }
        self.selected = id.clone();
        self.focused = None;
        self.owner.update(cx, |owner, cx| {
            owner.ensure_chat_for(&id, cx);
            // The workspace may now show, or stop deferring to, this chat.
            cx.notify();
        });
        self.focus_chat(window, cx);
        cx.notify();
    }
    fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused.as_deref() == Some(&self.selected) {
            return;
        }
        if let Some(chat) = self.owner.read(cx).chat_for(&self.selected) {
            window.focus(&chat.read(cx).input.focus_handle(cx), cx);
            self.focused = Some(self.selected.clone());
        }
    }
    /// Whether the selected Mono has threads (the panel then shows its channel, not a chat).
    fn threads_mono(&self, cx: &App) -> bool {
        self.owner
            .read(cx)
            .roster
            .get(&self.selected)
            .is_some_and(|m| m.chat_type == ChatType::Threads)
    }
    /// The panel was shown again: the thread it holds open is pinned again (a hidden panel
    /// holds nothing), so an idle thread does not unload under it and load again at every draw.
    fn pin_shown_thread(&self, cx: &mut Context<Self>) {
        self.owner
            .update(cx, |owner, cx| owner.sync_shown_threads(cx));
    }
    /// The user moves the panel to a thread (T16): the move is counted (`user_moves`).
    pub fn open_thread(&mut self, thread: String, cx: &mut Context<Self>) {
        self.user_moves += 1;
        self.show_thread(thread, cx);
    }
    /// Swaps the panel to a thread and takes the thread's viewport. The app's own moves call
    /// this one, so a read that started before them does not mistake them for the user's.
    fn show_thread(&mut self, thread: String, cx: &mut Context<Self>) {
        self.thread = Some(thread.clone());
        let mono = self.selected.clone();
        self.owner.update(cx, |owner, cx| {
            owner
                .thread_ui
                .remembered
                .insert(mono.clone(), thread.clone());
            owner.claim_thread(&thread, Surface::Floating, cx);
            owner.load_thread_view(&mono, &thread, cx);
        });
        cx.notify();
    }
    /// Back to the channel. False when the panel was on the channel already.
    pub fn close_thread(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.thread.take().is_some();
        if was {
            self.user_moves += 1;
            let mono = self.selected.clone();
            self.owner
                .update(cx, |owner, _| owner.thread_ui.remembered.remove(&mono));
            cx.notify();
        }
        was
    }
    /// Focuses the composer of the channel or thread the panel shows.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.thread.is_some() {
            if let Some((_, page)) = &self.page {
                page.update(cx, |page, cx| page.focus_composer(window, cx));
            }
        } else if let Some((_, channel)) = &self.channel {
            channel.update(cx, |channel, cx| channel.focus_composer(window, cx));
        }
    }
    /// The Mono the panel's thread page is bound to (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn page_mono(&self, cx: &App) -> Option<String> {
        self.page
            .as_ref()
            .map(|(_, page)| page.read(cx).mono().to_owned())
    }
    /// The conversation the panel's reply composer is bound to (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn page_composer_conversation(&self, cx: &App) -> Option<Entity<Conversation>> {
        self.page
            .as_ref()
            .and_then(|(_, page)| page.read(cx).composer_conversation(cx))
    }
    /// The mode of the panel's reply composer (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn page_composer_mode(&self, cx: &App) -> Option<crate::conversation::MonoComposerMode> {
        self.page
            .as_ref()
            .and_then(|(_, page)| page.read(cx).composer_mode(cx))
    }
    /// Hidden as a tray toggle leaves it: the window stays and only `shown` is off (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn hide_in_place_for_test(&mut self) {
        self.shown = false;
        self.focused = None;
    }
    /// Whether the panel is shown (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_shown_for_test(&self) -> bool {
        self.shown
    }
    /// The thread the panel shows, if any.
    pub fn shown_thread(&self) -> Option<&str> {
        self.thread.as_deref()
    }
    /// The channel or the open thread of a Threads Mono (made once per Mono and thread).
    fn threads_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.selected.clone();
        if let Some(thread) = self.thread.clone() {
            if let Some((open, page)) = &mut self.page {
                *open = thread.clone();
                page.update(cx, |page, cx| page.set_thread(&mono, &thread, cx));
            }
            let page = match &self.page {
                Some((_, page)) => page.clone(),
                None => {
                    let owner = self.owner.clone();
                    let page = cx.new(|cx| {
                        ThreadPage::new(owner, mono.clone(), thread.clone(), Surface::Floating, cx)
                    });
                    cx.subscribe(&page, |this, _, event: &ThreadPageEvent, cx| match event {
                        ThreadPageEvent::Close => {
                            this.close_thread(cx);
                        }
                        ThreadPageEvent::Open(thread) => this.open_thread(thread.clone(), cx),
                    })
                    .detach();
                    self.page = Some((thread, page.clone()));
                    page
                }
            };
            return div().size_full().child(page).into_any_element();
        }
        let channel = match &self.channel {
            Some((open, channel)) if *open == mono => channel.clone(),
            _ => {
                let owner = self.owner.clone();
                owner.update(cx, |owner, cx| owner.ensure_channel(&mono, cx));
                let channel =
                    cx.new(|cx| ChannelPanel::new(owner, mono.clone(), Slot::Floating, cx));
                cx.subscribe(&channel, |this, _, request: &OpenThreadRequest, cx| {
                    this.open_thread(request.thread.clone(), cx)
                })
                .detach();
                self.channel = Some((mono, channel.clone()));
                channel
            }
        };
        div().size_full().child(channel).into_any_element()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn hide_for_test(&mut self) {
        self.shown = false;
        self.focused = None;
    }
    /// Sets the chat's opacity and offset (the dock panel's animation).
    pub(crate) fn set_content(&mut self, alpha: f32, offset: (f32, f32), cx: &mut Context<Self>) {
        if self.content != (alpha, offset) {
            self.content = (alpha, offset);
            cx.notify();
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn content_for_test(&self) -> (f32, (f32, f32)) {
        self.content
    }
    /// Whether this is the one panel the dock owns (8.3).
    fn is_dock_panel(&self, window: &Window, cx: &App) -> bool {
        self.owner
            .read(cx)
            .dock_panel
            .is_some_and(|panel| panel.window_id() == window.window_handle().window_id())
    }
    /// Esc in the dock's panel (8.3, O4): it closes the panel and never stops
    /// the turn. What the panel handles inside wins: a selection, a menu, a
    /// picker, or a pending "edit last turn" take the Escape and the panel stays.
    fn close_from_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.owner.read(cx).chat_for(&self.selected) {
            let handled = chat.update(cx, |chat, cx| {
                chat.dismiss_transient(window, cx) || chat.cancel_edit_last_turn(cx)
            });
            if handled {
                return;
            }
        }
        cx.stop_propagation();
        let dock = self.owner.read(cx).dock.clone();
        match dock {
            // The dock closes it with the close animation.
            Some(dock) => dock.update(cx, |dock, cx| dock.close_panel(cx)),
            None => {
                let owner = self.owner.clone();
                let app: &mut App = cx;
                app.defer(move |cx| owner.update(cx, |owner, cx| owner.hide_dock_panel(cx)));
            }
        }
    }
    /// `secondary-shift-]` and `[` in the panel: the next or previous thread of the list.
    fn walk(&mut self, delta: i64, cx: &mut Context<Self>) {
        let Some(current) = self.thread.clone() else {
            cx.propagate();
            return;
        };
        let mono = self.selected.clone();
        let (next, waiting) = self.owner.update(cx, |owner, cx| {
            let next = owner.walk_thread(&mono, &current, delta, Surface::Floating, cx);
            (
                next,
                owner.walk_waits_for_page(&mono, &current, delta, Surface::Floating),
            )
        });
        match next {
            Some(next) => self.open_thread(next, cx),
            None if waiting => {}
            None => cx.propagate(),
        }
    }
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = false;
        self.focused = None;
        hide(window);
        self.owner.update(cx, |_, cx| cx.notify());
    }
    fn rail(&self, roster: Vec<Mono>, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = self.owner.read(cx);
        // The Chief, when it is on, heads the rail; its tag and divider are drawn below its row.
        let chief_open = owner.chief_open_count();
        let entries: Vec<(Mono, bool)> = owner
            .identity_for(CHIEF_ID)
            .into_iter()
            .map(|m| (m, true))
            .chain(roster.into_iter().map(|m| (m, false)))
            .collect();
        let states: HashMap<String, String> = entries
            .iter()
            .map(|(m, _)| {
                let state = owner
                    .chat_for(&m.id)
                    .map(|c| c.read(cx).mono_status().to_owned())
                    .unwrap_or_else(|| "idle".into());
                (m.id.clone(), state)
            })
            .collect();
        div()
            .id("floating-mono-rail")
            .debug_selector(|| "floating-mono-rail".into())
            .role(Role::Navigation)
            .aria_label("Monos")
            .w(px(56.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            // Puts the first mascot's center level with the header's.
            .pt(px(17.))
            .pb_3()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .on_mouse_down(MouseButton::Left, |_, window, _| drag(window))
            .children(entries.into_iter().map(|(mono, is_chief)| {
                let id = mono.id.clone();
                let selected = id == self.selected;
                let state = states[&id].clone();
                let row = div()
                    .id(SharedString::from(format!("floating-mono-{id}")))
                    .group("floating-mono-row")
                    .relative()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w(px(4.))
                                    .h(px(if selected { 20. } else { 8. }))
                                    .rounded_r_full()
                                    .bg(content(1.))
                                    .when(!selected, |d| {
                                        d.opacity(0.)
                                            .group_hover("floating-mono-row", |s| s.opacity(1.))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("floating-mono-button-{id}")))
                            .debug_selector({
                                let id = id.clone();
                                move || format!("floating-mono-button-{id}")
                            })
                            .role(Role::Button)
                            .aria_label(mono.label())
                            .size(px(32.))
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .when(!selected, |d| d.opacity(0.4).hover(|s| s.opacity(1.)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(avatar::avatar(&mono.mascot, mono.color, "idle", 28., true))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.selected != id {
                                    this.select(id.clone(), window, cx);
                                }
                            })),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .right(px(10.))
                            .size(px(8.))
                            .rounded_full()
                            .border_1()
                            .border_color(shell_fill())
                            .bg(status_fill(&state, mono.color)),
                    )
                    // A proposal is waiting for the owner's Send.
                    .when(is_chief && chief_open > 0, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "floating-chief-badge".into())
                                .absolute()
                                .top(px(2.))
                                .left(px(10.))
                                .size(px(8.))
                                .rounded_full()
                                .border_1()
                                .border_color(shell_fill())
                                .bg(accent_color()),
                        )
                    });
                if is_chief {
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .child(row)
                        .child(super::chief_ui::chief_tags_stacked("chief-floating-rail"))
                        .child(div().h(px(1.)).w(px(28.)).my_1().bg(content(0.12)))
                        .into_any_element()
                } else {
                    row.into_any_element()
                }
            }))
            .child(
                div()
                    .id("floating-new-mono")
                    .role(Role::Button)
                    .aria_label("New mono")
                    .size(px(32.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(content(0.1))
                    .bg(content(0.05))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .group("floating-new-mono")
                    .hover(|s| s.bg(content(0.1)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        icon("plus", 14.)
                            .text_color(content(0.6))
                            .group_hover("floating-new-mono", |s| s.text_color(content(1.))),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        // Shown here in place of the chat that asked, as in
                        // Tauri; the workspace keeps its own selection.
                        let id = this.owner.update(cx, |owner, cx| {
                            let projects = owner
                                .roster
                                .get(&this.selected)
                                .map(|m| m.projects.clone())
                                .unwrap_or_default();
                            owner.create_floating(projects, cx)
                        });
                        this.select(id, window, cx);
                    })),
            )
    }
    fn header(
        &self,
        mono: &Mono,
        state: &str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_chief = mono.id == CHIEF_ID;
        // Why the Chief cannot answer (a harness it cannot run on), shown as its status line.
        let note = is_chief
            .then(|| self.owner.read(cx).chief_status.clone())
            .flatten();
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_3()
            .border_b_1()
            .border_color(content(0.08))
            .on_mouse_down(MouseButton::Left, |_, window, _| drag(window))
            .child(avatar::avatar(
                &mono.mascot,
                mono.color,
                state,
                28.,
                state == "idle",
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(28.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .line_height(px(16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(mono.label()),
                            )
                            .when(is_chief, |d| {
                                d.child(super::chief_ui::chief_tags("chief-floating-header"))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(content(0.45))
                            .child(
                                div()
                                    .size(px(8.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(status_fill(state, mono.color)),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "floating-status".into())
                                    .min_w_0()
                                    .truncate()
                                    .child(note.unwrap_or_else(|| status_label(state).into())),
                            ),
                    ),
            )
            .when(busy, |d| {
                d.child(
                    header_button("floating-stop", "Stop reply", "square")
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
            })
            .when(!is_chief, |d| {
                d.child(
                    header_button("floating-reveal", "Open in zptah", "external-link").on_click(
                        cx.listener(|this, _, window, cx| {
                            let id = this.selected.clone();
                            let owner = this.owner.clone();
                            let parent = owner.read(cx).parent_window;
                            // As Tauri's reveal: the workspace takes the chat over,
                            // so this panel steps aside.
                            this.close(window, cx);
                            let app: &mut App = cx;
                            app.defer(move |cx| {
                                if let Some(parent) = parent {
                                    let _ = parent.update(cx, |_, w, cx| {
                                        owner.update(cx, |m, cx| m.open(&id, w, cx));
                                        w.activate_window();
                                        cx.activate(true);
                                    });
                                }
                            });
                        }),
                    ),
                )
            })
            .child(
                header_button("floating-close", "Hide chat", "close")
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
    }
    /// A file chip or link in this panel's chat. The panel is small and floats over other apps,
    /// so the file opens in the workspace window, which comes forward for it.
    pub fn preview_path(&mut self, raw: &str, cx: &mut Context<Self>) {
        let owner = self.owner.read(cx);
        let (Some(parent), true) = (owner.parent_window, owner.owner.is_alive()) else {
            return;
        };
        let shell = owner.owner.clone();
        let projects = owner
            .roster
            .get(&self.selected)
            .map(|m| m.projects.clone())
            .unwrap_or_default();
        let raw = raw.to_owned();
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = parent.update(cx, |_, window, cx| {
                // The Mono's own projects decide where a relative link points, as in its chat.
                let roots = crate::file_links::candidate_roots(
                    crate::file_links::window_project(window, cx).as_deref(),
                    &projects,
                );
                let target = if roots.is_empty() {
                    raw
                } else {
                    let base = roots.first().map_or("", String::as_str);
                    let (path, location) = crate::file_links::resolve_link(&raw, base, &roots);
                    location.map_or(path.clone(), |(line, column)| {
                        format!("{path}:{line}:{column}")
                    })
                };
                window.activate_window();
                cx.activate(true);
                // Already resolved against the Mono's own projects: not a link of the active
                // cloud session's transcript, so no cloud lookup.
                let _ = shell.preview_local_path(&target, window, cx);
            });
        });
    }
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = self.owner.read(cx).chat_for(&self.selected) {
            chat.update(cx, |v, cx| v.stop_if_busy(cx));
        }
    }
}
impl gpui::Render for Floating {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = self.owner.read(cx).owner.clone();
        // Defer until this root releases its render lease; the shell snapshots
        // all floating selections together with its own visible panes.
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = shell.keep_visible_idle_agents(cx);
        });
        if self.focused.as_deref() != Some(&self.selected)
            && self.owner.read(cx).chat_for(&self.selected).is_some()
        {
            cx.defer_in(window, |this, window, cx| this.focus_chat(window, cx));
        }
        let owner = self.owner.read(cx);
        let chat = owner.chat_for(&self.selected);
        let roster = rail_monos(&owner.roster.monos, &self.selected);
        let mono = owner.identity_for(&self.selected);
        let failure = owner.error.clone();
        let (state, busy) = chat.as_ref().map_or(("idle".to_owned(), false), |c| {
            let c = c.read(cx);
            (c.mono_status().to_owned(), c.busy)
        });
        let threads = self.threads_mono(cx);
        let threads_body = if threads {
            self.threads_body(cx)
        } else {
            div().into_any_element()
        };
        let light = is_light();
        // The dock panel has no rail of its own: the dock is the Mono rail.
        let docked = self.dock_window || self.is_dock_panel(window, cx);
        let (alpha, offset) = self.content;
        div()
            .id("floating-mono")
            .size_full()
            // The dock panel's window is transparent: its card paints the one
            // dock fill with rounded corners and nothing around it.
            .when(!docked, |d| d.bg(shell_fill()))
            .text_color(content(1.))
            .font_family(crate::fonts::UI)
            .on_action(
                cx.listener(|this, event: &crate::file_preview::PreviewPath, _, cx| {
                    this.preview_path(&event.0, cx)
                }),
            )
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NextThread, _, cx| this.walk(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousThread, _, cx| this.walk(-1, cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    // A Threads Mono: Esc in a thread goes back to the channel (T16).
                    if this.close_thread(cx) {
                        cx.stop_propagation();
                        return;
                    }
                    // ... and in the channel it closes the panel.
                    if this.threads_mono(cx) && !this.is_dock_panel(window, cx) {
                        cx.stop_propagation();
                        this.close(window, cx);
                        return;
                    }
                    if this.is_dock_panel(window, cx) {
                        this.close_from_dock(window, cx);
                    } else {
                        this.stop(cx);
                    }
                }
            }))
            .child(
                // The card's spread shadow: it shades the rail and the gaps
                // around the chat, never the chat itself.
                div()
                    .size_full()
                    .when(!docked, |d| d.bg(black(if light { 0.05 } else { 0.28 })))
                    .flex()
                    .when(!docked, |d| d.child(self.rail(roster, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            // The dock panel is the dock's own fill with a 24 radius,
                            // no frame and no lighter card (the owner asked on
                            // 2026-12-05 for openbot's look).
                            .when(!docked, |d| {
                                d.my(px(6.)).mr(px(6.)).rounded(px(10.)).bg(floating_fill())
                            })
                            .when(docked, |d| {
                                d.rounded(px(crate::agent_dock::placement::PANEL_RADIUS))
                                    .bg(crate::agent_dock::look::dock_fill())
                            })
                            .overflow_hidden()
                            .child(
                                // The chat: only this fades and moves, never the
                                // card's fill (see `content`).
                                div()
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .when(offset != (0., 0.), |d| {
                                        d.relative().left(px(offset.0)).top(px(offset.1))
                                    })
                                    .when(alpha < 1., |d| d.opacity(alpha))
                                    .when(threads && self.thread.is_none(), |d| {
                                        d.when_some(mono.clone(), |d, mono| {
                                            d.child(self.header(&mono, &state, busy, cx))
                                        })
                                    })
                                    .when(!threads, |d| {
                                        d.when_some(mono.clone(), |d, mono| {
                                            d.child(self.header(&mono, &state, busy, cx))
                                        })
                                    })
                                    .map(|d| match (chat, mono) {
                                        _ if threads => {
                                            d.child(div().flex_1().min_h_0().child(threads_body))
                                        }
                                        (Some(chat), Some(_)) => {
                                            d.child(div().flex_1().min_h_0().child(chat))
                                        }
                                        (_, mono) => d.child(
                                            div()
                                                .flex_1()
                                                .min_h_0()
                                                .px_8()
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .justify_center()
                                                .gap_4()
                                                .when_some(mono, |d, mono| {
                                                    d.child(avatar::avatar(
                                                        &mono.mascot,
                                                        mono.color,
                                                        "idle",
                                                        48.,
                                                        true,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .text_size(px(13.))
                                                        .text_color(content(0.5))
                                                        .text_center()
                                                        .child(failure.unwrap_or_else(|| {
                                                            "Loading conversation…".into()
                                                        })),
                                                ),
                                        ),
                                    }),
                            ),
                    ),
            )
    }
}
/// The stand-in for a chat a floating panel shows; `show_here` brings it back to the surface
/// that draws this placeholder.
pub fn placeholder_surface(
    mono: &Mono,
    show_here: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    placeholder_with(mono, "is open in a floating chat.", show_here)
}
/// `placeholder_surface` with its own line after the Mono's name (a thread shown elsewhere).
pub fn placeholder_with(
    mono: &Mono,
    says: &str,
    show_here: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .debug_selector(|| "floating-placeholder".into())
        .flex_1()
        .min_h_0()
        .px_8()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .child(avatar::avatar(&mono.mascot, mono.color, "idle", 48., true))
        .child(
            div()
                .text_size(px(13.))
                .text_color(content(0.5))
                .text_center()
                .child(format!("{} {says}", mono.label())),
        )
        .child(
            crate::prefs::secondary_button("floating-show-here", "Show here", false, false)
                .child("Show here")
                .debug_selector(|| "floating-show-here".into())
                .on_click(show_here),
        )
        .into_any_element()
}
impl Monos {
    /// The Monos the shown floating panels hold, sorted. Surfaces that draw a
    /// chat elsewhere compare it to know when to swap the chat for a placeholder.
    pub fn floating_owned(&self, cx: &App) -> Vec<String> {
        let mut ids: Vec<String> = self
            .floating
            .iter()
            .filter_map(|window| window.downcast::<Floating>()?.read(cx).ok())
            .filter(|view| view.shown)
            .map(|view| view.selected.clone())
            .collect();
        ids.sort();
        ids
    }
    /// The threads the shown floating panels hold open.
    pub fn floating_threads(&self, cx: &App) -> Vec<String> {
        self.floating
            .iter()
            .filter_map(|window| window.downcast::<Floating>()?.read(cx).ok())
            .filter(|view| view.shown)
            .filter_map(|view| view.thread.clone())
            .collect()
    }
    /// A walk of a floating panel that waited for a page ends: the panels of `mono` that show
    /// `from` move to `to`. It is the user's walk (a hotkey), so it counts as a user move.
    pub(super) fn walk_floating_to(
        &mut self,
        mono: &str,
        from: &str,
        to: &str,
        cx: &mut Context<Self>,
    ) {
        let panels: Vec<_> = self
            .floating
            .iter()
            .filter_map(|window| window.downcast::<Floating>())
            .filter(|window| {
                window
                    .read(cx)
                    .is_ok_and(|view| view.selected == mono && view.thread.as_deref() == Some(from))
            })
            .collect();
        let to = to.to_owned();
        let app: &mut App = cx;
        app.defer(move |cx| {
            for panel in panels {
                let to = to.clone();
                let _ = panel.update(cx, |view, _, cx| view.open_thread(to, cx));
            }
        });
    }
    /// The newest thread of `mono` that needs input is read on the background executor, then
    /// every shown panel of the Mono opens it (a dock click never waits for the database).
    fn open_needs_input_from_store(&mut self, mono: &str, cx: &mut Context<Self>) {
        let (store, mono) = (self.store.clone(), mono.to_owned());
        let owner = mono.clone();
        // How often the user moved each panel so far: a panel the user moved while the read ran
        // keeps what it shows. The app's own moves (the Mono switch and the thread the dock
        // opens, both in steps deferred after this call) are not counted, so they do not stop
        // the read. A panel made after this call opens the remembered thread (if any).
        let remembered = self.thread_ui.remembered.get(&mono).cloned();
        let before: Vec<(gpui::WindowId, u64)> = self
            .floating
            .iter()
            .filter_map(|window| window.downcast::<Floating>())
            .filter_map(|window| {
                let view = window.read(cx).ok()?;
                Some((window.window_id(), view.user_moves))
            })
            .collect();
        use monocode_core::mono::threads as core;
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store).ok()?;
            let conn = core::open(&db)?;
            let filter = core::ThreadFilter {
                status: Some(core::ThreadStatus::NeedsInput),
                ..Default::default()
            };
            core::page(&conn, &owner, &filter, None)
                .ok()?
                .threads
                .into_iter()
                .next()
        });
        #[cfg(any(test, feature = "test-support"))]
        let gate = self.thread_ui.gates.needs_input.take();
        cx.spawn(async move |this, cx| {
            let found = work.await;
            #[cfg(any(test, feature = "test-support"))]
            super::channel_ui::pass_gate(gate).await;
            let Some(row) = found else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let thread = row.id.clone();
                this.thread_ui.rows.entry(thread.clone()).or_insert(row);
                // Whether the user moved a panel of the Mono (shown or hidden) since the read
                // started: nothing is remembered over that choice.
                // A panel whose walk waits for a page is the user's too: the walk ends on that
                // panel's thread, so the read must not move it away first.
                let unchanged = |window: &gpui::WindowHandle<Floating>, view: &Floating| {
                    let walking = view.thread.as_deref().is_some_and(|thread| {
                        this.walk_pending_at(&mono, thread, Surface::Floating)
                    });
                    !walking
                        && match before.iter().find(|(id, _)| *id == window.window_id()) {
                            Some((_, moves)) => *moves == view.user_moves,
                            None => remembered == view.thread,
                        }
                };
                let (mut any_shown, mut moved) = (false, false);
                for window in this
                    .floating
                    .iter()
                    .filter_map(|w| w.downcast::<Floating>())
                {
                    if let Ok(view) = window.read(cx)
                        && view.selected == mono
                    {
                        any_shown |= view.shown;
                        moved |= !unchanged(&window, view);
                    }
                }
                let panels: Vec<_> = this
                    .floating
                    .iter()
                    .filter_map(|window| window.downcast::<Floating>())
                    .filter(|window| {
                        window.read(cx).is_ok_and(|view| {
                            view.shown && view.selected == mono && unchanged(window, view)
                        })
                    })
                    .collect();
                // No panel yet (it is still being made): the next open finds the thread here.
                if panels.is_empty() && !any_shown && !moved {
                    this.thread_ui.remembered.insert(mono, thread.clone());
                }
                let app: &mut App = cx;
                app.defer(move |cx| {
                    for panel in panels {
                        let thread = thread.clone();
                        let _ = panel.update(cx, |view, _, cx| view.show_thread(thread, cx));
                    }
                });
            });
        })
        .detach();
    }
    /// A shown floating panel has this thread open.
    pub fn floating_shows_thread(&self, thread: &str, cx: &App) -> bool {
        self.floating_threads(cx).iter().any(|open| open == thread)
    }
    pub fn visible_idle_sessions(&self, cx: &App) -> Vec<i64> {
        let mut ids = self
            .chat()
            .into_iter()
            .map(|chat| chat.read(cx).summary.id)
            .collect::<Vec<_>>();
        for window in &self.floating {
            if let Some(window) = window.downcast::<Floating>()
                && let Ok(view) = window.read(cx)
                && view.shown
                && let Some(chat) = self.chat_for(&view.selected)
            {
                ids.push(chat.read(cx).summary.id);
            }
        }
        ids
    }
    /// A shown floating panel owns this Mono's chat. A conversation measures
    /// one viewport, so drawing it in two windows at once makes both relayout
    /// against each other every frame.
    pub fn floating_shows(&self, id: &str, cx: &App) -> bool {
        self.floating.iter().any(|window| {
            window
                .downcast::<Floating>()
                .and_then(|w| w.read(cx).ok())
                .is_some_and(|v| v.shown && v.selected == id)
        })
    }
    /// Stands in for a chat that a floating panel is showing.
    pub(super) fn floating_placeholder(&self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let id = mono.id.clone();
        placeholder_surface(
            mono,
            cx.listener(move |this, _, window, cx| {
                this.hide_floating(&id, cx);
                this.focus_active(window, cx);
            }),
        )
    }
    /// Hide every panel showing this Mono, so the workspace can draw it.
    pub fn hide_floating(&mut self, id: &str, cx: &mut Context<Self>) {
        for window in self.floating.clone() {
            if let Some(window) = window.downcast::<Floating>() {
                let _ = window.update(cx, |view, window, _| {
                    if view.shown && view.selected == id {
                        view.shown = false;
                        view.focused = None;
                        hide(window);
                    }
                });
            }
        }
        cx.notify();
    }
    /// Tauri's floating `create`: add a Mono without opening it in the
    /// workspace, so the panel that asked can show it.
    pub fn create_floating(&mut self, projects: Vec<String>, cx: &mut Context<Self>) -> String {
        let chat_type = self.prefs.mono_new_chat_type;
        let id = self.roster.create_with(projects, chat_type).id.clone();
        self.save(cx);
        self.ensure_chat(&id, cx);
        self.changed(cx);
        id
    }
    /// The panel of a seat, the way the tray and the hotkey open it. Only the macOS
    /// tray and hotkey call it outside the tests.
    #[cfg_attr(
        not(any(target_os = "macos", test, feature = "test-support")),
        allow(dead_code)
    )]
    pub fn open_floating(&mut self, id: String, cx: &mut Context<Self>) {
        self.open_floating_at(id, Placement::TopRight, cx);
    }
    /// `open_floating` with a place (8.1). `TopRight` is today's behavior.
    pub fn open_floating_at(
        &mut self,
        id: String,
        placement: Placement,
        cx: &mut Context<Self>,
    ) -> DockOpen {
        if self.identity_for(&id).is_none() {
            return DockOpen::Missing;
        }
        match placement {
            Placement::TopRight => {
                self.open_top_right(id, cx);
                DockOpen::Placed
            }
            Placement::Dock(dock) => self.open_at_dock(id, dock, cx),
        }
    }
    /// The one panel the dock owns, when it is shown: the Mono it shows.
    pub fn dock_panel_shown(&self, cx: &App) -> Option<String> {
        let view = self.dock_panel?.read(cx).ok()?;
        view.shown.then(|| view.selected.clone())
    }
    /// Hides the dock's panel, which stays stored for the next open. Never
    /// stops or cancels the turn it shows (O4).
    pub fn hide_dock_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.dock_panel {
            let _ = panel.update(cx, |view, window, _| {
                if view.shown {
                    view.shown = false;
                    view.focused = None;
                    hide(window);
                }
            });
        }
        cx.notify();
    }
    /// The last place the dock asked for.
    #[cfg(any(test, feature = "test-support"))]
    pub fn last_dock_placement_for_test(&self) -> Option<DockPlacement> {
        self.last_dock_placement
    }
    /// Moves the shown dock panel to `rect` on `display` and nothing else: no
    /// select, no focus, no activation, so a dock that follows the main window
    /// to another display never takes the keyboard from it.
    pub(crate) fn move_dock_panel(
        &mut self,
        display: Option<gpui::DisplayId>,
        rect: crate::agent_dock::placement::Rect,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.dock_panel.filter(|p| p.read(cx).is_ok()) else {
            return;
        };
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = panel.update(cx, |_, window, cx| {
                crate::agent_dock::platform::platform().set_alpha(window, 1.);
                crate::agent_dock::set_window_frame(window, display, rect, cx);
            });
        });
    }
    /// A seat's panel, from the dock (8.3): always the one `dock_panel` window.
    fn open_at_dock(
        &mut self,
        id: String,
        dock: DockPlacement,
        cx: &mut Context<Self>,
    ) -> DockOpen {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.last_dock_placement = Some(dock);
        }
        self.ensure_chat_for(&id, cx);
        // Looking at the Mono clears its failed dot (6.2.1), whoever opened it.
        self.acknowledge_dock_failures(&id, cx);
        // A Threads Mono with a thread that needs input opens on that thread (T16).
        let waiting = self.first_needs_input_thread(&id);
        if waiting.is_none() && self.is_threads(&id) {
            // The waiting thread is not in memory (a restart): read it in the background and
            // open it when it arrives.
            self.open_needs_input_from_store(&id, cx);
        }
        let open_thread = waiting.or_else(|| self.thread_ui.remembered.get(&id).cloned());
        // A Mono already shown in another panel: focus that one, do not move it.
        let mut other = None;
        for window in &self.floating {
            let Some(window) = window.downcast::<Floating>() else {
                continue;
            };
            if Some(window.window_id()) == self.dock_panel.map(|p| p.window_id()) {
                continue;
            }
            if window
                .read(cx)
                .is_ok_and(|view| view.shown && view.selected == id)
            {
                other = Some(window);
                break;
            }
        }
        if let Some(other) = other {
            // One panel at a time from the dock: one showing another Mono goes.
            if self
                .dock_panel_shown(cx)
                .as_deref()
                .is_some_and(|shown| shown != id)
            {
                self.hide_dock_panel(cx);
            }
            let app: &mut App = cx;
            app.defer(move |cx| {
                let wanted = open_thread.clone();
                let _ = other.update(cx, |view, window, cx| {
                    if let Some(thread) = wanted {
                        view.show_thread(thread, cx);
                    }
                    view.focus_chat(window, cx);
                    window.activate_window();
                    cx.notify();
                });
            });
            cx.notify();
            return DockOpen::Focused;
        }
        if let Some(panel) = self.dock_panel.filter(|p| p.read(cx).is_ok()) {
            let app: &mut App = cx;
            app.defer(move |cx| {
                let _ = panel.update(cx, |view, window, cx| {
                    // Hidden and in place before it is shown (8.2).
                    let platform = crate::agent_dock::platform::platform();
                    platform.set_alpha(window, if dock.start_hidden { 0. } else { 1. });
                    if dock.start_hidden {
                        // The window fades as a whole: the chat is fully opaque.
                        view.set_content(1., (0., 0.), cx);
                    }
                    crate::agent_dock::set_window_frame(window, dock.display, dock.panel, cx);
                    view.shown = true;
                    if view.selected != id {
                        view.select(id, window, cx);
                    }
                    if let Some(thread) = open_thread {
                        view.show_thread(thread, cx);
                    }
                    view.pin_shown_thread(cx);
                    view.focused = None;
                    view.focus_chat(window, cx);
                    // Key without activating: a panel never raises the app.
                    window.activate_window();
                    cx.notify();
                });
            });
            cx.notify();
            return DockOpen::Placed;
        }
        // The window is made in a deferred step: a second request before it exists
        // waits for it and then retargets that one panel, never opening another.
        if self.dock_panel_opening {
            self.dock_panel_request = Some((id, dock));
            return DockOpen::Placed;
        }
        self.dock_panel_opening = true;
        let owner = cx.entity();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(dock_bounds(dock.panel))),
            window_min_size: Some(size(px(370.), px(420.))),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_minimizable: false,
            display_id: dock.display,
            // Transparent: the card's rounded corners show what is behind them.
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("app.zptah.desktop.mono-chat".into()),
            ..Default::default()
        };
        let app: &mut App = cx;
        app.defer(move |cx| {
            let window_owner = owner.clone();
            let result = cx.open_window(options, |window, cx| {
                #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
                {
                    crate::traffic_lights::floating_panel(window, true);
                    crate::traffic_lights::no_shadow(window);
                }
                // Transparent from its first frame, so the swap with the ghost frame costs nothing.
                if dock.start_hidden {
                    crate::agent_dock::platform::platform().set_alpha(window, 0.);
                }
                cx.new(|cx| {
                    let observation = cx.observe(&window_owner, |_, _, cx| cx.notify());
                    Floating {
                        owner: window_owner,
                        selected: id,
                        shown: true,
                        focused: None,
                        dock_window: true,
                        content: (1., (0., 0.)),
                        thread: open_thread,
                        channel: None,
                        page: None,
                        user_moves: 0,
                        _observe: observation,
                    }
                })
            });
            owner.update(cx, |owner, cx| {
                owner.dock_panel_opening = false;
                let request = owner.dock_panel_request.take();
                match result {
                    Ok(handle) => {
                        owner.dock_panel = Some(handle);
                        owner.floating.push(handle.into());
                        // A seat clicked meanwhile: the one panel switches to it.
                        if let Some((id, dock)) = request {
                            owner.open_at_dock(id, dock, cx);
                        }
                    }
                    Err(e) => owner.error = Some(e.to_string()),
                }
                cx.notify();
            });
        });
        DockOpen::Placed
    }
    fn open_top_right(&mut self, id: String, cx: &mut Context<Self>) {
        self.ensure_chat_for(&id, cx);
        // Looking at the Mono clears its failed dot (6.2.1), whoever opened it.
        self.acknowledge_dock_failures(&id, cx);
        // Bring back the panel already on this Mono, else reuse a hidden one. The
        // dock's own panel is not reused, unless it already shows this Mono.
        let mut hidden = None;
        let mut shown = 0;
        for existing in &self.floating {
            let Some(existing) = existing.downcast::<Floating>() else {
                continue;
            };
            let Ok(view) = existing.read(cx) else {
                continue;
            };
            if view.shown {
                shown += 1;
            }
            let dock_owned = Some(existing.window_id()) == self.dock_panel.map(|p| p.window_id());
            if dock_owned && !(view.shown && view.selected == id) {
                continue;
            }
            if view.selected == id {
                hidden = Some(existing);
                break;
            }
            if !view.shown && hidden.is_none() {
                hidden = Some(existing);
            }
        }
        if let Some(existing) = hidden {
            let app: &mut App = cx;
            app.defer(move |cx| {
                let _ = existing.update(cx, |view, window, cx| {
                    view.shown = true;
                    if view.selected != id {
                        view.select(id, window, cx);
                    }
                    view.pin_shown_thread(cx);
                    view.focused = None;
                    view.focus_chat(window, cx);
                    // Key without activating: a panel never raises the app.
                    window.activate_window();
                    cx.notify();
                });
            });
            cx.notify();
            return;
        }
        let owner = cx.entity();
        let open_thread = self.thread_ui.remembered.get(&id).cloned();
        let display = cx.primary_display();
        let bounds = match &display {
            Some(display) => {
                let area = display.visible_bounds();
                let height = px(HEIGHT).min(area.size.height - px(2. * MARGIN));
                // Each further panel steps down and left, as Tauri's do.
                let offset = px((shown % 8) as f32 * 28.);
                Bounds {
                    origin: point(
                        area.origin.x + area.size.width - px(WIDTH + MARGIN) - offset,
                        area.origin.y + px(MARGIN) + offset,
                    ),
                    size: size(px(WIDTH), height),
                }
            }
            None => Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(370.), px(420.))),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_minimizable: false,
            display_id: display.map(|d| d.id()),
            window_background: crate::theme::window_backdrop(!is_light()),
            app_id: Some("app.zptah.desktop.mono-chat".into()),
            ..Default::default()
        };
        // Opening a window draws its root immediately. Release the manager's
        // mutable lease before Floating reads it during that first draw.
        let app: &mut App = cx;
        app.defer(move |cx| {
            let window_owner = owner.clone();
            let result = cx.open_window(options, |window, cx| {
                #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
                crate::traffic_lights::floating_panel(window, true);
                #[cfg(any(not(target_os = "macos"), test, feature = "test-support"))]
                let _ = window;
                cx.new(|cx| {
                    let observation = cx.observe(&window_owner, |_, _, cx| cx.notify());
                    Floating {
                        owner: window_owner,
                        selected: id,
                        shown: true,
                        focused: None,
                        dock_window: false,
                        content: (1., (0., 0.)),
                        thread: open_thread,
                        channel: None,
                        page: None,
                        user_moves: 0,
                        _observe: observation,
                    }
                })
            });
            owner.update(cx, |owner, cx| {
                match result {
                    Ok(handle) => owner.floating.push(handle.into()),
                    Err(e) => owner.error = Some(e.to_string()),
                }
                cx.notify();
            });
        });
    }
    pub(super) fn open_workspace(&self, id: i64, window: &Window, cx: &mut Context<Self>) {
        let owner = self.owner.clone();
        let handle = window.window_handle();
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.open(id, window, cx);
            });
        });
    }
    pub fn move_rail_drag(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((_, start, over)) = &mut self.drag {
            if event.pressed_button != Some(MouseButton::Left) {
                self.finish_reorder(cx);
                return;
            }
            if (event.position - *start).magnitude() > 5. {
                self.skip_click = true;
                *over = self.rail_bounds.iter().find_map(|(id, s)| {
                    s.get()
                        .filter(|b| b.contains(&event.position))
                        .map(|_| id.clone())
                });
            }
        }
    }
}

/// The Monos on the floating rail: hidden ones are left out, except the one the panel shows
/// (it was opened from a temporary dock seat and must stay on its own rail).
fn rail_monos(monos: &[Mono], selected: &str) -> Vec<Mono> {
    monos
        .iter()
        .filter(|m| !m.hidden || m.id == selected)
        .cloned()
        .collect()
}

#[cfg(test)]
mod rail_monos_tests {
    use super::*;

    fn mono(id: &str, hidden: bool) -> Mono {
        Mono {
            id: id.into(),
            hidden,
            ..Default::default()
        }
    }

    fn ids(monos: Vec<Mono>) -> Vec<String> {
        monos.into_iter().map(|m| m.id).collect()
    }

    #[test]
    fn the_floating_rail_skips_hidden_monos_except_the_selected_one() {
        let all = [mono("a", false), mono("h", true), mono("b", false)];
        assert_eq!(ids(rail_monos(&all, "a")), ["a", "b"]);
        assert_eq!(ids(rail_monos(&all, "h")), ["a", "h", "b"]);
    }
}
