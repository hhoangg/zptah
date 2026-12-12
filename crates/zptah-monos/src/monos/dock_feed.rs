//! What the Agent Dock reads from `Monos` (spec 5.2, 6.2): plain data only.
use super::Monos;
use crate::agent_dock::feed::{self, DockSnapshot, SeatSnapshot};
use crate::agent_dock::model::{SeatId, SeatInput};
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::SeatFlags;
use gpui::{App, Context};
use monocode_core::mono::ChatType;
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
        if !self.owner.is_alive() {
            return LaunchFacts::default();
        }
        let mut facts = LaunchFacts {
            waiting: self
                .launched_inputs(cx)
                .into_iter()
                .map(|(waiting, _, _)| waiting.mono)
                .collect(),
            ..Default::default()
        };
        for mono in &self.roster.monos {
            for launch in mono.launches.iter().filter(|l| !l.dismissed) {
                let failed = self
                    .owner
                    .mono_session_entity(launch.session_id, cx)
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
    pub fn refresh_dock_launch(&mut self, cx: &mut Context<Self>) {
        let facts = self.launch_facts(cx);
        if facts != self.dock_launch {
            self.dock_launch = facts;
            cx.notify();
        }
    }

    /// A report could not be posted into this Mono's chat (6.2.1 c). The dock's
    /// failure counter hears of it here, whether or not the dock is on.
    pub fn report_failed(&mut self, id: &str) {
        self.failed_reports.insert(id.into());
        self.observe_failed_reports();
    }

    /// Tells the failure counters that `failed_reports` changed.
    pub(super) fn observe_failed_reports(&self) {
        self.failed_seen
            .borrow_mut()
            .observe_reports(&self.failed_reports);
    }

    /// The user looks at this Mono (opened its panel, or opened it in the main
    /// window): its failed dot clears until a newer failure (6.2.1). The seen
    /// state lives here, so it holds whether or not the dock is on.
    pub(super) fn acknowledge_dock_failures(&self, id: &str, cx: &mut Context<Self>) {
        let snapshot = self.dock_snapshot_raw(cx);
        feed::acknowledge_seat(&snapshot, id, &mut self.failed_seen.borrow_mut());
        // The mark alone changes no other `Monos` state; wake the dock.
        cx.notify();
    }

    /// The dock's panel window, shown or hidden.
    pub(crate) fn dock_panel_handle(
        &self,
    ) -> Option<gpui::WindowHandle<super::floating::Floating>> {
        self.dock_panel
    }

    /// The dock preferences, as Settings and the tray store them.
    pub fn dock_prefs(&self) -> DockPrefs {
        self.prefs.dock.clone()
    }

    /// Every chat a seat reads, the Chief's included, so the dock hears of a
    /// background Mono that changes.
    pub(crate) fn dock_chats(
        &self,
    ) -> Vec<(String, gpui::Entity<crate::conversation::Conversation>)> {
        self.threads
            .live
            .iter()
            .filter_map(|(session, live)| {
                Some((
                    format!("{}:{session}", live.mono),
                    self.chats.get(session)?.clone(),
                ))
            })
            .chain(
                self.chief_chat()
                    .map(|c| (super::CHIEF_ID.to_string(), c.clone())),
            )
            .collect()
    }

    /// The seats as the dock reads them, failed flags set from the seen state
    /// kept here (6.2.1).
    pub(crate) fn dock_snapshot(&self, cx: &App) -> DockSnapshot {
        let mut snapshot = self.dock_snapshot_raw(cx);
        feed::mark_failed(&mut snapshot, &mut self.failed_seen.borrow_mut());
        snapshot
    }

    /// The Chief (when on), then every Mono of the roster in order, hidden ones
    /// included (the presentation drops them unless they need the owner). The
    /// failed flags are not set. Nothing here carries a title or an error text.
    fn dock_snapshot_raw(&self, cx: &App) -> DockSnapshot {
        let shown = self.dock_panel_shown(cx);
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
                    hidden: false,
                    open: shown.as_deref() == Some(super::CHIEF_ID),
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
                // One reading for both chat types (V3): a Single Mono's numbers are its
                // permanent thread's, as they always were; a Threads Mono's come from all of its
                // threads (10.6).
                let summary = self.mono_summary(mono, cx);
                let threads_mono = mono.chat_type == ChatType::Threads;
                let chat = self.single_chat(&mono.id).map(|c| c.read(cx));
                let unread = summary.unread;
                let views = self.views_of(&mono.id);
                let working = if threads_mono {
                    summary.running > 0
                } else {
                    chat.is_some_and(|c| c.responding())
                };
                let usage_limit = if threads_mono {
                    views.iter().any(|(_, v)| v.read(cx).mono_usage_limited())
                } else {
                    chat.is_some_and(|c| c.mono_usage_limited())
                };
                let mut failed_launches = self
                    .dock_launch
                    .failed
                    .get(&mono.id)
                    .cloned()
                    .unwrap_or_default();
                if threads_mono {
                    // A thread whose latest turn failed is a failure the user has not seen
                    // until the dock is acknowledged (the ids work like failed launches).
                    failed_launches.extend(self.failed_thread_ids(&mono.id));
                }
                let (last_turn, turns_done) = if threads_mono {
                    (None, 0)
                } else {
                    (
                        chat.and_then(|c| c.dock_last_turn()),
                        chat.map_or(0, |c| c.dock_turns_done()),
                    )
                };
                SeatSnapshot {
                    input: SeatInput {
                        id: SeatId::Mono(mono.id.clone()),
                        name: mono.label(),
                        mascot: mono.mascot.clone(),
                        color: hex(mono.color),
                        flags: SeatFlags {
                            // An approval or question in its own chat, or a session
                            // it started that waits for an answer.
                            waiting: if threads_mono {
                                summary.needs_input > 0
                            } else {
                                chat.is_some_and(|c| c.needs_approval())
                            } || self.dock_launch.waiting.contains(&mono.id),
                            failed: false,
                            limit: usage_limit,
                            working,
                            count: unread as u32,
                        },
                        hidden: mono.hidden,
                        open: shown.as_deref() == Some(&mono.id),
                    },
                    outbox_errors: mono
                        .outbox
                        .iter()
                        .filter(|m| m.error.is_some())
                        .map(|m| m.id.clone())
                        .collect(),
                    working,
                    usage_limit,
                    last_turn,
                    turns_done,
                    failed_launches,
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
