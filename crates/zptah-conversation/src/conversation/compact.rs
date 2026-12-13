//! Compact thread (spec 6.1): the Mono summarizes the thread, and the thread goes on in a fresh
//! provider session that starts from that summary. The summary is made from the app's own saved
//! transcript by a one-shot, read-only provider call (see `monocode_core::mono::compaction`), so
//! it never touches the thread's own provider session.
use super::*;
use monocode_core::mono::compaction;
use monocode_core::transcript::{Row, Transcript};
use std::path::PathBuf;

/// The notice shown in the thread when a Compact changed nothing.
pub const COMPACT_FAILED: &str = "Could not compact the thread";
/// The notice when the thread moved on while its summary was being made.
pub const COMPACT_STALE: &str = "The thread changed while it was compacted. Try again.";

/// A stand-in for the provider call that makes the summary: the saved rows in, the summary and
/// whether the provider made it out.
#[cfg(any(test, feature = "test-support"))]
pub type Summarizer = Arc<dyn Fn(Vec<Row>) -> (String, bool) + Send + Sync>;

impl Conversation {
    /// Test hook: Compact asks `summarizer` for the summary instead of a provider.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_summarizer(&mut self, summarizer: Summarizer) {
        self.mono_ui.summarizer = Some(summarizer);
    }

    /// Why Compact is unavailable right now (the tooltip), or `None` when it can start: the
    /// thread has a provider session with something in it, is idle and has no pending question.
    pub fn compact_thread_blocked(&self) -> Option<&'static str> {
        if self.mono_ui.compacting {
            Some("Compacting this thread…")
        } else if !self.history_ready() {
            Some("The thread is loading")
        } else if self.external_submission_pending() || self.follow_up_will_run() {
            Some("Wait for the current turn to finish")
        } else if self.needs_approval() {
            Some("Answer the question first")
        } else if !self.summary.has_messages {
            Some("Nothing to compact yet")
        } else if self.summary.provider_id.is_none() {
            // 6.1: Compact needs a provider session; a thread that has none starts a fresh one
            // from its transcript on its next turn anyway.
            Some("No provider session to compact yet")
        } else {
            None
        }
    }

    /// Whether a summary is being made.
    pub fn compacting(&self) -> bool {
        self.mono_ui.compacting
    }

    /// The notice of the last Compact that changed nothing.
    pub fn compact_notice(&self) -> Option<&str> {
        self.mono_ui.compact_notice.as_deref()
    }

    /// Starts a Compact thread with the real provider. Does nothing while [`Self::compact_thread_blocked`].
    pub fn compact_thread(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(summarizer) = self.mono_ui.summarizer.clone() {
            return self.compact_thread_with(move |rows| summarizer(rows), cx);
        }
        let kind = Kind::from_id(&self.summary.provider);
        let cwd = PathBuf::from(&self.summary.cwd);
        let (model, account) = (self.settings.model.clone(), self.settings.account.clone());
        let stop = self.mono_ui.compact_cancel.0.clone();
        self.compact_thread_with(
            move |rows| compaction::summarize(kind, &cwd, model, &account, &rows, stop),
            cx,
        );
    }

    /// [`Self::compact_thread`] with the summary maker given: it gets the saved rows and answers the
    /// summary and whether the provider made it. A summary that fell back to the deterministic
    /// brief is no Compact: nothing changes and the thread says so.
    pub(crate) fn compact_thread_with(
        &mut self,
        summarize: impl FnOnce(Vec<Row>) -> (String, bool) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.compact_thread_blocked().is_some() {
            return;
        }
        let rows = self.transcript.read(cx).source_rows().to_vec();
        let covered = rows.len();
        self.mono_ui.compacting = true;
        self.mono_ui.compact_notice = None;
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { summarize(rows) });
        cx.spawn(async move |this, cx| {
            let (summary, from_provider) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.mono_ui.compacting = false;
                let result = if !from_provider {
                    Err(COMPACT_FAILED.to_owned())
                } else if this.compact_thread_blocked().is_some()
                    || this.transcript.read(cx).source_rows().len() != covered
                {
                    Err(COMPACT_STALE.to_owned())
                } else {
                    this.write_compaction(&summary, cx)
                };
                if let Err(error) = result {
                    this.mono_ui.compact_notice = Some(error);
                }
                cx.emit(SessionChanged);
                cx.notify();
            });
        })
        .detach();
    }

    /// Marks the point in the transcript, retires the provider session and shows the row. The
    /// next turn starts a fresh provider session whose intro carries the summary.
    fn write_compaction(&mut self, summary: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let at = self.transcript.read(cx).source_rows().len();
        let mut marked = Transcript::default();
        marked.begin("mono-card");
        marked.rows[0].text = compaction::card(compaction::COMPACTED, summary, at + 1);
        let id = self.summary.id;
        {
            let mut db = locked(&self.store)?;
            db.write_rows(id, at, &marked.rows)?;
            if let Some(old) = self.summary.provider_id.clone() {
                let recorded = monocode_core::mono::provider_files::rotate(
                    &db,
                    id,
                    &self.summary.provider,
                    &old,
                )?;
                if let Some(problem) = recorded {
                    eprintln!("Could not record the compacted provider session: {problem}");
                }
            }
            // The meter drops with the context.
            if let Ok(Some(mut usage)) = db.context_usage(id) {
                usage.used = 0;
                db.save_context_usage(id, &usage)?;
            }
        }
        self.summary.provider_id = None;
        self.context = None;
        self.transcript
            .update(cx, |t, cx| t.patch(at, marked.rows, cx));
        Ok(())
    }

    /// The notice row under the thread: why the last Compact did nothing.
    pub(super) fn compact_notice_row(&self) -> Option<AnyElement> {
        let notice = self.mono_ui.compact_notice.clone()?;
        Some(
            div()
                .id("mono-compact-notice")
                .debug_selector(|| "mono-compact-notice".into())
                .role(Role::Alert)
                .px_4()
                .py_1p5()
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(content(0.55))
                .child(notice)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use monocode_core::store::Store;
    use std::sync::Mutex;

    const OLD: &str = "11111111-1111-4111-8111-111111111111";

    /// A loaded Mono thread with one exchange and the provider session `OLD`.
    fn thread(cx: &mut TestAppContext) -> (Entity<Conversation>, Vec<Row>) {
        let mut store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
        let mut session = store.create("claude", "/project").unwrap();
        let mut history = Transcript::default();
        history.begin("user");
        history.append("Plan the release");
        history.begin("assistant");
        history.append("Start with the notes.");
        store.write_rows(session.id, 0, &history.rows).unwrap();
        store.provider_id(session.id, OLD).unwrap();
        session.provider_id = Some(OLD.into());
        session.has_messages = true;
        let rows = history.rows.clone();
        let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
        chat.update(cx, |chat, cx| {
            chat.loaded = true;
            chat.transcript
                .update(cx, |view, cx| view.patch(0, history.rows.clone(), cx));
        });
        (chat, rows)
    }

    #[gpui::test]
    fn a_compact_marks_the_summary_retires_the_provider_session_and_drops_the_meter(
        cx: &mut TestAppContext,
    ) {
        let (chat, rows) = thread(cx);
        chat.update(cx, |chat, cx| {
            chat.context = Some(monocode_core::context::Usage {
                used: 90_000,
                window: Some(100_000),
            });
            assert_eq!(chat.compact_thread_blocked(), None);
            chat.compact_thread_with(
                |saved| {
                    assert_eq!(saved.len(), 2, "the summary reads the saved transcript");
                    ("Release plan: notes first.".into(), true)
                },
                cx,
            );
            assert!(chat.compacting());
            assert_eq!(
                chat.compact_thread_blocked(),
                Some("Compacting this thread…")
            );
        });
        cx.run_until_parked();
        chat.read_with(cx, |chat, cx| {
            assert!(!chat.compacting());
            assert_eq!(chat.compact_notice(), None);
            let shown = chat.mono_rows(cx);
            assert_eq!(&shown[..2], &rows[..]);
            let marker = monocode_core::mono::compaction::last_marker(shown).unwrap();
            assert_eq!(marker.summary, "Release plan: notes first.");
            assert_eq!(
                marker.upto, 3,
                "the rows after the marker are not in the summary"
            );
            assert_eq!(chat.summary.provider_id, None);
            assert!(chat.context.is_none(), "the meter drops");
            let db = locked(&chat.store).unwrap();
            // What the next turn reads: the same marker, a retired session, no provider id.
            let saved = db.load(chat.summary.id).unwrap();
            assert_eq!(saved.rows.len(), shown.len());
            assert_eq!(&saved.rows[..2], &rows[..]);
            assert_eq!(
                monocode_core::mono::compaction::last_marker(&saved.rows),
                Some(marker)
            );
            assert_eq!(
                db.mono_session(chat.summary.id)
                    .unwrap()
                    .unwrap()
                    .provider_id,
                None
            );
            let retired =
                monocode_core::mono::provider_files::retired_sessions(&db, chat.summary.id)
                    .unwrap();
            assert_eq!(
                retired.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                vec![OLD]
            );
        });
    }

    #[gpui::test]
    fn a_summary_the_provider_could_not_make_changes_nothing_and_says_so(cx: &mut TestAppContext) {
        let (chat, rows) = thread(cx);
        chat.update(cx, |chat, cx| {
            // The deterministic brief stands in when the provider fails: that is no Compact.
            chat.compact_thread_with(
                |saved| (monocode_core::mono::rotation_brief(&saved), false),
                cx,
            );
        });
        cx.run_until_parked();
        chat.read_with(cx, |chat, cx| {
            assert!(!chat.compacting());
            assert_eq!(chat.compact_notice(), Some(COMPACT_FAILED));
            assert_eq!(chat.mono_rows(cx), rows);
            assert_eq!(chat.summary.provider_id.as_deref(), Some(OLD));
            let db = locked(&chat.store).unwrap();
            assert_eq!(db.load(chat.summary.id).unwrap().rows, rows);
            assert_eq!(
                db.mono_session(chat.summary.id)
                    .unwrap()
                    .unwrap()
                    .provider_id
                    .as_deref(),
                Some(OLD)
            );
        });
    }

    #[test]
    fn the_summary_call_is_stopped_when_the_thread_state_goes_away() {
        let state = super::super::mono::ChatState::default();
        let stop = state.compact_cancel.0.clone();
        assert!(!stop.load(std::sync::atomic::Ordering::Relaxed));
        drop(state);
        assert!(
            stop.load(std::sync::atomic::Ordering::Relaxed),
            "closing the thread stops the provider call"
        );
    }

    #[gpui::test]
    fn compact_waits_for_an_idle_thread_without_a_pending_question(cx: &mut TestAppContext) {
        let (chat, _) = thread(cx);
        chat.update(cx, |chat, cx| {
            chat.busy = true;
            assert_eq!(
                chat.compact_thread_blocked(),
                Some("Wait for the current turn to finish")
            );
            chat.compact_thread_with(|_| panic!("a running turn is never summarized"), cx);
            assert!(!chat.compacting());
            chat.busy = false;
            chat.summary.has_messages = false;
            assert_eq!(
                chat.compact_thread_blocked(),
                Some("Nothing to compact yet")
            );
            chat.summary.has_messages = true;
            chat.summary.provider_id = None;
            assert_eq!(
                chat.compact_thread_blocked(),
                Some("No provider session to compact yet")
            );
            chat.compact_thread_with(
                |_| panic!("a thread without a session is never summarized"),
                cx,
            );
            assert!(!chat.compacting());
            chat.summary.provider_id = Some(OLD.into());
            chat.loaded = false;
            assert_eq!(chat.compact_thread_blocked(), Some("The thread is loading"));
        });
    }
}
