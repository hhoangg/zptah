//! The Chief on screen: the cards of its proposals in its chat, the label a relayed command
//! carries in a Mono's chat, its entry in the Monos rail and the floating panel, and the click
//! handlers behind the card buttons. Every decision is the manager's (`chief_confirm`,
//! `chief_edit`, `chief_cancel`); the transcript only draws and reports clicks.
use super::peer_hub::PeerHub;
use super::peer_overview::{clean_line, machine_label};
use super::*;
use crate::transcript::{ChiefCard, ChiefCardAction, ChiefCards, ChiefClick, ChiefTone};
use mono::chief::{self as core_chief, Proposal, ProposalState, Route, Surface};

/// The id the Chief goes by where a Mono's id would be (the floating panel's selection).
pub(crate) const CHIEF_ID: &str = core_chief::FILES_ID;

fn note_text(note: &str) -> String {
    match note {
        "sessionBusy" => "Will wait in the session queue",
        "monoBusy" => "The Mono is busy and will take it after its current turn",
        "cloudAsleep" => "Waking the cloud sandbox costs money",
        "queuePaused" => "The session's queue is paused, so it waits until you resume it",
        other => other,
    }
    .into()
}

/// The machine and the Mono of a proposal routed through another desktop, as the owner reads
/// them: from the stored link and its last roster snapshot, cleaned, never from model text.
pub(super) fn remote_names(proposal: &Proposal, hub: &PeerHub) -> Option<(String, String)> {
    let Route::ViaMono {
        mono_id,
        desktop_id: Some(desktop),
    } = &proposal.route
    else {
        return None;
    };
    let link = hub.links.get(desktop);
    let machine = machine_label(link.map_or("", |l| l.name.as_str()));
    // A start through a Mono the desktop will create: the card says so.
    if proposal.route.is_remote_new_mono() {
        return Some((machine, "new Mono".into()));
    }
    // A direct send (phase 6) has no Mono; the card says so plainly.
    if proposal.route.is_remote_direct() {
        return Some((machine, "no Mono".into()));
    }
    let mono = link
        .and_then(|l| l.snapshot.as_ref())
        .and_then(|s| s.mono(mono_id))
        .map(|m| clean_line(&m.name, 40))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "its Mono".into());
    Some((machine, mono))
}

/// The chip of a proposal's state, and how it is tinted.
fn chip(proposal: &Proposal, roster: &Roster, hub: &PeerHub) -> (String, ChiefTone) {
    match &proposal.state {
        ProposalState::AwaitingOwner => ("Waiting for your Send".into(), ChiefTone::Wait),
        ProposalState::QueuedAtMono => {
            let name = match &proposal.route {
                Route::ViaMono {
                    mono_id,
                    desktop_id: None,
                } => roster
                    .get(mono_id)
                    .map_or_else(|| "its Mono".into(), Mono::label),
                Route::ViaMono {
                    desktop_id: Some(_),
                    ..
                } if proposal.route.is_remote_direct() => remote_names(proposal, hub).map_or_else(
                    || "the session".into(),
                    |(machine, _)| format!("the session on {machine}"),
                ),
                Route::ViaMono {
                    desktop_id: Some(_),
                    ..
                } => remote_names(proposal, hub).map_or_else(
                    || "its Mono".into(),
                    |(machine, mono)| format!("{mono} on {machine}"),
                ),
                Route::Direct => "the app".into(),
            };
            (format!("Waiting for {name}"), ChiefTone::Wait)
        }
        ProposalState::QueuedInSession => ("Queued in session".into(), ChiefTone::Wait),
        ProposalState::Sent => ("Sent".into(), ChiefTone::Good),
        // The link was down at Send: nothing was written or queued anywhere.
        ProposalState::Refused(reason)
            if reason == "offline" && proposal.route.remote_desktop().is_some() =>
        {
            ("Offline, not sent".into(), ChiefTone::Bad)
        }
        ProposalState::Refused(reason)
            if proposal.queue.is_some()
                && proposal.confirmed_at.is_none()
                && proposal.route.remote_desktop().is_some() =>
        {
            (
                format!("Queued command dropped, not sent: {reason}"),
                ChiefTone::Bad,
            )
        }
        // The link ended for good (moved to another primary, revoked, unlinked): nothing was sent.
        ProposalState::Refused(reason)
            if reason == "revoked" && proposal.route.remote_desktop().is_some() =>
        {
            ("Desktop link revoked, not sent".into(), ChiefTone::Bad)
        }
        ProposalState::Refused(reason) => (format!("Refused: {reason}"), ChiefTone::Bad),
        ProposalState::NotAttempted => ("Not sent".into(), ChiefTone::Quiet),
        ProposalState::Failed(reason) => (format!("Failed: {reason}"), ChiefTone::Bad),
        ProposalState::Cancelled => ("Cancelled".into(), ChiefTone::Quiet),
        ProposalState::QueuedAtPeer => ("Waiting for the executor".into(), ChiefTone::Wait),
        ProposalState::QueuedOffline => {
            let machine =
                remote_names(proposal, hub).map_or_else(|| "the desktop".to_owned(), |(m, _)| m);
            (
                format!("Queued, not sent. Waiting for {machine}"),
                ChiefTone::Wait,
            )
        }
        ProposalState::AwaitingReconfirm => (
            "Desktop is back. Confirm again to send".into(),
            ChiefTone::Wait,
        ),
        ProposalState::Unknown => (
            "No answer yet, checking with the other desktop".into(),
            ChiefTone::Wait,
        ),
    }
}

/// `<Mono name> → #<id> <title> · <project> · <branch>`, or `Directly → ...`; a start reads
/// `<Mono name|Directly> → new session · <project>`.
fn route_line(proposal: &Proposal, roster: &Roster, hub: &PeerHub) -> String {
    let lead = match &proposal.route {
        Route::ViaMono {
            mono_id,
            desktop_id: None,
        } => roster
            .get(mono_id)
            .map_or_else(|| "Unknown Mono".into(), Mono::label),
        // A direct send names the machine and says plainly that no Mono reads the text first.
        Route::ViaMono {
            desktop_id: Some(_),
            ..
        } if proposal.route.is_remote_direct() => remote_names(proposal, hub).map_or_else(
            || "Directly, no Mono (another desktop)".into(),
            |(machine, _)| format!("Directly, no Mono ({machine})"),
        ),
        // The machine comes first, so a command for another desktop never reads as local.
        Route::ViaMono {
            desktop_id: Some(_),
            ..
        } => remote_names(proposal, hub).map_or_else(
            || "Another desktop".into(),
            |(machine, mono)| format!("{machine} / {mono}"),
        ),
        Route::Direct => "Directly".into(),
    };
    let mut line = format!("{lead} \u{2192} ");
    if matches!(proposal.kind, core_chief::ProposalKind::Start { .. }) {
        line.push_str(&format!("new session \u{b7} {}", proposal.project));
        return line;
    }
    if let Some(id) = proposal.session_id {
        line.push_str(&format!("#{id} "));
    }
    line.push_str(proposal.session_title.trim());
    for part in [Some(&proposal.project), proposal.branch.as_ref()]
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
    {
        line.push_str(&format!(" \u{b7} {part}"));
    }
    line
}

impl Monos {
    pub(crate) fn chief_enabled(&self) -> bool {
        self.prefs.monos && self.roster.chief.as_ref().is_some_and(|c| c.enabled)
    }
    pub(crate) fn chief_label(&self) -> String {
        self.roster
            .chief
            .as_ref()
            .map(core_chief::Chief::label)
            .unwrap_or_else(|| core_chief::DEFAULT_NAME.into())
    }
    /// The chat the floating panel shows for `id`: the Chief's, or a Mono's.
    pub(super) fn chat_for(&self, id: &str) -> Option<Entity<Conversation>> {
        if id == CHIEF_ID {
            self.chief_chat().cloned().filter(|_| self.chief_enabled())
        } else {
            self.chats.get(id).cloned()
        }
    }
    /// The identity the panel shows for `id`: the Chief's stand-in record, or a Mono.
    pub(crate) fn identity_for(&self, id: &str) -> Option<Mono> {
        if id == CHIEF_ID {
            self.roster
                .chief
                .as_ref()
                .filter(|_| self.chief_enabled())
                .map(core_chief::stand_in)
        } else {
            self.roster.get(id).cloned()
        }
    }
    /// Opens the chat behind `id` (a Mono's, or the Chief's) when it is not open yet.
    pub(super) fn ensure_chat_for(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == CHIEF_ID {
            self.ensure_chief_chat(cx);
        } else {
            self.ensure_chat(id, cx);
        }
    }

    // ---- Wiring the Chief's chat ----

    /// Sends what the owner types in the Chief's chat to the Chief, and routes the clicks on
    /// its cards. Called once, when the chat opens.
    pub(super) fn chief_attach(&mut self, view: &Entity<Conversation>, cx: &mut Context<Self>) {
        self.observations
            .push(cx.subscribe(view, |this, chat, event: &MonoSubmitted, cx| {
                // The Chief answers text only: attachments are never dropped silently.
                let sent = if event.attachments.is_empty() {
                    this.chief_send(event.text.clone(), cx)
                } else {
                    Err("The Chief takes text only. Remove the attachments and send again".into())
                };
                match sent {
                    Ok(()) => {
                        if this.chief_notice.take().is_some() {
                            this.changed(cx);
                        }
                    }
                    Err(error) => {
                        // What the owner typed goes back to the composer, not lost.
                        let (text, attachments) = (event.text.clone(), event.attachments.clone());
                        chat.update(cx, |chat, cx| {
                            chat.chief_restore_composer(text, attachments, cx)
                        });
                        this.chief_notice = Some(error);
                        this.changed(cx);
                    }
                }
            }));
        let transcript = view.read(cx).transcript.clone();
        self.observations.push(cx.subscribe(
            &transcript,
            |this, _, event: &ChiefCardAction, cx| {
                // A click reads the shell; it runs once the update that emitted it is over.
                let (id, click) = (event.id.clone(), event.click);
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |this, cx| this.chief_card_click(&id, click, cx));
                });
                let _ = this;
            },
        ));
    }

    /// A button on a card. Errors stay on the card, where the owner clicked.
    pub(crate) fn chief_card_click(&mut self, id: &str, click: ChiefClick, cx: &mut Context<Self>) {
        let result = match click {
            ChiefClick::Send => self.chief_confirm(id, Surface::Desktop, None, cx),
            ChiefClick::Cancel => self.chief_cancel(id, cx),
            ChiefClick::Reconfirm => self.chief_reconfirm(id, cx),
            ChiefClick::Edit => {
                let text = self
                    .chief_proposals()
                    .iter()
                    .find(|p| p.id == id && p.is_open())
                    .map(|p| p.instruction.clone());
                match text {
                    Some(text) => {
                        let editor = cx.new(|cx| {
                            let mut editor = Input::markdown_editor("Command", cx);
                            editor.set_text(text, cx);
                            editor
                        });
                        self.chief_editors.insert(id.to_owned(), editor);
                        Ok(())
                    }
                    None => Err("This command can no longer be edited".into()),
                }
            }
            ChiefClick::Save => match self.chief_editors.get(id) {
                Some(editor) => {
                    let text = editor.read(cx).content.to_string();
                    let saved = self.chief_edit(id, &text, cx);
                    if saved.is_ok() {
                        self.chief_editors.remove(id);
                    }
                    saved
                }
                None => Ok(()),
            },
            ChiefClick::Discard => {
                self.chief_editors.remove(id);
                Ok(())
            }
        };
        match result {
            Ok(()) => {
                self.chief_card_errors.remove(id);
            }
            Err(error) => {
                self.chief_card_errors.insert(id.to_owned(), error);
            }
        }
        self.chief_sync_cards_now(cx);
    }

    // ---- What the chats are shown ----

    /// Hands the proposals to the chats once the update that changed them is over: the notes of
    /// a card read the shell, which may be in the middle of an update right now.
    pub(crate) fn chief_sync_cards(&mut self, cx: &mut Context<Self>) {
        if self.chief_sync_pending {
            return;
        }
        self.chief_sync_pending = true;
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                this.chief_sync_pending = false;
                this.chief_sync_cards_now(cx);
            });
        })
        .detach();
    }

    /// The cards, as the Chief's chat draws them, and the relay labels, as the Monos' chats do.
    /// Reads the shell: never call it inside a shell update.
    pub(crate) fn chief_sync_cards_now(&mut self, cx: &mut Context<Self>) {
        let enabled = self.chief_enabled();
        let name = self.chief_label();
        let mut full = ChiefCards {
            name: name.clone(),
            ..Default::default()
        };
        let mut relays = full.clone();
        if enabled {
            for proposal in self.chief_proposals().to_vec() {
                let (queue_notes, reconfirm) =
                    self.peer_queue_card(&proposal, self.peer_now(), self.chief_chat.is_some());
                let notes = if proposal.is_open() {
                    self.chief_card_notes(&proposal, cx)
                        .into_iter()
                        .map(note_text)
                        .collect()
                } else {
                    queue_notes
                };
                let (state, tone) = chip(&proposal, &self.roster, &self.peer.hub);
                let card = ChiefCard {
                    id: proposal.id.clone(),
                    route: route_line(&proposal, &self.roster, &self.peer.hub),
                    instruction: proposal.instruction.clone(),
                    sent_text: proposal.sent_text_if_different().map(str::to_owned),
                    notes,
                    state,
                    tone,
                    open: proposal.is_open(),
                    queued: proposal.is_queued(),
                    reconfirm,
                    error: self.chief_card_errors.get(&proposal.id).cloned(),
                    editor: self
                        .chief_editors
                        .get(&proposal.id)
                        .filter(|_| proposal.is_open())
                        .cloned(),
                };
                if proposal.route.local_mono().is_some() && !proposal.is_open() {
                    relays.cards.insert(
                        proposal.id.clone(),
                        ChiefCard {
                            route: String::new(),
                            notes: Vec::new(),
                            state: String::new(),
                            tone: ChiefTone::Quiet,
                            open: false,
                            queued: false,
                            reconfirm: false,
                            error: None,
                            editor: None,
                            ..card.clone()
                        },
                    );
                }
                full.cards.insert(proposal.id.clone(), card);
            }
            self.chief_editors
                .retain(|id, _| full.cards.get(id).is_some_and(|c| c.open));
            self.chief_card_errors
                .retain(|id, _| full.cards.contains_key(id));
        }
        if let Some(chat) = self.chief_chat.clone() {
            let transcript = chat.read(cx).transcript.clone();
            transcript.update(cx, |t, cx| t.set_chief_cards(full, cx));
        }
        for chat in self.chats.values().cloned().collect::<Vec<_>>() {
            let transcript = chat.read(cx).transcript.clone();
            let relays = relays.clone();
            transcript.update(cx, |t, cx| t.set_chief_cards(relays, cx));
        }
    }

    /// The panel on the Chief, from the tray and the "Ask Chief" shortcut. Nothing opens while
    /// the Chief is off.
    pub(crate) fn open_chief_panel(&mut self, cx: &mut Context<Self>) {
        self.open_chief_panel_at(super::Placement::TopRight, cx);
    }

    /// `open_chief_panel` with a place (8.3): from a dock seat or the top right.
    pub(crate) fn open_chief_panel_at(
        &mut self,
        placement: super::Placement,
        cx: &mut Context<Self>,
    ) -> super::DockOpen {
        // A card shown while the panel was closed was not seen: its clock starts again.
        self.peer.queue_shown.clear();
        let opened = self.open_floating_at(CHIEF_ID.into(), placement, cx);
        self.chief_sync_cards(cx);
        opened
    }

    // ---- The rail ----

    /// The Chief's entry in the Monos rail, pinned above a thin divider. `None` while it is off.
    pub(super) fn chief_rail_entry(
        &self,
        original: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chief = self
            .roster
            .chief
            .as_ref()
            .filter(|_| self.chief_enabled())?;
        let open = self.chief_open_count();
        let state = self
            .chief_chat
            .as_ref()
            .map_or("idle", |c| c.read(cx).mono_status());
        let name = chief.label();
        let label = if open == 0 {
            format!("{name}, Chief, Beta, {state}")
        } else {
            format!("{name}, Chief, Beta, {state}, {open} waiting for Send")
        };
        let (mascot, color) = (chief.mascot.clone(), chief.color);
        Some(
            div()
                .flex()
                .flex_col()
                .when(compact, |d| d.items_center().gap(px(6.)))
                .child(
                    div()
                        .id("chief-rail")
                        .debug_selector(|| "chief-rail".into())
                        .role(Role::Button)
                        .aria_label(label)
                        .h(px(32.))
                        .when(original && !compact, |d| d.ml(px(6.)).mr_2())
                        .when(compact, |d| d.w(px(32.)))
                        .px_2()
                        .rounded_md()
                        .relative()
                        .flex()
                        .items_center()
                        .gap_2()
                        .opacity(0.85)
                        .hover(|s| s.bg(content(0.08)).opacity(1.))
                        .child(
                            div()
                                .size(px(16.))
                                .relative()
                                .flex_shrink_0()
                                .child(avatar::avatar(&mascot, color, state, 16., true))
                                .when(open > 0, |d| {
                                    d.child(
                                        div()
                                            .debug_selector(|| "chief-rail-badge".into())
                                            .absolute()
                                            .right(px(-3.))
                                            .top(px(-3.))
                                            .size(px(8.))
                                            .rounded_full()
                                            .bg(accent_color()),
                                    )
                                }),
                        )
                        .when(!compact, |d| {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .child(chief_tags("chief-rail"))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open(CHIEF_ID, window, cx);
                        })),
                )
                .child(
                    div()
                        .h(px(1.))
                        .my_1()
                        .when(!compact, |d| d.mx(px(10.)))
                        .when(compact, |d| d.w(px(20.)))
                        .bg(content(0.1)),
                )
                .into_any_element(),
        )
    }
}

/// The "Chief" tag with the shared Beta badge tight beside it. Use this wherever the Chief's name
/// shows, so the two always travel together.
pub(super) fn chief_tags(place: &'static str) -> gpui::Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(3.))
        .child(chief_tag())
        .child(crate::beta_badge::beta_badge(place))
}

/// The same two pills stacked, for a narrow column such as the floating panel's 56px rail, where
/// side by side they would overflow.
pub(super) fn chief_tags_stacked(place: &'static str) -> gpui::Div {
    div()
        .debug_selector(move || format!("chief-tags-stacked-{place}"))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(chief_tag())
        .child(crate::beta_badge::beta_badge(place))
}

/// The small "Chief" tag that keeps it from looking like one more Mono.
pub(super) fn chief_tag() -> gpui::Div {
    div()
        .debug_selector(|| "chief-tag".into())
        .flex_shrink_0()
        .px(px(5.))
        .h(px(14.))
        .flex()
        .items_center()
        .rounded_sm()
        .bg(content(0.08))
        .text_size(px(9.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(content(0.55))
        .child("Chief")
}
