//! Slack delivery: runs the Socket Mode listener while the app runs and hands each message queued
//! for a watched thread to its owner as a new turn, a session the way `sessions.send` does and a
//! Mono through its saved outbox. A message stays queued (in `slack.json`) until it is delivered,
//! so a busy session or a restart only delays it.
use super::*;
use monocode_core::slack::{
    actions,
    dots::Notice,
    socket,
    watch::{self, Owner, Shared},
};
use std::time::Duration;

/// How often queued messages are tried again (a session that was busy may be free now).
const RETRY_EVERY: Duration = Duration::from_secs(15);

/// Why a session cannot take a Slack message now.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// It is busy: try again later.
    Later,
    /// It no longer exists: drop its watches.
    Gone,
}

/// The desktop notices (title, body) about Dots that did not answer.
fn silence_notices(notices: &[Notice]) -> Vec<(String, String)> {
    notices
        .iter()
        .map(|n| (format!("Slack: no answer from {}", n.dot), n.reason()))
        .collect()
}

impl Shell {
    pub(super) fn init_slack(&mut self, cx: &mut Context<Self>) {
        if cx.is_test() {
            return;
        }
        let Ok(store) = locked(&self.store) else {
            return;
        };
        let (Ok(vault), Ok(shared)) = (
            monocode_core::mono::vault::Vault::for_store(&store),
            Shared::for_store(&store),
        ) else {
            return;
        };
        drop(store);
        let dot = shared.clone();
        monocode_core::mono::browser::ardia::controller().set_only_profile_keeper(
            std::sync::Arc::new(move |only| {
                monocode_core::slack::config::pin_dot_profile(&dot, only)
            }),
        );
        let (events, incoming) = async_channel::unbounded();
        self._slack_listener = Some(socket::spawn(vault, shared.clone(), events));
        cx.spawn(async move |this, cx| {
            while let Ok(event) = incoming.recv().await {
                let owner = match event {
                    socket::Event::Routed(owner) => Some(owner),
                    socket::Event::Status(_) => None,
                };
                if this
                    .update(cx, |this, cx| this.deliver_slack(owner, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let store = self.store.clone();
        let late = shared.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RETRY_EVERY).await;
                let now = (monocode_core::time::now_ms() / 1000) as i64;
                // A Dot that should have answered: Slack is asked, off this thread, whether it did.
                let due = late.read(|s| !s.overdue(now).is_empty() || s.has_old_silence(now));
                if due.unwrap_or(false) {
                    let store = store.clone();
                    let (done, checked) = async_channel::bounded::<()>(1);
                    let _ = std::thread::Builder::new()
                        .name("slack-silence".into())
                        .spawn(move || {
                            let ctx = locked(&store)
                                .and_then(|store| actions::Context::for_store(&store));
                            if let Ok(ctx) = ctx {
                                actions::check_silence(&ctx);
                            }
                            drop(done);
                        });
                    let _ = checked.recv().await;
                }
                if this
                    .update(cx, |this, cx| {
                        this.deliver_slack(None, cx);
                        if let Some(monos) = this.monos.clone() {
                            monos.update(cx, |monos, cx| monos.refresh_dot_rules(cx));
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.slack_state = Some(shared);
    }

    /// Delivers what is queued for `owner`, or for every owner with `None`.
    fn deliver_slack(&mut self, owner: Option<Owner>, cx: &mut Context<Self>) {
        let Some(shared) = self.slack_state.clone() else {
            return;
        };
        let state = shared.snapshot();
        let owners = match owner {
            Some(owner) => vec![owner],
            None => state.pending_owners(),
        };
        for owner in owners {
            // A `slack.wait_reply` that is running answers its thread's replies itself.
            let messages: Vec<_> = state
                .pending_for(&owner)
                .into_iter()
                .filter(|m| !watch::is_waited_on(&owner, m))
                .collect();
            let notices = state.notices_for(&owner);
            if messages.is_empty() && notices.is_empty() {
                continue;
            }
            let text = watch::whole_turn(&messages, &notices);
            let keys: Vec<String> = messages.iter().map(|m| m.key()).collect();
            let outcome = match &owner {
                Owner::Session(id) => self.slack_to_session(*id, text, cx),
                Owner::Mono(id) => match self.monos.clone() {
                    Some(monos) => monos
                        .update(cx, |monos, cx| monos.deliver_external(id, text, cx))
                        .map_err(|_| Refusal::Gone),
                    None => Err(Refusal::Later),
                },
            };
            if outcome.is_ok() {
                // Dot says it lacks a permission or connector: the owner is the one who can grant it.
                for (dot, ask) in watch::permission_asks(&state, &messages) {
                    let body: String = ask.text.chars().take(300).collect();
                    self.deliver_plain_notice(
                        &format!("Slack: {dot} needs a permission ({})", owner.label()),
                        &body,
                    );
                }
                for (title, body) in silence_notices(&notices) {
                    self.deliver_plain_notice(&title, &body);
                }
            }
            let saved = match outcome {
                Ok(()) => shared.update(|s| {
                    s.delivered(&owner, &keys);
                    s.notices.retain(|n| !notices.contains(n));
                }),
                Err(Refusal::Gone) => shared.update(|s| {
                    s.forget(&owner);
                }),
                Err(Refusal::Later) => Ok(()),
            };
            if let Err(error) = saved {
                log::warn!("slack: {error}");
            }
        }
    }

    /// Submits `text` to session `id` as a turn, with the guards of `sessions.send`.
    fn slack_to_session(
        &mut self,
        id: i64,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<(), Refusal> {
        let Some(view) = self.ensure_session(id, cx) else {
            return Err(Refusal::Gone);
        };
        let blocked = {
            let v = view.read(cx);
            v.move_locked() || v.auto_stopping || v.cloud_locked || self.cloud_busy.contains(&id)
        };
        if blocked
            || locked(&self.store)
                .ok()
                .and_then(|store| monocode_core::cloud_sessions::starting_refusal(&store, id))
                .is_some()
        {
            return Err(Refusal::Later);
        }
        view.update(cx, |v, cx| v.load(cx));
        if !view.read(cx).ready_for_external(cx) || view.read(cx).has_saved_draft() {
            return Err(Refusal::Later);
        }
        view.update(cx, |v, cx| {
            v.install_transfer(v.settings.clone(), Some(text), cx)
        });
        self.invalidate_chrome(cx);
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monocode_core::slack::dots::{IGNORES_BOT, SILENT};

    #[test]
    fn the_desktop_notice_gives_the_reason_the_mono_gets() {
        let notice = |by_bot| Notice {
            owner: Owner::Mono("m".into()),
            channel: "C0DOT".into(),
            thread_ts: "1.1".into(),
            dot: "Coder".into(),
            by_bot,
        };
        let shown = silence_notices(&[notice(true), notice(false)]);
        assert_eq!(shown[0].0, "Slack: no answer from Coder");
        assert!(shown[0].1.contains(IGNORES_BOT) && !shown[0].1.contains("daily limit"));
        assert!(shown[1].1.contains(SILENT));
        assert!(notice(true).text().contains(&shown[0].1));
    }
}
