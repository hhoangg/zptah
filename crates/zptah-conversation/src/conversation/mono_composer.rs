//! The Mono composer as a reusable widget.
//!
//! [`MonoComposer`] renders the same box as a Mono chat (attachments, model pill, effort and
//! model-setting pills, access pill, context meter, send, the question overlay) by delegating to
//! `Conversation::mono_composer_wrap`, so no picker, pill or attach code is duplicated. It is
//! bound to a backing [`Conversation`] that owns the input, attachments and choices:
//!
//! - [`MonoComposerMode::Draft`]: the channel's main composer of a Threads Mono. The backing
//!   conversation is never launched. Sending does not reach a session: the composer takes the
//!   text and attachments and emits [`MonoDraftSubmitted`] with the chosen model, effort,
//!   access and account. The caller starts a thread from it.
//! - [`MonoComposerMode::Thread`]: the composer of an open thread. The backing conversation is
//!   the thread's session, and sending goes through the conversation's own `MonoSubmitted`
//!   event, as in a Single Mono. Only the placeholder differs.
use super::*;
use gpui::{Entity, EventEmitter, IntoElement, Render};
use std::path::PathBuf;

/// What a [`MonoComposer`] is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonoComposerMode {
    /// A draft with no session: sending emits [`MonoDraftSubmitted`].
    Draft,
    /// A thread's session: sending emits the conversation's `MonoSubmitted`.
    Thread,
    /// The reply box of a thread that has no session yet (a report nobody answered): it works
    /// as a draft, and the caller makes the session from the first reply.
    ThreadDraft,
}

/// A message sent from a draft composer, with the choices made in its pills. The composer has
/// already cleared its text and attachments.
#[derive(Clone, Debug, PartialEq)]
pub struct MonoDraftSubmitted {
    pub text: String,
    pub attachments: Vec<PathBuf>,
    /// The provider id of the chosen harness (for example `codex`).
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: AccessMode,
    /// The id of the account the composer shows (never a label or token).
    pub account: String,
}

/// The composer widget. Create it with [`MonoComposer::new`] after the backing conversation has
/// been configured with `configure_mono` (that call resets the placeholder; the widget restores
/// its own on the next render).
pub struct MonoComposer {
    conversation: Entity<Conversation>,
    mode: MonoComposerMode,
    mono_name: SharedString,
    _subscription: Option<Subscription>,
}

impl EventEmitter<MonoDraftSubmitted> for MonoComposer {}

impl MonoComposer {
    /// Binds a composer to `conversation`. `mono_name` is the Mono's label shown in the draft
    /// placeholder.
    pub fn new(
        conversation: Entity<Conversation>,
        mode: MonoComposerMode,
        mono_name: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = mode != MonoComposerMode::Thread;
        conversation.update(cx, |c, _| c.mono_ui.draft = draft);
        let subscription = draft.then(|| {
            cx.subscribe(
                &conversation,
                |this, conversation, event: &mono::Submitted, cx| {
                    let (harness, model, effort, access, account) =
                        conversation.read_with(cx, |c, _| {
                            (
                                c.summary.provider.clone(),
                                c.model.clone(),
                                c.settings.effort.clone(),
                                c.settings.access,
                                c.settings.account.id.clone(),
                            )
                        });
                    cx.emit(MonoDraftSubmitted {
                        text: event.text.clone(),
                        attachments: event.attachments.clone(),
                        harness,
                        model,
                        effort,
                        access,
                        account,
                    });
                    cx.notify();
                    let _ = this;
                },
            )
        });
        let mut composer = Self {
            conversation,
            mode,
            mono_name: mono_name.into(),
            _subscription: subscription,
        };
        composer.sync_placeholder(cx);
        composer
    }

    pub fn mode(&self) -> MonoComposerMode {
        self.mode
    }

    /// The backing conversation, for focusing its input or seeding text.
    pub fn conversation(&self) -> &Entity<Conversation> {
        &self.conversation
    }

    /// The placeholder this mode shows.
    pub fn placeholder(&self) -> String {
        match self.mode {
            MonoComposerMode::Draft => format!(
                "Message {} (each message starts a new thread)",
                self.mono_name
            ),
            MonoComposerMode::Thread | MonoComposerMode::ThreadDraft => "Reply to thread...".into(),
        }
    }

    fn sync_placeholder(&mut self, cx: &mut Context<Self>) {
        let placeholder = self.placeholder();
        let input = self.conversation.read(cx).input.clone();
        input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
    }
}

impl Render for MonoComposer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_placeholder(cx);
        // A draft is never drawn as a chat, so its menus (model, effort, access, account) are
        // drawn here. A thread's session is drawn as a chat that already draws its own.
        let popovers = if self.mode == MonoComposerMode::Thread {
            Vec::new()
        } else {
            self.conversation.update(cx, |c, cx| c.mono_popovers(cx))
        };
        let composer = self.conversation.update(cx, |conversation, cx| {
            conversation.mono_composer_wrap(window, cx)
        });
        div().children(popovers).child(composer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WindowHandle};
    use monocode_core::store::Store;
    use std::{cell::RefCell, rc::Rc, sync::Mutex};

    fn composer(
        cx: &mut TestAppContext,
        mode: MonoComposerMode,
    ) -> (
        WindowHandle<MonoComposer>,
        Rc<RefCell<Vec<MonoDraftSubmitted>>>,
    ) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut summary = store.create("codex", "/missing/mono-composer").unwrap();
        summary.provider = "fixture".into();
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        let window = cx.update(|cx| {
            input::bind(cx);
            cx.open_window(Default::default(), |_, cx| {
                let conversation = cx.new(|cx| {
                    let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                    view.loaded = true;
                    view.configure_mono(
                        monocode_core::mono::Mono::default(),
                        "/tmp".into(),
                        Default::default(),
                        cx,
                    );
                    view
                });
                let composer = cx.new(|cx| MonoComposer::new(conversation, mode, "Atlas", cx));
                cx.subscribe(&composer, move |_, event: &MonoDraftSubmitted, _| {
                    sink.borrow_mut().push(event.clone())
                })
                .detach();
                composer
            })
            .unwrap()
        });
        (window, events)
    }

    fn type_text(
        window: &WindowHandle<MonoComposer>,
        cx: &mut gpui::VisualTestContext,
        text: &str,
    ) {
        window
            .update(cx, |view, window, cx| {
                let conversation = view.conversation.clone();
                conversation.update(cx, |c, cx| {
                    window.focus(&c.input.focus_handle(cx), cx);
                    c.input
                        .update(cx, |input, cx| input.set_text(text.into(), cx));
                });
            })
            .unwrap();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_draft_composer_emits_its_text_and_choices_and_clears(cx: &mut TestAppContext) {
        let (window, events) = composer(cx, MonoComposerMode::Draft);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.conversation.update(cx, |c, cx| {
                    c.mono_access(AccessMode::FullAccess, cx);
                    c.model = Some("model-x".into());
                });
            })
            .unwrap();
        type_text(&window, visual, "start a thread");
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("mono-composer").is_some());
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        let sent = events.borrow();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].text, "start a thread");
        assert_eq!(sent[0].harness, "fixture");
        assert_eq!(sent[0].model.as_deref(), Some("model-x"));
        assert_eq!(sent[0].access, AccessMode::FullAccess);
        window
            .update(visual, |view, _, cx| {
                let c = view.conversation.read(cx);
                assert!(c.input.read(cx).content.is_empty());
                assert!(!c.summary.has_messages, "a draft never reaches a session");
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_slash_command_in_a_draft_composer_is_refused_and_keeps_the_text(cx: &mut TestAppContext) {
        for mode in [MonoComposerMode::Draft, MonoComposerMode::ThreadDraft] {
            let (window, events) = composer(cx, mode);
            let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
            for text in [
                "/compact",
                "/btw what is this",
                "/visualize a chart",
                "/commit",
            ] {
                type_text(&window, visual, text);
                visual.simulate_keystrokes("enter");
                visual.run_until_parked();
                window
                    .update(visual, |view, _, cx| {
                        let c = view.conversation.read(cx);
                        assert_eq!(c.input.read(cx).content, text);
                        assert!(c.status.contains("inside a thread"), "{}", c.status);
                        assert!(!c.summary.has_messages && !c.busy);
                    })
                    .unwrap();
            }
            assert!(events.borrow().is_empty());
            // An ordinary message still starts the thread.
            type_text(&window, visual, "hello");
            visual.simulate_keystrokes("enter");
            visual.run_until_parked();
            assert_eq!(events.borrow().len(), 1);
        }
    }

    #[gpui::test]
    fn a_users_own_stage_and_commit_commands_go_through_a_draft_composer(cx: &mut TestAppContext) {
        let (window, events) = composer(cx, MonoComposerMode::Draft);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |view, _, cx| {
                view.conversation.update(cx, |c, cx| {
                    c.completion.update(cx, |completion, _| {
                        completion.add_user_skill_for_test("commit")
                    });
                });
            })
            .unwrap();
        // The user's own `/commit` is a message that starts a thread; the built-in `/stage` is
        // still refused in a draft.
        type_text(&window, visual, "/stage");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert!(events.borrow().is_empty());
        type_text(&window, visual, "/commit");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(events.borrow().len(), 1);
        assert_eq!(events.borrow()[0].text, "/commit");
    }

    #[gpui::test]
    fn the_pills_of_a_draft_composer_open_their_menus(cx: &mut TestAppContext) {
        for mode in [MonoComposerMode::Draft, MonoComposerMode::ThreadDraft] {
            for (pill, row) in [
                ("mono-model", "menu-action-model"),
                ("composer-add", "menu-action-upload"),
            ] {
                let (window, _) = composer(cx, mode);
                let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
                visual.refresh().unwrap();
                let bounds = visual.debug_bounds(pill).unwrap();
                visual.simulate_click(bounds.center(), Default::default());
                visual.run_until_parked();
                visual.refresh().unwrap();
                window
                    .update(visual, |view, _, cx| {
                        let open = view.conversation.read(cx).mono_menus_open();
                        assert!(open.1, "{mode:?}: the {pill} menu is open");
                    })
                    .unwrap();
                // The composer draws the popover itself: its rows are on screen.
                assert!(
                    visual.debug_bounds(row).is_some(),
                    "{mode:?}: the {pill} menu is drawn"
                );
            }
        }
    }

    #[gpui::test]
    fn a_model_the_loaded_catalog_no_longer_lists_shows_and_runs_as_the_default(
        cx: &mut TestAppContext,
    ) {
        let (window, _) = composer(cx, MonoComposerMode::Draft);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let listed = |id: &str, default: bool| monocode_core::catalog::Model {
            id: id.into(),
            name: id.into(),
            alias_target: None,
            efforts: Vec::new(),
            default_effort: None,
            fast: false,
            thinking: false,
            default,
            tiers: Vec::new(),
            controls: Vec::new(),
        };
        window
            .update(visual, |view, _, cx| {
                view.conversation.update(cx, |c, _| {
                    c.model = Some("gpt-6.2-sol".into());
                    // Not loaded: the stored model is kept as it is.
                    assert_eq!(c.effective_model().as_deref(), Some("gpt-6.2-sol"));
                    c.set_catalog_for_test(vec![listed("luna", false), listed("luna-2", true)]);
                    // Loaded without it: the default shows and runs, the stored id is untouched.
                    assert_eq!(c.effective_model().as_deref(), Some("luna-2"));
                    assert_eq!(c.mono_shown_model().as_deref(), Some("luna-2"));
                    assert_eq!(c.mono_model().as_deref(), Some("gpt-6.2-sol"));
                    assert_eq!(c.mono_model_label().as_ref(), "luna-2");
                    // A listed model stays.
                    c.model = Some("luna".into());
                    assert_eq!(c.effective_model().as_deref(), Some("luna"));
                });
            })
            .unwrap();
    }

    #[gpui::test]
    fn an_empty_draft_does_not_send(cx: &mut TestAppContext) {
        let (window, events) = composer(cx, MonoComposerMode::Draft);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        type_text(&window, visual, "   ");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert!(events.borrow().is_empty());
    }

    #[gpui::test]
    fn the_placeholder_follows_the_mode(cx: &mut TestAppContext) {
        for (mode, expected) in [
            (
                MonoComposerMode::Draft,
                "Message Atlas (each message starts a new thread)",
            ),
            (MonoComposerMode::Thread, "Reply to thread..."),
        ] {
            let (window, _) = composer(cx, mode);
            let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
            visual.refresh().unwrap();
            window
                .update(visual, |view, _, cx| {
                    let c = view.conversation.read(cx);
                    assert_eq!(c.input.read(cx).placeholder_text().as_ref(), expected);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn a_thread_composer_sends_through_the_conversation_event(cx: &mut TestAppContext) {
        let (window, events) = composer(cx, MonoComposerMode::Thread);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        window
            .update(visual, |view, _, cx| {
                cx.subscribe(&view.conversation, move |_, _, e: &mono::Submitted, _| {
                    sink.borrow_mut().push(e.text.clone())
                })
                .detach();
            })
            .unwrap();
        type_text(&window, visual, "reply");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(*seen.borrow(), vec!["reply".to_string()]);
        assert!(events.borrow().is_empty());
    }
}
