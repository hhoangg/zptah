//! Sessions a Mono started that wait on the user: the Mono is told once per question or
//! permission prompt, may answer it with `sessions.answer`, and the user is told when one waits
//! too long. The rules live in `monocode_core::mono::needs_input`; this reads the live
//! conversations and applies answers through the same path as the card's buttons.
use super::host::id;
use super::*;
use monocode_core::mono::needs_input::{self, Pending, Waiting};
use serde_json::{Value, json};

impl Monos {
    /// What each live session a Mono started waits on, with that Mono and the session's title.
    pub(super) fn launched_inputs(&self, cx: &App) -> Vec<(Waiting, String, Pending)> {
        if !self.owner.is_alive() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for mono in &self.roster.monos {
            for launch in mono.launches.iter().filter(|l| !l.dismissed) {
                if !seen.insert(launch.session_id) {
                    continue;
                }
                let Some(view) = self.owner.mono_session_entity(launch.session_id, cx) else {
                    continue;
                };
                let view = view.read(cx);
                let Some(pending) = view.mono_pending_input(cx) else {
                    continue;
                };
                let title = if view.summary.title.trim().is_empty() {
                    launch.title.clone()
                } else {
                    view.summary.title.clone()
                };
                out.push((
                    Waiting {
                        mono: mono.id.clone(),
                        session: launch.session_id,
                        request: pending.id().to_owned(),
                    },
                    title,
                    pending,
                ));
            }
        }
        out
    }

    /// Run on every tick (`now` in ms): tells a Mono of each new request of a session it started,
    /// as its own turn, and the user of one left unanswered for `ESCALATE_AFTER_MS`.
    pub fn check_waiting_inputs(&mut self, now: u64, cx: &mut Context<Self>) {
        self.refresh_dock_launch(cx);
        let inputs = self.launched_inputs(cx);
        let waiting: Vec<Waiting> = inputs.iter().map(|(w, _, _)| w.clone()).collect();
        let due = self.input_watch.observe(now, &waiting);
        let find = |w: &Waiting| {
            inputs
                .iter()
                .find(|(other, _, _)| other == w)
                .map(|(_, title, pending)| (title.clone(), pending.clone()))
        };
        for w in due.notify {
            let Some((title, pending)) = find(&w) else {
                continue;
            };
            // The thread that started the session (the permanent thread for a Single Mono), as
            // completion reports: its own turn, never grouped (7).
            let thread = self
                .roster
                .get(&w.mono)
                .and_then(|m| m.launches.iter().find(|l| l.session_id == w.session))
                .and_then(|l| l.thread.clone());
            self.enqueue_event(
                &w.mono,
                RouteEvent::NeedsInput { thread },
                mono::new_id(),
                needs_input::message(w.session, &title, &pending),
                Vec::new(),
                true,
                cx,
            );
            self.ensure_chat(&w.mono, cx);
        }
        for w in due.escalate {
            let Some((title, pending)) = find(&w) else {
                continue;
            };
            let mono = self
                .roster
                .get(&w.mono)
                .map(|m| m.label())
                .unwrap_or_default();
            cx.emit(NotificationWaiting {
                session: w.session,
                mono,
                summary: format!("Session {title} waits for an answer: {}", pending.summary()),
            });
        }
    }

    /// The live sessions that wait, with `{kind, summary}` for `sessions.list` / `sessions.read`.
    pub(super) fn waiting_input_values(&self, cx: &App) -> HashMap<i64, Value> {
        let Some(views) = self.owner.mono_session_views(cx) else {
            return HashMap::new();
        };
        views
            .into_iter()
            .filter(|session| session.needs_input)
            .filter_map(|session| {
                let view = self.owner.mono_session_entity(session.id, cx)?;
                let pending = view.read(cx).mono_pending_input(cx)?;
                Some((session.id, pending.api_value()))
            })
            .collect()
    }

    /// `sessions.answer`: answers the request in front of a session this Mono started.
    pub(super) fn answer_input(
        &mut self,
        mono: &Mono,
        input: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let session = id(input, "sessionId")?;
        if !mono.launches.iter().any(|l| l.session_id == session) {
            return Err(needs_input::NOT_OWNED.into());
        }
        let view = self
            .owner
            .mono_session_entity(session, cx)
            .ok_or(needs_input::NOTHING_PENDING)?;
        let pending = view
            .read(cx)
            .mono_pending_input(cx)
            .ok_or(needs_input::NOTHING_PENDING)?;
        // An approved card names the request the owner was shown.
        if let Some(bound) = input.get("boundRequest").and_then(Value::as_str)
            && bound != pending.fingerprint()
        {
            return Err(needs_input::REQUEST_CHANGED.into());
        }
        let resolved = needs_input::resolve(&pending, input)?;
        let request = pending.id().to_owned();
        view.update(cx, |view, cx| {
            view.mono_answer_input(&request, resolved.clone(), cx)
        })?;
        self.input_watch.answered(session, &request);
        let answered = match &resolved {
            needs_input::Resolved::Approve(true) => "approved",
            needs_input::Resolved::Approve(false) => "denied",
            needs_input::Resolved::Answers(None) => "skipped",
            needs_input::Resolved::Answers(Some(_)) => "answered",
        };
        Ok(json!({"sessionId": session, "kind": pending.kind(), "result": answered}))
    }
}
