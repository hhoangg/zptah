//! The thread page (spec 10.3, 10.4): header, root post, the "N replies" divider, the thread's
//! conversation and the reply composer. The right panel of the main window and the floating
//! panel draw the same entity; only the header differs (close X, or `<` back).
use super::channel_ui::{
    COMPOSER_GAP, KEY_CONTEXT, NextThread, Post, PreviousThread, Slot, Surface, post_element,
    status_pill,
};
use super::*;
use crate::conversation::{MonoComposer, MonoComposerMode, MonoDraftSubmitted};
use gpui::{EntityId, FontWeight};
use monocode_core::mono::threads::{ThreadSource, ThreadStatus};

/// What a thread page asks of its owner.
pub enum ThreadPageEvent {
    /// The close X, or Esc in the main window.
    Close,
    /// The next or previous thread of the filtered list.
    Open(String),
}

pub struct ThreadPage {
    owner: Entity<Monos>,
    mono: String,
    thread: String,
    surface: Surface,
    /// The composer and the conversation it was made for: a conversation that was dropped and
    /// loaded again is another entity, and gets another composer.
    composer: Option<(EntityId, Entity<MonoComposer>)>,
    /// The page moved to another thread by a key: its composer takes the keyboard when it exists
    /// (the old one is gone), so the next key press still reaches the page.
    refocus: bool,
    /// The text typed in the reply box of each report thread that has no session: the box is one
    /// draft of the surface, so each thread keeps its own text here while the page lives.
    drafts: HashMap<String, String>,
    _observe: Subscription,
}

impl EventEmitter<ThreadPageEvent> for ThreadPage {}

impl ThreadPage {
    pub fn new(
        owner: Entity<Monos>,
        mono: String,
        thread: String,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&owner, |_, _, cx| cx.notify());
        Self {
            owner,
            mono,
            thread,
            surface,
            composer: None,
            refocus: false,
            drafts: HashMap::new(),
            _observe: observe,
        }
    }

    /// Shows another thread, of the same Mono or of another one, in the same page.
    pub fn set_thread(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        if self.thread == thread && self.mono == mono {
            return;
        }
        self.stash_draft(cx);
        self.refocus = true;
        self.mono = mono.to_owned();
        self.thread = thread.to_owned();
        self.composer = None;
        cx.notify();
    }

    /// Keeps the text of the draft reply box under the thread it was typed for.
    fn stash_draft(&mut self, cx: &mut Context<Self>) {
        let Some((_, composer)) = &self.composer else {
            return;
        };
        let composer = composer.read(cx);
        if composer.mode() != MonoComposerMode::ThreadDraft {
            return;
        }
        let text = composer
            .conversation()
            .read(cx)
            .input
            .read(cx)
            .content
            .to_string();
        if text.is_empty() {
            self.drafts.remove(&self.thread);
        } else {
            self.drafts.insert(self.thread.clone(), text);
        }
    }

    /// Focuses the reply composer once it exists.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, composer)) = &self.composer {
            let conversation = composer.read(cx).conversation().clone();
            window.focus(&conversation.read(cx).input.focus_handle(cx), cx);
        }
    }

    pub fn thread(&self) -> &str {
        &self.thread
    }

    /// The conversation the reply composer is bound to, once it exists.
    #[cfg(any(test, feature = "test-support"))]
    pub fn composer_conversation(&self, cx: &App) -> Option<Entity<Conversation>> {
        self.composer
            .as_ref()
            .map(|(_, c)| c.read(cx).conversation().clone())
    }

    /// The mode of the reply composer, once it exists.
    #[cfg(any(test, feature = "test-support"))]
    pub fn composer_mode(&self, cx: &App) -> Option<MonoComposerMode> {
        self.composer.as_ref().map(|(_, c)| c.read(cx).mode())
    }

    /// The Mono whose thread the page shows (replies go to it).
    pub fn mono(&self) -> &str {
        &self.mono
    }

    fn slot(&self) -> Slot {
        match self.surface {
            Surface::Main => Slot::MainThread,
            Surface::Floating => Slot::FloatingThread,
        }
    }

    /// The reply composer: the thread's own conversation, or a draft while the thread has no
    /// session (its first reply makes one). `None` until the conversation is loaded.
    fn composer_for(
        &mut self,
        session: Option<i64>,
        has_session: bool,
        cx: &mut Context<Self>,
    ) -> Option<Entity<MonoComposer>> {
        let name = self.owner.read(cx).roster.get(&self.mono)?.label();
        let (conversation, mode) = match session {
            Some(session) => (
                self.owner.read(cx).chats.get(&session).cloned()?,
                MonoComposerMode::Thread,
            ),
            // The thread has a session whose view is loading: its composer comes with it. The
            // draft is for a thread with no session, never a stand-in for one that has it.
            None if has_session => return None,
            None => {
                let (mono, slot) = (self.mono.clone(), self.slot());
                let draft = self
                    .owner
                    .update(cx, |owner, cx| owner.ensure_draft(&mono, slot, cx))?;
                (draft, MonoComposerMode::ThreadDraft)
            }
        };
        if session.is_none() {
            // The draft is shared by the report threads of this surface: it takes this thread's
            // values.
            let (mono, slot, thread) = (self.mono.clone(), self.slot(), self.thread.clone());
            self.owner.update(cx, |owner, cx| {
                owner.show_reply_draft(&mono, slot, &thread, cx)
            });
        }
        let key = conversation.entity_id();
        if let Some((cached, composer)) = &self.composer
            && *cached == key
        {
            return Some(composer.clone());
        }
        let composer = cx.new(|cx| MonoComposer::new(conversation.clone(), mode, name, cx));
        if session.is_none() {
            // The box is shared by the threads of this surface: it shows this thread's text.
            let text = self.drafts.get(&self.thread).cloned().unwrap_or_default();
            let input = conversation.read(cx).input.clone();
            if *input.read(cx).content != *text {
                input.update(cx, |input, cx| input.set_text(text, cx));
            }
            cx.subscribe(&composer, |this, _, event: &MonoDraftSubmitted, cx| {
                this.drafts.remove(&this.thread);
                let (mono, thread, event) = (this.mono.clone(), this.thread.clone(), event.clone());
                this.owner.update(cx, |owner, cx| {
                    owner.submit_reply_draft(&mono, &thread, event, cx)
                });
            })
            .detach();
        }
        self.composer = Some((key, composer.clone()));
        Some(composer)
    }

    /// The account the thread runs on, when its provider has more than one to choose from.
    fn account_label(&self, cx: &App) -> Option<String> {
        let owner = self.owner.read(cx);
        let view = owner
            .session_of_thread(&self.thread)
            .and_then(|session| owner.chats.get(&session))?
            .read(cx);
        (view.mono_account_rows(cx).len() > 1)
            .then(|| view.mono_account_label(cx))
            .flatten()
    }

    fn header(&self, status: Option<ThreadStatus>, cx: &mut Context<Self>) -> AnyElement {
        let floating = self.surface == Surface::Floating;
        let account = self.account_label(cx);
        div()
            .id("thread-page-header")
            .debug_selector(|| "thread-page-header".into())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .when(floating, |d| {
                d.child(
                    icon_button("thread-back", "Back to channel", "chevron-left")
                        .debug_selector(|| "thread-back".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stash_draft(cx);
                            cx.emit(ThreadPageEvent::Close)
                        })),
                )
            })
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(16.))
                    .child("Thread"),
            )
            .when_some(account, |d, label| {
                d.child(
                    div()
                        .id("thread-account")
                        .debug_selector(|| "thread-account".into())
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(content(0.5))
                        .child(format!("· {label}")),
                )
            })
            .when_some(status, |d, status| d.child(status_pill(status)))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child({
                        // Compact (6.1): enabled while the thread has a session that is idle.
                        let blocked = self.owner.read(cx).compact_thread_blocked(&self.thread, cx);
                        let tip = blocked.unwrap_or("Compact thread");
                        icon_button_enabled(
                            "thread-compact",
                            "Compact thread",
                            "chevrons-up-down",
                            blocked.is_none(),
                        )
                        .debug_selector(|| "thread-compact".into())
                        .tooltip(move |_, cx| cx.new(|_| Tip(tip.into())).into())
                        .when(blocked.is_none(), |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                let thread = this.thread.clone();
                                this.owner
                                    .update(cx, |owner, cx| owner.compact_thread(&thread, cx));
                            }))
                        })
                    })
                    .when(!floating, |d| {
                        d.child(
                            icon_button("thread-close", "Close thread", "close")
                                .debug_selector(|| "thread-close".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stash_draft(cx);
                                    cx.emit(ThreadPageEvent::Close)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The key of a walk: the next thread opens, a walk that waits for a page is handled, and
    /// the key goes on to whoever binds it when there is nothing to walk to.
    fn walk(&mut self, delta: i64, cx: &mut Context<Self>) {
        let (mono, thread) = (self.mono.clone(), self.thread.clone());
        let surface = self.surface;
        let (next, waiting) = self.owner.update(cx, |owner, cx| {
            let next = owner.walk_thread(&mono, &thread, delta, surface, cx);
            (
                next,
                owner.walk_waits_for_page(&mono, &thread, delta, surface),
            )
        });
        match next {
            Some(next) => cx.emit(ThreadPageEvent::Open(next)),
            None if waiting => {}
            None => cx.propagate(),
        }
    }
}

/// The text of the stand-in drawn where another window shows the thread.
fn elsewhere(surface: Surface) -> &'static str {
    match surface {
        Surface::Main => "is open in a floating chat.",
        Surface::Floating => "is open in the main window.",
    }
}

impl Render for ThreadPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (mono_id, thread_id) = (self.mono.clone(), self.thread.clone());
        self.owner.update(cx, |owner, cx| {
            owner.ensure_thread_row(&mono_id, &thread_id, cx);
            owner.ensure_thread_view(&mono_id, &thread_id, cx);
        });
        let (row, session, view, viewport, mono) = {
            let owner = self.owner.read(cx);
            let session = owner.session_of_thread(&self.thread);
            (
                owner.thread_row(&self.mono, &self.thread),
                session,
                session.and_then(|s| owner.chats.get(&s).cloned()),
                owner.thread_viewport(&self.thread, self.surface, cx),
                owner.roster.get(&self.mono).cloned(),
            )
        };
        let (Some(row), Some(mono)) = (row, mono) else {
            return div()
                .size_full()
                .child(self.header(None, cx))
                .into_any_element();
        };
        let mine = viewport.is_none_or(|surface| surface == self.surface);
        // A thread the user started is its own first prompt: the transcript draws it as the
        // usual user bubble. Any other origin (a habit, a workflow...) has a root post of its
        // own, drawn here, and the transcript skips the prompt behind it.
        let root_in_transcript =
            mine && row.source == ThreadSource::You && (view.is_some() || row.session_id.is_some());
        if mine && let Some(view) = &view {
            view.update(cx, |view, cx| {
                view.set_thread_page(true, cx);
                view.set_thread_root_hidden(!root_in_transcript, cx);
            });
            // A search hit scrolls to its reply once the transcript has its rows.
            let wanted = self
                .owner
                .read(cx)
                .thread_ui
                .scroll_to
                .clone()
                .filter(|(thread, _)| *thread == self.thread);
            if let Some((_, at)) = wanted
                && view.update(cx, |view, cx| view.mono_scroll_to_row(at, cx))
            {
                self.owner
                    .update(cx, |owner, _| owner.thread_ui.scroll_to = None);
            }
        }
        let composer = mine
            .then(|| self.composer_for(session, row.session_id.is_some(), cx))
            .flatten();
        if self.refocus
            && let Some(composer) = &composer
        {
            let focus = composer
                .read(cx)
                .conversation()
                .read(cx)
                .input
                .focus_handle(cx);
            self.refocus = false;
            // Focus moves once the frame is drawn. Moving it here, while the frame is being
            // built, lets a node that was already drawn this frame and the new composer both
            // claim the accessibility focus (a debug panic: one focused node per frame).
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let composer = composer.map(|c| c.into_any_element());
        let replies = match row.reply_count {
            0 => "No replies yet".to_owned(),
            1 => "1 reply".to_owned(),
            n => format!("{n} replies"),
        };
        let surface = self.surface;
        let has_view = mine && view.is_some();
        let body = if !mine {
            let (owner, thread) = (self.owner.clone(), self.thread.clone());
            super::floating::placeholder_with(&mono, elsewhere(surface), move |_, _, cx| {
                owner.update(cx, |owner, cx| owner.claim_thread(&thread, surface, cx));
            })
        } else if let Some(view) = view {
            div().flex_1().min_h_0().child(view).into_any_element()
        } else if row.session_id.is_some() {
            div()
                .flex_1()
                .px(px(16.))
                .text_size(px(13.))
                .text_color(content(0.5))
                .child("Loading thread...")
                .into_any_element()
        } else {
            div().flex_1().into_any_element()
        };
        div()
            .id("mono-thread-page")
            .debug_selector(|| "mono-thread-page".into())
            .key_context(KEY_CONTEXT)
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &NextThread, _, cx| this.walk(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousThread, _, cx| this.walk(-1, cx)))
            .when(self.surface == Surface::Main, |d| {
                d.on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.stash_draft(cx);
                        cx.stop_propagation();
                        cx.emit(ThreadPageEvent::Close);
                    }
                }))
            })
            .child(self.header(Some(row.status), cx))
            .when(!root_in_transcript, |d| {
                d.child(
                    div()
                        .id("thread-root")
                        .flex_shrink_0()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .px(px(4.))
                        .child(post_element(
                            0,
                            Post {
                                row: &row,
                                excerpt: None,
                                query: "",
                                selected: false,
                                separator: None,
                                mascot: &mono.mascot,
                                color: mono.color,
                                thread_row: false,
                                open: None,
                                act: None,
                            },
                        )),
                )
            })
            .when(!root_in_transcript, |d| {
                d.child(
                    div()
                        .debug_selector(|| "thread-replies-divider".into())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(20.))
                        .py(px(6.))
                        .text_size(px(12.5))
                        .text_color(content(0.55))
                        .child(replies)
                        .child(div().flex_1().h(px(1.)).bg(content(0.1))),
                )
            })
            .child(body)
            .children(composer.map(|c| {
                div()
                    .flex_shrink_0()
                    .debug_selector(|| "thread-composer".into())
                    // The root post sits at 4 + 16 px; the composer takes the same edge.
                    .px(px(20.))
                    // With a transcript, its own bottom inset is the gap (as in a Single chat).
                    .pt(px(if has_view { 0. } else { COMPOSER_GAP }))
                    .pb(px(8.))
                    .child(c)
            }))
            .into_any_element()
    }
}

impl Monos {
    /// The main window's thread page for `thread` (one entity while the thread stays).
    pub(super) fn thread_page_entity(
        &mut self,
        mono: &str,
        thread: &str,
        cx: &mut Context<Self>,
    ) -> Entity<ThreadPage> {
        if let Some((open, page)) = &mut self.thread_ui.page {
            *open = thread.to_owned();
            page.update(cx, |page, cx| page.set_thread(mono, thread, cx));
            return page.clone();
        }
        let owner = cx.entity();
        let page = cx.new(|cx| {
            ThreadPage::new(owner, mono.to_owned(), thread.to_owned(), Surface::Main, cx)
        });
        cx.subscribe(&page, |this, _, event: &ThreadPageEvent, cx| match event {
            ThreadPageEvent::Close => this.close_thread_page(cx),
            ThreadPageEvent::Open(thread) => this.show_thread(thread, None, cx),
        })
        .detach();
        self.thread_ui.page = Some((thread.to_owned(), page.clone()));
        page
    }
}
