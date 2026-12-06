//! Settings > Connections > Desktop peers: the executor side of the multi-desktop Chief. Another
//! desktop of the same account (the primary) may read this desktop's status and, if the owner
//! allows it, send commands through the Monos picked here. Off by default; nothing is shared
//! until the owner compares the two fingerprints and confirms, with a required selection of
//! Monos and projects. Revoke drops the row at once.
use super::web_app::group_fingerprint;
use crate::{
    modal,
    settings::{
        SettingsEvent, SettingsView,
        widgets::{checkbox, note, secondary_button},
    },
    theme::*,
};
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};
use monocode_core::mobile::{Permission, host::Device};
use std::collections::HashSet;

const CARD_WIDTH: f32 = 480.;

/// Which desktop a dialog is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::settings) enum Target {
    /// A desktop waiting for confirmation, by key fingerprint.
    Pending(String),
    /// A confirmed desktop, by row id (Change).
    Row(String),
}

/// What the owner has ticked in the Confirm or Change dialog. Nothing is ticked at first: the
/// selection is required.
pub(in crate::settings) struct Draft {
    pub(in crate::settings) target: Target,
    pub(in crate::settings) permission: Permission,
    projects: HashSet<String>,
    monos: HashSet<String>,
    pub(in crate::settings) accept_commands: bool,
    /// "Allow session reads" (only in the Change dialog of a linked desktop).
    pub(in crate::settings) read_sessions: bool,
    /// "Accept session starts" (needs Control). Off at first, separate from commands.
    pub(in crate::settings) accept_starts: bool,
    /// "Allow creating Monos" (needs starts). Off at first.
    pub(in crate::settings) accept_mono_create: bool,
    /// "Accept direct sends" (needs Control). Off at first, separate from commands and starts.
    pub(in crate::settings) accept_direct: bool,
}

impl Draft {
    pub(in crate::settings) fn pending(fingerprint: &str) -> Self {
        Self {
            target: Target::Pending(fingerprint.to_owned()),
            permission: Permission::Read,
            projects: HashSet::new(),
            monos: HashSet::new(),
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            accept_direct: false,
        }
    }

    fn change(row: &Device) -> Self {
        Self {
            target: Target::Row(row.id.clone()),
            permission: row.permission,
            projects: row.projects.iter().flatten().cloned().collect(),
            monos: row.monos.iter().flatten().cloned().collect(),
            accept_commands: row.accept_commands,
            read_sessions: row.read_sessions,
            accept_starts: row.accept_starts,
            accept_mono_create: row.accept_mono_create,
            accept_direct: row.accept_direct,
        }
    }

    pub(in crate::settings) fn project_ticked(&self, id: &str) -> bool {
        self.projects.contains(id)
    }

    pub(in crate::settings) fn mono_ticked(&self, id: &str) -> bool {
        self.monos.contains(id)
    }

    pub(in crate::settings) fn toggle_project(&mut self, id: &str) {
        if !self.projects.remove(id) {
            self.projects.insert(id.to_owned());
        }
    }

    pub(in crate::settings) fn toggle_mono(&mut self, id: &str) {
        if !self.monos.remove(id) {
            self.monos.insert(id.to_owned());
        }
    }

    /// Both lists have something ticked. Confirm stays disabled until then.
    pub(in crate::settings) fn ready(&self) -> bool {
        !self.projects.is_empty() && !self.monos.is_empty()
    }

    /// The `(projects, monos)` to save: the ticked ids of the catalog in its order, then the
    /// ticked ids the catalog no longer lists (kept, never dropped by a toggle).
    pub(in crate::settings) fn selection(
        &self,
        projects: &[(String, String)],
        monos: &[(String, String)],
    ) -> (Vec<String>, Vec<String>) {
        fn pick(ticked: &HashSet<String>, catalog: &[(String, String)]) -> Vec<String> {
            let mut ids: Vec<String> = catalog
                .iter()
                .map(|(id, _)| id.clone())
                .filter(|id| ticked.contains(id))
                .collect();
            let mut extras: Vec<String> = ticked
                .iter()
                .filter(|id| !catalog.iter().any(|(known, _)| known == *id))
                .cloned()
                .collect();
            extras.sort();
            ids.extend(extras);
            ids
        }
        (pick(&self.projects, projects), pick(&self.monos, monos))
    }
}

/// What the Desktop peers section remembers between frames.
#[derive(Default)]
pub(in crate::settings) struct PeersState {
    pub(in crate::settings) draft: Option<Draft>,
    /// The row whose revoke waits for confirmation, as (id, name).
    pub(in crate::settings) revoking: Option<(String, String)>,
}

fn permission_label(permission: Permission) -> &'static str {
    match permission {
        Permission::Read => "Read-only",
        Permission::Control => "Control",
    }
}

fn count_text(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn section_label(text: &'static str) -> gpui::Div {
    div()
        .mt(px(16.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(content(0.6))
        .child(text)
}

fn print(selector: &'static str, caption: &'static str, fingerprint: &str) -> AnyElement {
    div()
        .min_w_0()
        .flex_1()
        .child(
            div()
                .text_size(px(11.))
                .text_color(content(0.5))
                .child(caption),
        )
        .child(
            div()
                .debug_selector(move || selector.into())
                .mt(px(2.))
                .text_size(px(13.))
                .line_height(px(19.))
                .font_weight(FontWeight::MEDIUM)
                .child(group_fingerprint(fingerprint)),
        )
        .into_any_element()
}

fn list(rows: Vec<AnyElement>) -> AnyElement {
    div()
        .mt_3()
        .overflow_hidden()
        .rounded_xl()
        .border_1()
        .border_color(content(0.1))
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .when(ix > 0, |d| d.border_t_1().border_color(content(0.1)))
                .child(row)
        }))
        .into_any_element()
}

fn row_base() -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_4()
        .py_4()
}

fn heading(text: &'static str) -> AnyElement {
    div()
        .mt_5()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
        .into_any_element()
}

fn name_block(name: String, fingerprint: &str, extra: String) -> gpui::Div {
    div()
        .min_w_0()
        .flex_1()
        .child(
            div()
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(name),
        )
        .child(
            div()
                .mt_1()
                .text_size(px(11.))
                .text_color(content(0.5))
                .child(group_fingerprint(fingerprint)),
        )
        .child(
            div()
                .mt_1()
                .text_size(px(12.))
                .text_color(content(0.5))
                .child(extra),
        )
}

/// The first characters of a fingerprint, for selectors.
fn key(fingerprint: &str) -> String {
    fingerprint.chars().take(16).collect()
}

impl SettingsView {
    pub(in crate::settings) fn peers_overlay_open(&self) -> bool {
        self.peers_ui.draft.is_some() || self.peers_ui.revoking.is_some()
    }

    /// Closes the dialogs when what they are about is gone: a desktop confirmed or denied
    /// elsewhere, or a row that was revoked.
    pub(in crate::settings) fn peers_context_changed(&mut self) {
        let Some(peers) = self.ctx.peers.as_ref() else {
            self.peers_ui = PeersState::default();
            return;
        };
        if let Some(draft) = &self.peers_ui.draft {
            let present = match &draft.target {
                Target::Pending(fingerprint) => {
                    peers.pending.iter().any(|p| &p.fingerprint == fingerprint)
                }
                Target::Row(id) => peers.rows.iter().any(|row| &row.id == id),
            };
            if !present {
                self.peers_ui.draft = None;
            }
        }
        if let Some((id, _)) = &self.peers_ui.revoking
            && !peers.rows.iter().any(|row| &row.id == id)
        {
            self.peers_ui.revoking = None;
        }
    }

    pub(in crate::settings) fn leave_peers(&mut self) {
        self.peers_ui = PeersState::default();
    }

    /// Escape closes the innermost Desktop peers dialog.
    pub(in crate::settings) fn dismiss_peers(&mut self, cx: &mut Context<Self>) -> bool {
        let closed =
            self.peers_ui.draft.take().is_some() || self.peers_ui.revoking.take().is_some();
        if closed {
            cx.notify();
        }
        closed
    }

    /// Confirm on a waiting desktop: opens the dialog with nothing ticked.
    pub(in crate::settings) fn open_peer_confirm(
        &mut self,
        fingerprint: &str,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.ctx.peers.as_ref().is_some_and(|peers| {
            peers
                .pending
                .iter()
                .any(|peer| peer.fingerprint == fingerprint)
        });
        if waiting {
            self.peers_ui.draft = Some(Draft::pending(fingerprint));
            cx.notify();
        }
    }

    /// Change on a confirmed row: opens the dialog with what the row has now.
    fn open_peer_change(&mut self, id: &str, cx: &mut Context<Self>) {
        let row = self
            .ctx
            .peers
            .as_ref()
            .and_then(|peers| peers.rows.iter().find(|row| row.id == id));
        if let Some(row) = row {
            self.peers_ui.draft = Some(Draft::change(row));
            cx.notify();
        }
    }

    pub(super) fn desktop_peers_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(peers) = self.ctx.peers.clone() else {
            return Vec::new();
        };
        let paired = self.ctx.web.as_ref().is_some_and(|web| web.paired);
        let mut page = vec![
            div()
                .debug_selector(|| "peers-header".into())
                .mt_10()
                .pt_8()
                .border_t_1()
                .border_color(content(0.1))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Desktop peers"),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(px(12.))
                        .line_height(px(19.5))
                        .text_color(content(0.45))
                        .child(
                            "Let another desktop of yours, signed in to the same account, read what this one is doing and, if you allow it, send commands or start new work through the Monos you pick. Off by default.",
                        ),
                )
                .into_any_element(),
        ];
        let enabled = peers.flags.enabled;
        let master = self.toggle(
            "desktop-peers",
            "Allow another desktop of mine to read status",
            enabled,
            !paired,
            cx,
            |this, on, cx| {
                // Shown at once: turning it off drops every peer from the page.
                if let Some(peers) = this.ctx.peers.as_mut() {
                    peers.flags.enabled = on;
                }
                cx.emit(SettingsEvent::PeerSetEnabled(on));
                cx.notify();
            },
        );
        let mut rows = vec![self.row(
            Some("desktop-peers"),
            true,
            "Allow another desktop of mine to read status",
            Some(
                if paired {
                    "Turning it off disconnects every peer and cancels the commands that have not been sent yet"
                } else {
                    "Pair this desktop with the web app first: peers are linked through your web account"
                }
                .into(),
            ),
            vec![master],
        )];
        if enabled {
            let accept = self.toggle(
                "desktop-peers-accept",
                "Accept commands from peers",
                peers.flags.accept_peer_commands,
                false,
                cx,
                |this, on, cx| {
                    if let Some(peers) = this.ctx.peers.as_mut() {
                        peers.flags.accept_peer_commands = on;
                    }
                    cx.emit(SettingsEvent::PeerSetAcceptCommands(on));
                    cx.notify();
                },
            );
            rows.push(self.row(
                Some("desktop-peers-accept"),
                false,
                "Accept commands from peers",
                Some(
                    "A peer with Control can still send nothing until this is on and its own Accept commands switch is on. Off by default"
                        .into(),
                ),
                vec![accept],
            ));
            let accept_starts = self.toggle(
                "desktop-peers-accept-starts",
                "Accept session starts from peers",
                peers.flags.accept_peer_starts,
                false,
                cx,
                |this, on, cx| {
                    if let Some(peers) = this.ctx.peers.as_mut() {
                        peers.flags.accept_peer_starts = on;
                    }
                    cx.emit(SettingsEvent::PeerSetAcceptStarts(on));
                    cx.notify();
                },
            );
            rows.push(self.row(
                Some("desktop-peers-accept-starts"),
                false,
                "Accept session starts from peers",
                Some(
                    "Lets a peer start new work in a project you shared, through the Monos you picked. Separate from commands: a peer needs Control, this switch and its own Accept session starts switch. Off by default. Turning it off cancels the starts that have not run yet"
                        .into(),
                ),
                vec![accept_starts],
            ));
            let accept_direct = self.toggle(
                "desktop-peers-accept-direct",
                "Accept direct sends from peers",
                peers.flags.accept_peer_direct,
                false,
                cx,
                |this, on, cx| {
                    if let Some(peers) = this.ctx.peers.as_mut() {
                        peers.flags.accept_peer_direct = on;
                    }
                    cx.emit(SettingsEvent::PeerSetAcceptDirect(on));
                    cx.notify();
                },
            );
            rows.push(self.row(
                Some("desktop-peers-accept-direct"),
                false,
                "Accept direct sends from peers",
                Some(
                    "Lets a peer deliver a text straight to a session that no Mono owns, in a project you shared, with no Mono reading it first. Separate from commands and starts: a peer needs Control, this switch and its own Accept direct sends switch. Off by default. Turning it off cancels the direct sends that have not been delivered yet"
                        .into(),
                ),
                vec![accept_direct],
            ));
        }
        page.push(
            div()
                .mt_5()
                .rounded_xl()
                .border_1()
                .border_color(content(0.1))
                .children(rows)
                .into_any_element(),
        );
        if !enabled {
            return page;
        }
        page.extend(self.peers_pending(&peers, cx));
        page.extend(self.peers_rows(&peers, cx));
        page.extend(self.peers_denied(&peers, cx));
        if peers.pending.is_empty() && peers.rows.is_empty() && peers.denied.is_empty() {
            page.push(
                div()
                    .mt_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(content(0.1))
                    .child(note(
                        "No desktop is linked. On the web app, open this desktop's page and allow another desktop to read it.",
                    ))
                    .into_any_element(),
            );
        }
        page
    }

    fn peers_pending(
        &mut self,
        peers: &monocode_core::mobile::host::PeerStatus,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if peers.pending.is_empty() {
            return Vec::new();
        }
        let rows = peers
            .pending
            .iter()
            .map(|peer| {
                let fingerprint = peer.fingerprint.clone();
                let key = key(&fingerprint);
                let (confirm, deny) = (fingerprint.clone(), fingerprint.clone());
                row_base()
                    .debug_selector({
                        let key = key.clone();
                        move || format!("peer-pending-{key}")
                    })
                    .child(name_block(
                        peer.name.clone(),
                        &fingerprint,
                        if peer.online {
                            "Asks to read this desktop, online now".into()
                        } else {
                            "Asks to read this desktop, offline".into()
                        },
                    ))
                    .child(
                        secondary_button(
                            SharedString::from(format!("peer-confirm-{key}")),
                            "Confirm",
                            false,
                            false,
                        )
                        .debug_selector({
                            let key = key.clone();
                            move || format!("peer-confirm-{key}")
                        })
                        .child("Confirm")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.open_peer_confirm(&confirm, cx)),
                        ),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(format!("peer-deny-{key}")),
                            "Deny",
                            true,
                            false,
                        )
                        .debug_selector({
                            let key = key.clone();
                            move || format!("peer-deny-{key}")
                        })
                        .child("Deny")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(peers) = this.ctx.peers.as_mut() {
                                peers.pending.retain(|peer| peer.fingerprint != deny);
                            }
                            cx.emit(SettingsEvent::PeerDeny(deny.clone()));
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            })
            .collect();
        vec![heading("Waiting for your confirmation"), list(rows)]
    }

    fn peers_rows(
        &mut self,
        peers: &monocode_core::mobile::host::PeerStatus,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if peers.rows.is_empty() {
            return Vec::new();
        }
        let rows = peers
            .rows
            .iter()
            .map(|row| {
                let id = row.id.clone();
                let (change, revoke) = (id.clone(), (id.clone(), row.name.clone()));
                let mut detail = format!(
                    "{}, {}, {}",
                    permission_label(row.permission),
                    count_text(row.monos.as_ref().map_or(0, Vec::len), "Mono"),
                    count_text(row.projects.as_ref().map_or(0, Vec::len), "project"),
                );
                if row.permission == Permission::Control {
                    detail.push_str(if row.accept_commands {
                        ", accepts commands"
                    } else {
                        ", commands off"
                    });
                    detail.push_str(if row.accept_starts && row.accept_mono_create {
                        ", accepts starts and new Monos"
                    } else if row.accept_starts {
                        ", accepts starts"
                    } else {
                        ", starts off"
                    });
                    detail.push_str(if row.accept_direct {
                        ", accepts direct sends"
                    } else {
                        ", direct sends off"
                    });
                }
                detail.push_str(if row.read_sessions {
                    ", session reads on"
                } else {
                    ", session reads off"
                });
                // A hint from the relay, never an authorization.
                let online = peers.is_online(row);
                detail.push_str(if online { ", online" } else { ", offline" });
                row_base()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("peer-row-{id}")
                    })
                    .child(
                        div()
                            .debug_selector({
                                let id = id.clone();
                                move || {
                                    format!(
                                        "peer-{}-{id}",
                                        if online { "online" } else { "offline" }
                                    )
                                }
                            })
                            .flex_1()
                            .min_w_0()
                            .child(name_block(row.name.clone(), &row.fingerprint, detail)),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(format!("peer-change-{id}")),
                            "Change",
                            false,
                            false,
                        )
                        .debug_selector({
                            let id = id.clone();
                            move || format!("peer-change-{id}")
                        })
                        .child("Change")
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.open_peer_change(&change, cx)),
                        ),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(format!("peer-revoke-{id}")),
                            "Revoke",
                            true,
                            false,
                        )
                        .debug_selector({
                            let id = id.clone();
                            move || format!("peer-revoke-{id}")
                        })
                        .child("Revoke")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.peers_ui.revoking = Some(revoke.clone());
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            })
            .collect();
        vec![heading("Linked desktops"), list(rows)]
    }

    fn peers_denied(
        &mut self,
        peers: &monocode_core::mobile::host::PeerStatus,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if peers.denied.is_empty() {
            return Vec::new();
        }
        let rows = peers
            .denied
            .iter()
            .map(|entry| {
                let fingerprint = entry.fingerprint.clone();
                let key = key(&fingerprint);
                let again = fingerprint.clone();
                row_base()
                    .debug_selector({
                        let key = key.clone();
                        move || format!("peer-denied-{key}")
                    })
                    .child(name_block(
                        "Revoked here".into(),
                        &fingerprint,
                        "Not offered for confirmation again until you allow it".into(),
                    ))
                    .child(
                        secondary_button(
                            SharedString::from(format!("peer-allow-again-{key}")),
                            "Allow again",
                            false,
                            false,
                        )
                        .debug_selector({
                            let key = key.clone();
                            move || format!("peer-allow-again-{key}")
                        })
                        .child("Allow again")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::PeerAllowAgain(again.clone()));
                        })),
                    )
                    .into_any_element()
            })
            .collect();
        vec![heading("Revoked on this desktop"), list(rows)]
    }

    /// The innermost open Desktop peers dialog, over the whole window.
    pub(in crate::settings) fn peers_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let weak = cx.weak_entity();
        let dismiss = move |_: &mut Window, cx: &mut gpui::App| {
            let _ = weak.update(cx, |this, cx| {
                this.dismiss_peers(cx);
            });
        };
        if let Some(card) = self.peer_draft_card(window, cx) {
            return Some(modal::overlay("peer-confirm", card, dismiss).into_any_element());
        }
        let (id, name) = self.peers_ui.revoking.clone()?;
        Some(
            modal::overlay("peer-revoke", self.peer_revoke_card(id, name, cx), dismiss)
                .into_any_element(),
        )
    }

    fn peer_revoke_card(&self, id: String, name: String, cx: &mut Context<Self>) -> AnyElement {
        modal::card()
            .id("peer-revoke-dialog")
            .debug_selector(|| "peer-revoke-dialog".into())
            .role(gpui::Role::Dialog)
            .aria_label("Revoke a linked desktop")
            .child(
                modal::card_body()
                    .child(modal::title(format!("Revoke {name}?")))
                    .child(div().mt(px(8.)).child(modal::body(
                        "It disconnects right away, the commands it sent that have not been delivered are cancelled, and it is not offered for confirmation again until you allow it.",
                    )))
                    .child(
                        modal::actions()
                            .child(
                                modal::ghost_button("peer-revoke-cancel", "Cancel")
                                    .debug_selector(|| "peer-revoke-cancel".into())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.peers_ui.revoking = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                modal::danger_button("peer-revoke-confirm", "Revoke")
                                    .debug_selector(|| "peer-revoke-confirm".into())
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.peers_ui.revoking = None;
                                        // The row is gone at once; the host call follows.
                                        if let Some(peers) = this.ctx.peers.as_mut() {
                                            peers.rows.retain(|row| row.id != id);
                                        }
                                        cx.emit(SettingsEvent::PeerRevoke(id.clone()));
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// The two fingerprints the dialog shows: the other desktop's, computed here from its key,
    /// and this desktop's own. `None` without an open dialog.
    pub(in crate::settings) fn peer_dialog_prints(&self) -> Option<(String, String)> {
        let draft = self.peers_ui.draft.as_ref()?;
        let peers = self.ctx.peers.as_ref()?;
        let theirs = match &draft.target {
            Target::Pending(fingerprint) => peers
                .pending
                .iter()
                .find(|peer| &peer.fingerprint == fingerprint)?
                .fingerprint
                .clone(),
            Target::Row(id) => peers
                .rows
                .iter()
                .find(|row| &row.id == id)?
                .fingerprint
                .clone(),
        };
        let own = self
            .ctx
            .web
            .as_ref()
            .and_then(|web| web.fingerprint.clone())
            .unwrap_or_default();
        Some((theirs, own))
    }

    /// The Confirm dialog of a waiting desktop (both fingerprints, the selection, the
    /// permission) or the Change dialog of a confirmed one.
    fn peer_draft_card(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let draft = self.peers_ui.draft.as_ref()?;
        let peers = self.ctx.peers.as_ref()?;
        let target = draft.target.clone();
        let (name, pending) = match &target {
            Target::Pending(fingerprint) => {
                let peer = peers
                    .pending
                    .iter()
                    .find(|peer| &peer.fingerprint == fingerprint)?;
                (
                    monocode_core::mobile::web_link::session::clean_name(&peer.name),
                    true,
                )
            }
            Target::Row(id) => {
                let row = peers.rows.iter().find(|row| &row.id == id)?;
                (row.name.clone(), false)
            }
        };
        let (peer_fingerprint, own) = self.peer_dialog_prints()?;
        let permission = draft.permission;
        let accept = draft.accept_commands;
        let reads = draft.read_sessions;
        let accept_starts = draft.accept_starts;
        let accept_create = draft.accept_mono_create;
        let accept_direct = draft.accept_direct;
        let ready = draft.ready();
        let projects = self.ctx.web_projects.clone();
        let monos = self.ctx.web_monos.clone();
        let rows = |list: &[(String, String)], mono: bool| -> Vec<AnyElement> {
            list.iter()
                .map(|(id, label)| {
                    let ticked = if mono {
                        draft.mono_ticked(id)
                    } else {
                        draft.project_ticked(id)
                    };
                    let key = format!(
                        "peer-confirm-{}-{id}",
                        if mono { "mono" } else { "project" }
                    );
                    let id = id.clone();
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            checkbox(SharedString::from(key), label.clone(), ticked, false)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(draft) = this.peers_ui.draft.as_mut() {
                                        if mono {
                                            draft.toggle_mono(&id);
                                        } else {
                                            draft.toggle_project(&id);
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .child(label.clone()),
                        )
                        .into_any_element()
                })
                .collect()
        };
        let project_rows = rows(&projects, false);
        let mono_rows = rows(&monos, true);
        let permission_control = self.segmented(
            "peer-confirm-permission",
            "Permission",
            if permission == Permission::Control {
                "control"
            } else {
                "read"
            },
            &[("read", "Read-only"), ("control", "Control")],
            cx,
            |this, option, cx| {
                if let Some(draft) = this.peers_ui.draft.as_mut() {
                    draft.permission = if option == "control" {
                        Permission::Control
                    } else {
                        draft.accept_commands = false;
                        draft.accept_starts = false;
                        draft.accept_mono_create = false;
                        draft.accept_direct = false;
                        Permission::Read
                    };
                }
                cx.notify();
            },
        );
        let accept_row = (permission == Permission::Control).then(|| {
            div().mt(px(10.)).child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        checkbox(
                            "peer-confirm-accept",
                            "Accept commands from this desktop",
                            accept,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(draft) = this.peers_ui.draft.as_mut() {
                                draft.accept_commands = !draft.accept_commands;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(13.))
                            .child("Accept commands from this desktop"),
                    ),
            )
        });
        // Offered for a desktop that is already linked, for read-only and control alike.
        let reads_row = (!pending).then(|| {
            div()
                .mt(px(10.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            checkbox(
                                "peer-confirm-reads",
                                "Allow session reads",
                                reads,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(draft) = this.peers_ui.draft.as_mut() {
                                    draft.read_sessions = !draft.read_sessions;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .child("Allow session reads"),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "peer-confirm-reads-note".into())
                        .mt(px(4.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(
                            "Lets that desktop read the text of the last exchanges of the sessions it can see. When on, that text is sent to the other desktop and then to the model provider its Chief uses. Off by default.",
                        ),
                )
        });
        // Starting new work is its own permission: it is shown with a plain warning, and creating
        // a Mono is offered only once starts are on.
        let starts_row = (permission == Permission::Control).then(|| {
            let mut block = div()
                .mt(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            checkbox(
                                "peer-confirm-accept-starts",
                                "Accept session starts from this desktop",
                                accept_starts,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(draft) = this.peers_ui.draft.as_mut() {
                                    draft.accept_starts = !draft.accept_starts;
                                    if !draft.accept_starts {
                                        draft.accept_mono_create = false;
                                    }
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .child("Accept session starts from this desktop"),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "peer-confirm-starts-warning".into())
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(
                            "A start launches a new session that can edit files and run commands in the projects you picked, through the Monos you picked. It still needs the owner's Send on the other desktop and the switch \"Accept session starts from peers\" above.",
                        ),
                );
            if accept_starts {
                block = block
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                checkbox(
                                    "peer-confirm-accept-create",
                                    "Allow creating Monos for it",
                                    accept_create,
                                    false,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(draft) = this.peers_ui.draft.as_mut() {
                                        draft.accept_mono_create = !draft.accept_mono_create;
                                    }
                                    cx.notify();
                                })),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .child("Allow creating Monos for it"),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "peer-confirm-create-warning".into())
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(content(0.6))
                            .child(
                                "This desktop may then create up to 3 Monos for it, each covering one project you picked. You keep them if you revoke it.",
                            ),
                    );
            }
            block
        });
        // A direct send reaches a session without a Mono reading it first, so it is its own
        // permission with a plain warning, independent of commands and starts.
        let direct_row = (permission == Permission::Control).then(|| {
            div()
                .mt(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            checkbox(
                                "peer-confirm-accept-direct",
                                "Accept direct sends from this desktop",
                                accept_direct,
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(draft) = this.peers_ui.draft.as_mut() {
                                    draft.accept_direct = !draft.accept_direct;
                                }
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .child("Accept direct sends to sessions no Mono owns"),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "peer-confirm-direct-warning".into())
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(
                            "A direct send goes to the session without a Mono reviewing it. It can only reach a session in the projects you picked that no Mono of yours owns. It still needs the owner's Send on the other desktop and the switch \"Accept direct sends from peers\" above.",
                        ),
                )
        });
        let mut header = div().flex().flex_col().child(modal::title(if pending {
            "Confirm this desktop?"
        } else {
            "Change what this desktop may do"
        }));
        header = header
            .child(
                div()
                    .mt(px(12.))
                    .text_size(px(11.))
                    .text_color(content(0.5))
                    .child("Name sent by the desktop"),
            )
            .child(
                div()
                    .debug_selector(|| "peer-confirm-name".into())
                    .mt(px(2.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            );
        if pending {
            header = header
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(px(12.))
                        .text_color(content(0.5))
                        .child("Anyone can pick any name. Trust the fingerprints, not the name."),
                )
                .child(
                    div()
                        .mt(px(16.))
                        .flex()
                        .gap_4()
                        .child(print(
                            "peer-confirm-peer-fp",
                            "Desktop that asks",
                            &peer_fingerprint,
                        ))
                        .child(print("peer-confirm-own-fp", "This desktop", &own)),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(
                            "Compare both with the screen of the other desktop. They must be the same on both.",
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "peer-confirm-fresh-note".into())
                        .mt(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(
                            "Nothing is carried over from an earlier link. Choose the permission and the Monos again.",
                        ),
                );
        }
        header = header.child(
            div()
                .debug_selector(|| "peer-confirm-privacy".into())
                .mt(px(10.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(content(0.6))
                .child(
                    "Status text (session titles, projects, branches) is sent to the other desktop and then to the model provider its Chief uses. If you later switch on Allow session reads for it, the text of recent exchanges goes the same way.",
                ),
        );
        let lists = div()
            .debug_selector(|| "peer-confirm-lists".into())
            .flex()
            .flex_col()
            .child(section_label("Projects (pick at least one)"))
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(project_rows),
            )
            .child(section_label("Monos (pick at least one)"))
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(mono_rows),
            );
        let ok_label = if pending { "Confirm" } else { "Save" };
        let deny_target = target.clone();
        let footer = div()
            .flex()
            .flex_col()
            .child(section_label("Permission"))
            .child(div().mt(px(6.)).child(permission_control))
            .children(accept_row)
            .children(reads_row)
            .children(starts_row)
            .children(direct_row)
            .child(
                modal::actions()
                    .child(if pending {
                        modal::ghost_button("peer-confirm-deny", "Deny")
                            .debug_selector(|| "peer-confirm-deny".into())
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.peers_ui.draft = None;
                                if let Target::Pending(fingerprint) = &deny_target {
                                    if let Some(peers) = this.ctx.peers.as_mut() {
                                        peers
                                            .pending
                                            .retain(|peer| &peer.fingerprint != fingerprint);
                                    }
                                    cx.emit(SettingsEvent::PeerDeny(fingerprint.clone()));
                                }
                                cx.notify();
                            }))
                    } else {
                        modal::ghost_button("peer-confirm-cancel", "Cancel")
                            .debug_selector(|| "peer-confirm-cancel".into())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.peers_ui.draft = None;
                                cx.notify();
                            }))
                    })
                    .child(
                        modal::disabled(
                            modal::primary_button("peer-confirm-ok", ok_label)
                                .debug_selector(|| "peer-confirm-ok".into()),
                            !ready,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let Some(draft) = this.peers_ui.draft.take() else {
                                return;
                            };
                            if !draft.ready() {
                                // Nothing is shared without a selection.
                                this.peers_ui.draft = Some(draft);
                                return;
                            }
                            let (projects, monos) =
                                draft.selection(&this.ctx.web_projects, &this.ctx.web_monos);
                            let accept_commands =
                                draft.accept_commands && draft.permission == Permission::Control;
                            let accept_starts =
                                draft.accept_starts && draft.permission == Permission::Control;
                            let accept_mono_create = accept_starts && draft.accept_mono_create;
                            let accept_direct =
                                draft.accept_direct && draft.permission == Permission::Control;
                            cx.emit(match draft.target {
                                Target::Pending(fingerprint) => SettingsEvent::PeerConfirm {
                                    fingerprint,
                                    permission: draft.permission,
                                    projects,
                                    monos,
                                    accept_commands,
                                    accept_starts,
                                    accept_mono_create,
                                    accept_direct,
                                },
                                Target::Row(device_id) => SettingsEvent::PeerSetAccess {
                                    device_id,
                                    permission: draft.permission,
                                    projects,
                                    monos,
                                    accept_commands,
                                    read_sessions: draft.read_sessions,
                                    accept_starts,
                                    accept_mono_create,
                                    accept_direct,
                                },
                            });
                            cx.notify();
                        })),
                    ),
            );
        Some(
            modal::scroll_card(
                "peer-confirm-scroll",
                modal::max_card_height(window),
                header,
                lists,
                footer,
            )
            .w(px(CARD_WIDTH))
            .id("peer-confirm-dialog")
            .debug_selector(|| "peer-confirm-dialog".into())
            .role(gpui::Role::Dialog)
            .aria_label(if pending {
                "Confirm a desktop"
            } else {
                "Change a linked desktop"
            })
            .into_any_element(),
        )
    }
}
