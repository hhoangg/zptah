//! What the Agent Dock reads from `Monos` (spec 5.2, 6.2): plain data only.
use super::Monos;
use crate::agent_dock::feed::{DockSnapshot, SeatSnapshot};
use crate::agent_dock::model::{SeatId, SeatInput};
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::SeatFlags;
use gpui::App;
use std::collections::BTreeSet;

fn hex(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

impl Monos {
    /// The dock preferences. Step 3 flattens `DockPrefs` into `Preferences`
    /// and replaces this body; until then the dock is off, and
    /// `ZPTAH_AGENT_DOCK=1` turns it on for development.
    pub(crate) fn dock_prefs(&self) -> DockPrefs {
        #[cfg(test)]
        if let Some(prefs) = &self.dock_prefs_override {
            return prefs.clone();
        }
        static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let forced = *FORCED.get_or_init(|| std::env::var_os("ZPTAH_AGENT_DOCK").is_some());
        DockPrefs {
            agent_dock: forced,
            ..DockPrefs::default()
        }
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
                            waiting: chat.is_some_and(|c| c.needs_approval()),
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
