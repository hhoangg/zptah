//! Slack delivery: runs the Socket Mode listener while the app runs and hands each message queued
//! for a watched thread to its owner as a new turn, a session the way `sessions.send` does and a
//! Mono through its saved outbox. A message stays queued (in `slack.json`) until it is delivered,
//! so a busy session or a restart only delays it.
use super::*;
use monocode_core::slack::{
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
                monocode_core::slack::actions::pin_dot_profile(&dot, only)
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
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RETRY_EVERY).await;
                if this
                    .update(cx, |this, cx| this.deliver_slack(None, cx))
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
            if messages.is_empty() {
                continue;
            }
            let text = watch::turn_text(&messages);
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
                for ask in watch::permission_asks(&messages, &state.dot.user_id) {
                    let body: String = ask.text.chars().take(300).collect();
                    self.deliver_plain_notice(
                        &format!("Slack: Dot needs a permission ({})", owner.label()),
                        &body,
                    );
                }
            }
            let saved = match outcome {
                Ok(()) => shared.update(|s| s.delivered(&owner, &keys)),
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
