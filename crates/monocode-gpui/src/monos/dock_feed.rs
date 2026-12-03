//! What the Agent Dock reads from `Monos` (spec 5.2, 6.2): plain data only.
use super::Monos;
use crate::agent_dock::feed::{DockSnapshot, SeatSnapshot};
use crate::agent_dock::model::{SeatId, SeatInput};
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::SeatFlags;
use gpui::{App, Context};
use std::collections::{BTreeSet, HashMap, HashSet};

/// What the sessions a Mono started tell the dock: which Monos have one that
/// waits for the user (6.2 `waiting`) and which launches failed (6.2.1 d).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LaunchFacts {
    /// Ids of the Monos with a launched session that waits on a question or
    /// a permission prompt.
    pub waiting: HashSet<String>,
    /// Per Mono, the ids of its non-dismissed launches that failed.
    pub failed: HashMap<String, BTreeSet<String>>,
}

fn hex(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

impl Monos {
    /// The launched-session facts as they stand now.
    fn launch_facts(&self, cx: &App) -> LaunchFacts {
        let Some(owner) = self.owner.upgrade() else {
            return LaunchFacts::default();
        };
        let mut facts = LaunchFacts {
            waiting: self
                .launched_inputs(cx)
                .into_iter()
                .map(|(waiting, _, _)| waiting.mono)
                .collect(),
            ..Default::default()
        };
        let owner = owner.read(cx);
        for mono in &self.roster.monos {
            for launch in mono.launches.iter().filter(|l| !l.dismissed) {
                let failed = owner
                    .mono_session_entity(launch.session_id)
                    .is_some_and(|s| super::cards::launched_state(s.read(cx), cx) == "failed");
                if failed {
                    facts
                        .failed
                        .entry(mono.id.clone())
                        .or_default()
                        .insert(launch.session_id.to_string());
                }
            }
        }
        facts
    }

    /// Reads the launched sessions again and wakes the dock when they changed:
    /// a session's own change does not notify `Monos`. Run on every tick.
    pub(super) fn refresh_dock_launch(&mut self, cx: &mut Context<Self>) {
        let facts = self.launch_facts(cx);
        if facts != self.dock_launch {
            self.dock_launch = facts;
            cx.notify();
        }
    }

    /// The user opens this Mono's panel: the dock clears its failed dot (6.2.1).
    /// Deferred, because the caller may be inside an update of the dock itself.
    pub(super) fn acknowledge_dock_failures(&self, id: &str, cx: &mut Context<Self>) {
        let Some(dock) = self.dock.clone() else {
            return;
        };
        let id = id.to_string();
        cx.defer(move |cx| dock.update(cx, |dock, cx| dock.acknowledge(&id, cx)));
    }

    /// The dock's panel window, shown or hidden.
    pub(crate) fn dock_panel_handle(
        &self,
    ) -> Option<gpui::WindowHandle<super::floating::Floating>> {
        self.dock_panel
    }

    /// The dock preferences, as Settings and the tray store them.
    pub(crate) fn dock_prefs(&self) -> DockPrefs {
        self.prefs.dock.clone()
    }

    /// Every chat a seat reads, the Chief's included, so the dock hears of a
    /// background Mono that changes.
    pub(crate) fn dock_chats(
        &self,
    ) -> Vec<(String, gpui::Entity<crate::conversation::Conversation>)> {
        self.chats
            .iter()
            .map(|(id, chat)| (id.clone(), chat.clone()))
            .chain(
                self.chief_chat()
                    .map(|c| (super::CHIEF_ID.to_string(), c.clone())),
            )
            .collect()
    }

    /// The seats as the dock shows them: the Chief (when on), then every Mono
    /// of the roster in order. Nothing here carries a title or an error text.
    pub(crate) fn dock_snapshot(&self, cx: &App) -> DockSnapshot {
        let chief = self.chief_enabled().then(|| {
            let chief = self.roster.chief.as_ref();
            let chat = self.chief_chat();
            SeatSnapshot {
                input: SeatInput {
                    id: SeatId::Chief,
                    name: self.chief_label(),
                    mascot: chief.map(|c| c.mascot.clone()).unwrap_or_default(),
                    color: hex(chief.map_or(0, |c| c.color)),
                    flags: SeatFlags {
                        count: self.chief_open_count() as u32,
                        ..Default::default()
                    },
                },
                outbox_errors: BTreeSet::new(),
                working: chat.is_some_and(|c| c.read(cx).responding()),
                usage_limit: false,
                last_turn: chat.and_then(|c| c.read(cx).dock_last_turn()),
                turns_done: chat.map_or(0, |c| c.read(cx).dock_turns_done()),
                failed_launches: BTreeSet::new(),
            }
        });
        let monos = self
            .roster
            .monos
            .iter()
            .map(|mono| {
                let chat = self.chats.get(&mono.id).map(|c| c.read(cx));
                let active = self.active.as_deref() == Some(&mono.id);
                // Like the rail: an open Mono has already been seen.
                let unread = if active {
                    0
                } else {
                    self.chats
                        .get(&mono.id)
                        .map(|v| {
                            v.read(cx)
                                .mono_rows(cx)
                                .iter()
                                .skip(mono.seen_rows)
                                .filter(|r| {
                                    r.role == "assistant" && r.first && !r.text.trim().is_empty()
                                })
                                .count()
                        })
                        .unwrap_or(0)
                };
                let working = chat.is_some_and(|c| c.responding());
                let usage_limit = chat.is_some_and(|c| c.mono_usage_limited());
                SeatSnapshot {
                    input: SeatInput {
                        id: SeatId::Mono(mono.id.clone()),
                        name: mono.label(),
                        mascot: mono.mascot.clone(),
                        color: hex(mono.color),
                        flags: SeatFlags {
                            // An approval or question in its own chat, or a session
                            // it started that waits for an answer.
                            waiting: chat.is_some_and(|c| c.needs_approval())
                                || self.dock_launch.waiting.contains(&mono.id),
                            failed: false,
                            limit: usage_limit,
                            working,
                            count: unread as u32,
                        },
                    },
                    outbox_errors: mono
                        .outbox
                        .iter()
                        .filter(|m| m.error.is_some())
                        .map(|m| m.id.clone())
                        .collect(),
                    working,
                    usage_limit,
                    last_turn: chat.and_then(|c| c.dock_last_turn()),
                    turns_done: chat.map_or(0, |c| c.dock_turns_done()),
                    failed_launches: self
                        .dock_launch
                        .failed
                        .get(&mono.id)
                        .cloned()
                        .unwrap_or_default(),
                }
            })
            .collect();
        DockSnapshot {
            prefs: self.dock_prefs(),
            monos_enabled: self.prefs.monos,
            chief,
            monos,
            failed_reports: self.failed_reports.clone(),
        }
    }
}
