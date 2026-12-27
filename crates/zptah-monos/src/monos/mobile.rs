//! A Mono's details as the phone shows them (`mono.profile`): the Overview
//! tab's numbers without its drawing, its habits and documents. And the look
//! the phone edits (`mono.update`), saved as the desktop's own editor does,
//! and its soul and memory as Markdown (`mono.file`, `mono.saveFile`).
use super::dashboard::{Day, local_day, streak};
use super::*;
use crate::monos::MonoSession;
use crate::visuals::calendar::levels;
use chrono::{DateTime, Local};
use monocode_core::mobile::policy::Code;
use monocode_core::mono::browser;
use monocode_core::mono::files;
use monocode_core::mono::heartbeat;
use monocode_core::mono::provider_files::{self, MonoProviderFiles};
use monocode_core::project_appearance::MASCOTS;
use monocode_core::time::{now_ms, relative};
use serde_json::{Value, json};

/// The largest emoji file `mono.emoji` sends (`MAX_MONO_EMOJI_BYTES` of the web protocol).
pub(crate) const MAX_MONO_EMOJI_BYTES: u64 = 4 * 1024 * 1024;

/// `resetFiles` as the web's reset dialog reads it.
pub(crate) fn reset_files_json(files: &MonoProviderFiles) -> Value {
    let mut value = json!({ "label": files.label, "supported": files.supported });
    if let Some(note) = &files.note {
        value["note"] = json!(note);
    }
    value
}

impl Monos {
    /// The Overview as data, read from what the desktop already holds: the
    /// contributions as last loaded (a first look starts them loading), the
    /// Mono's sessions among `views`, and its habits, read from disk for a
    /// Mono that isn't the one open here.
    pub fn mobile_profile(
        &mut self,
        id: &str,
        views: &[MonoSession],
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let mono = self
            .roster
            .get(id)
            .cloned()
            .ok_or("Mono is no longer available")?;
        let now = now_ms();
        let today = Local::now().date_naive();
        let mine: Vec<&MonoSession> = views
            .iter()
            .filter(|v| mono.launches.iter().any(|l| l.session_id == v.id))
            .collect();
        let state = self
            .chats
            .get(&mono.id)
            .map(|chat| chat.read(cx).mono_status().to_string())
            .unwrap_or_else(|| "idle".into());
        let busy: Vec<_> = mine.iter().filter(|v| v.busy).collect();
        let state = match state.as_str() {
            "idle" if !busy.is_empty() => "working",
            s => s,
        }
        .to_string();
        let needs_you = self
            .chats
            .get(&mono.id)
            .and_then(|chat| chat.read(cx).mono_needs_you());
        let out_of_usage = needs_you
            .as_ref()
            .filter(|why| why["reason"] == "usageLimit");
        // The dashboard's live line, word for word, except for a usage limit, which waits
        // for no input.
        let status = match (state.as_str(), busy.first()) {
            _ if out_of_usage.is_some_and(|why| why["resumeAtReset"] == true) => {
                "Out of usage, goes on at the reset".to_string()
            }
            _ if out_of_usage.is_some() => "Out of usage".to_string(),
            ("needs-you", _) => "Waiting for your input".to_string(),
            (_, Some(v)) if busy.len() > 1 => {
                format!("Working on {} +{} more", v.title, busy.len() - 1)
            }
            (_, Some(v)) => format!("Working on {}", v.title),
            ("working", None) => "Thinking…".to_string(),
            _ => match mine.iter().map(|v| v.updated_at).max().filter(|t| *t > 0) {
                Some(at) => format!("Idle · last active {} ago", relative(at, now)),
                None => "Idle".to_string(),
            },
        };

        let (days, merged_today) = self.contributions_for(&mono, today, cx);
        let today_stats = days.last().copied();
        let habits: Vec<Habit> = if self.active.as_deref() == Some(id) {
            self.habits.clone()
        } else {
            habits::load(&self.root, id).unwrap_or_default()
        };
        let ran_today: usize = habits
            .iter()
            .map(|h| {
                h.runs
                    .iter()
                    .filter(|r| local_day(r.at) == Some(today))
                    .count()
            })
            .sum();
        let still_today = habits
            .iter()
            .filter(|h| h.enabled && h.next_run_at > now && local_day(h.next_run_at) == Some(today))
            .count();
        let mut upcoming: Vec<_> = habits
            .iter()
            .filter(|h| h.enabled || self.habit_running_since(h).is_some())
            .map(|h| (self.habit_running_since(h), h))
            .collect();
        upcoming.sort_by_key(|(running, h)| (running.is_none(), h.next_run_at));
        let when = |running: Option<u64>, habit: &Habit| match running {
            Some(since) => format!("Running · {}", relative(since, now)),
            None => {
                let day = DateTime::from_timestamp_millis(habit.next_run_at as i64)
                    .map(|t| {
                        let format = if local_day(habit.next_run_at) == Some(today) {
                            "%H:%M"
                        } else {
                            "%a"
                        };
                        t.with_timezone(&Local).format(format).to_string()
                    })
                    .unwrap_or_default();
                match relative(now, habit.next_run_at.max(now)) {
                    soon if soon == "now" => format!("{day} · soon"),
                    later => format!("{day} · in {later}"),
                }
            }
        };
        let mut documents = mono.documents.clone();
        documents.sort_by_key(|d| std::cmp::Reverse(d.updated_at.max(d.created_at)));
        // Read only: the setting and the latest audit rows, as `browser::status` filters them.
        let audit = self
            .browser_store()
            .map(|store| store.recent(id, browser::status::MAX_ACTIVITY))
            .unwrap_or_default();

        let mut profile = json!({
            "status": status,
            "state": state,
            "contributions": {
                "total": days.iter().map(Day::count).sum::<u32>(),
                "streak": streak(&days),
                // Day by day from a Sunday, 0 to 4, as the graph's columns.
                "levels": levels(&days),
            },
            "today": {
                "merged": merged_today,
                "additions": today_stats.map_or(0, |d| d.additions),
                "deletions": today_stats.map_or(0, |d| d.deletions),
                "sessions": mine.iter().filter(|v| local_day(v.updated_at) == Some(today)).count(),
                "habitsRan": ran_today,
                "habitsTotal": ran_today + still_today,
            },
            "upNext": upcoming.iter().take(3).map(|(running, h)| json!({
                "id": h.id,
                "name": h.name,
                "schedule": h.schedule.label(),
                "when": when(*running, h),
                "running": running.is_some(),
            })).collect::<Vec<_>>(),
            // Each habit whole for its page, its latest runs first.
            "habits": habits.iter().map(|h| json!({
                "id": h.id,
                "name": h.name,
                "instructions": h.instructions,
                "schedule": h.schedule.label(),
                "enabled": h.enabled,
                "when": when(self.habit_running_since(h), h),
                "running": self.habit_running_since(h).is_some(),
                "lastRunAt": h.last_run_at,
                "lastOutcome": h.last_outcome,
                "lastError": h.last_error,
                "runs": h.runs.iter().rev().take(10).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "documents": documents.iter().map(|d| json!({
                "id": d.id,
                "title": d.title,
                "kind": d.kind,
                "summary": d.summary,
                "updatedAt": d.updated_at.max(d.created_at),
            })).collect::<Vec<_>>(),
            "heartbeatMinutes": mono.heartbeat_minutes,
            "heartbeatIntervals": heartbeat::INTERVALS,
            "acceptPeerMessages": mono.accept_peer_messages,
            // The two rules every Mono keeps (#316), shown read only.
            "hardRules": mono::autonomy::HARD_RULES.iter().map(|r| json!({"id": r.id, "title": r.title, "enforced": r.enforced})).collect::<Vec<_>>(),
            "nightlyCheck": mono::playbook::nightly_on(&habits),
            "quickActions": mono::quick_actions::to_remote(&mono.quick_actions),
            "browser": browser::status::remote_status(mono.browser.as_ref(), &audit),
            "colors": monocode_core::mono::COLORS_MONO.iter().map(|c| format!("#{c:06x}")).collect::<Vec<_>>(),
            "mascots": MASCOTS,
        });
        if let Some(why) = needs_you {
            profile["needsYou"] = why;
        }
        Ok(profile)
    }

    /// A Mono's label as a notice names it, or `None` when it is gone.
    pub fn mono_label(&self, id: &str) -> Option<String> {
        self.roster.get(id).map(|mono| mono.label())
    }

    /// What the reset dialog would offer to delete (`resetFiles` of
    /// `mono.profile`), read off the main thread. `None` when the Mono has no
    /// saved conversation or the read failed.
    pub fn mobile_reset_files(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<Value>> {
        let session = self.roster.get(id).and_then(|mono| mono.session_id);
        let store = self.store.clone();
        cx.background_executor().spawn(async move {
            let db = locked(&store).ok()?;
            let files = provider_files::read_reset(&db, session?).ok()?.files?;
            Some(reset_files_json(&files))
        })
    }

    /// The emoji library and settings of a Mono as phones and the web need them to resolve
    /// the pictures of its replies. `None` when the Mono is gone, its switch is off, or the
    /// shared library is not loaded yet.
    pub fn mobile_emoji_source(
        &self,
        id: &str,
        cx: &App,
    ) -> Option<crate::transcript::emoji::MonoEmoji> {
        // The Chief ("chief" is its conversation id too) keeps the same setting on `Chief`.
        let (settings, session) = if id == super::chief_ui::CHIEF_ID {
            let chief = self.roster.chief.as_ref()?;
            (&chief.emoji, chief.session_id?)
        } else {
            let mono = self.roster.get(id)?;
            (&mono.emoji, mono.session_id?)
        };
        let store = self.emoji_store.read(cx);
        if !settings.enabled || !store.loaded() {
            return None;
        }
        let mut source = crate::transcript::emoji::MonoEmoji::new(
            store.library().clone(),
            store.dir().to_path_buf(),
            settings.packs.clone(),
        )
        .with_exists_cache(self.emoji_exists.clone());
        source.session = session.to_string();
        Some(source)
    }

    /// `mono.emoji`: one picture of a pack this Mono selected, by content hash, for the web
    /// to draw. The path comes only from the library, never from the request. The file is
    /// read off the main thread.
    pub fn mobile_emoji_file(
        &self,
        id: &str,
        hash: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, Code>> {
        use base64::Engine as _;
        use monocode_core::mono::emoji::{image_path, import::sniff, resolve::find_by_hash};
        use std::io::Read as _;
        let found = self
            .mobile_emoji_source(id, cx)
            .and_then(|source| {
                let (pack, emoji) = find_by_hash(&source.library, &source.packs, hash)?;
                Some((image_path(&source.dir, pack, emoji), emoji.hash.clone()))
            })
            .ok_or(Code::NotFound);
        cx.background_executor().spawn(async move {
            let (path, hash) = found?;
            let file = std::fs::File::open(&path).map_err(|_| Code::NotFound)?;
            let mut bytes = Vec::new();
            file.take(MAX_MONO_EMOJI_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Code::NotFound)?;
            if bytes.len() as u64 > MAX_MONO_EMOJI_BYTES {
                return Err(Code::TooLarge);
            }
            let format = sniff(&bytes).ok_or(Code::NotFound)?;
            Ok(json!({
                "hash": hash,
                "mime": format.mime(),
                "encoding": "base64",
                "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
            }))
        })
    }

    /// A new Mono from the phone's drawer, with the roster's next mascot and
    /// colour and no projects yet, its chat ready to talk to.
    pub fn mobile_create(&mut self, cx: &mut Context<Self>) -> Result<Value, String> {
        let id = self.roster.create(Vec::new()).id.clone();
        self.save(cx);
        self.ensure_chat(&id, cx);
        cx.notify();
        Ok(json!({ "monoId": id }))
    }

    /// The phone's or web's Reset conversation, confirmed there. It runs the
    /// desktop's own reset. `delete_files` is `Some(false)` when the caller
    /// asked to keep the provider files; otherwise the dialog's default
    /// applies (delete exactly when the provider supports it).
    pub fn mobile_reset(
        &mut self,
        id: &str,
        delete_files: Option<bool>,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, String>> {
        if self.roster.get(id).is_none() {
            return gpui::Task::ready(Err("Mono is no longer available".into()));
        }
        if self.resetting(id) {
            return gpui::Task::ready(Err("This Mono is already being reset".into()));
        }
        // The dialog's file choice would be stale; it was not confirmed.
        if self.reset.as_ref().is_some_and(|d| d.mono == id) {
            self.reset = None;
        }
        self.phone_resets.insert(id.to_string());
        let delete_files = (delete_files == Some(false)).then_some(false);
        let reset = self.run_reset(
            id.to_string(),
            delete_files,
            None,
            super::reset::ResetSource::Phone,
            cx,
        );
        cx.spawn(async move |_, _| reset.await.map(|()| Value::Null))
    }
    /// Delete Mono from a paired device, confirmed there with a passkey (the host checks it). It is
    /// the desktop's own delete, with the same refusal while a reset runs. The Mono leaves the list
    /// at once; the task ends when the list is on disk, or with why it is not (the Mono is back
    /// then).
    pub fn mobile_delete(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, String>> {
        if self.roster.get(id).is_none() {
            return gpui::Task::ready(Err("Mono is no longer available".into()));
        }
        if self.resetting(id) {
            return gpui::Task::ready(Err(
                "This Mono is being reset. Try again in a moment.".into()
            ));
        }
        // `remove_mono` also closes an idle reset dialog for it.
        let written = self.remove_mono(id, cx);
        cx.notify();
        cx.spawn(async move |_, _| match written.recv().await {
            Ok(Ok(())) => Ok(Value::Null),
            Ok(Err(error)) => {
                eprintln!("Could not save the list without a deleted Mono: {error}");
                Err("The Mono was not deleted: zptah could not save the change on the computer. Try again.".into())
            }
            // The app is closing: nothing says whether the write went through.
            Err(_) => Err("zptah closed before the delete was saved. Check whether the Mono is still there.".into()),
        })
    }

    /// The name, mascot and colour from the phone, kept as the desktop's
    /// editor keeps them: a name of at most 40 characters (empty falls back
    /// to the mascot's), a known mascot, a colour as `#rrggbb`. Also the
    /// heartbeat (off or one of the desktop's intervals) and whether other
    /// Monos may message it; their values are checked before anything is
    /// written, and they are written last.
    pub fn mobile_update(
        &mut self,
        id: &str,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        const INVALID: &str = "Invalid mobile parameters";
        let heartbeat = match params.get("heartbeatMinutes") {
            Some(value) => Some(heartbeat::remote_minutes(value).ok_or(INVALID)?),
            None => None,
        };
        let peer_messages = match params.get("acceptPeerMessages") {
            Some(value) => Some(value.as_bool().ok_or(INVALID)?),
            None => None,
        };
        if let Some(account) = params["subsessions"]["account"].as_str() {
            // An account belongs to one provider: the harness named with it, else the Mono's
            // own (from its open chat, else its saved conversation). One of another provider (a
            // Codex account for Claude sessions) would start every sub-session on credentials
            // its CLI cannot use. When the Mono's provider cannot be read at all (no chat and
            // no saved conversation), only the account's existence is checked. Without the
            // accounts center (nothing loaded) no account can be named.
            let provider = match params["subsessions"]["harness"].as_str() {
                Some(harness) => Some(Kind::parse(harness).ok_or("Unknown provider")?),
                None => self
                    .known_provider_of(id, None, cx)
                    .map(|provider| Kind::from_id(&provider)),
            };
            // Every provider's list starts with its own "default" row, so an id can belong to
            // several providers: look in the target provider's list first.
            let owner = crate::accounts::get(cx).and_then(|center| {
                let book = &center.read(cx).book;
                match provider {
                    Some(kind) if book.list(kind).iter().any(|a| a.id == account) => Some(kind),
                    _ => Kind::ALL
                        .iter()
                        .copied()
                        .find(|kind| book.list(*kind).iter().any(|a| a.id == account)),
                }
            });
            match (owner, provider) {
                (None, _) => return Err("Unknown account".into()),
                (Some(owner), Some(kind)) if owner != kind => {
                    return Err(format!(
                        "That is a {} account; choose a {} account",
                        owner.label(),
                        kind.label()
                    ));
                }
                _ => {}
            }
        }
        let mono = self
            .roster
            .get_mut(id)
            .ok_or("Mono is no longer available")?;
        if let Some(name) = params["name"].as_str() {
            mono.name = name.trim().chars().take(40).collect();
        }
        if let Some(mascot) = params["mascot"].as_str() {
            if !MASCOTS.contains(&mascot) {
                return Err("Unknown mascot".into());
            }
            mono.mascot = mascot.into();
        }
        if let Some(color) = params["color"].as_str() {
            mono.color = u32::from_str_radix(color.trim_start_matches('#'), 16)
                .ok()
                .filter(|c| *c <= 0xffffff)
                .ok_or("Unknown colour")?;
        }
        // The model and effort for sessions it starts; null inherits its own.
        if let Some(value) = params.get("subsessions") {
            mono.subsessions = if value.is_null() {
                None
            } else {
                let mut next: monocode_core::mono::Subsessions =
                    serde_json::from_value(value.clone()).map_err(|_| "Unknown model")?;
                let kind = match next.harness.as_deref() {
                    Some(harness) => Some(Kind::parse(harness).ok_or("Unknown provider")?),
                    None => None,
                };
                // Kept as the desktop's own picker keeps it, without the
                // provider the phone's catalog names it with.
                if let (Some(kind), Some(model)) = (kind, next.model.take()) {
                    next.model = monocode_core::store::native_model(&model, kind.id());
                }
                if [&next.model, &next.effort]
                    .iter()
                    .any(|v| v.as_ref().is_some_and(|v| v.len() > 256))
                {
                    return Err("Unknown model".into());
                }
                next.normalized()
            };
        }
        // Projects as the desktop's settings add and remove them.
        // A project already there is not added again (a web retry after a partial save resends it).
        if let Some(path) = params["addPath"].as_str()
            && !mono.works_on(path)
        {
            mono.projects.push(path.into());
        }
        if let Some(paths) = params["removePaths"].as_array() {
            mono.projects
                .retain(|p| !paths.iter().any(|r| r.as_str() == Some(p.as_str())));
        }
        // Last, so an update refused above (a mascot, a colour, a model) leaves them as they were.
        if let Some(minutes) = heartbeat {
            mono.set_heartbeat_minutes(minutes);
        }
        if let Some(on) = peer_messages {
            mono.accept_peer_messages = on;
        }
        mono.normalize();
        self.configure_chat(id, cx);
        self.save(cx);
        cx.notify();
        Ok(Value::Null)
    }

    /// `mono.board` (read) and `mono.boardUpdate` (the user's change to one item: done,
    /// reopen, delete, priority or a note for the Mono), off the UI thread. The device acts as
    /// the user, through the same rules as the desktop's Mono tasks tab.
    pub fn mobile_board(
        &mut self,
        id: &str,
        update: bool,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, String>> {
        if self.roster.get(id).is_none() {
            return gpui::Task::ready(Err("Mono is no longer available".into()));
        }
        let change = if update {
            let Some(map) = params.as_object() else {
                return gpui::Task::ready(Err("Invalid parameters".into()));
            };
            let item = map.get("id").and_then(Value::as_str).unwrap_or_default();
            if item.is_empty() || item.len() > 64 {
                return gpui::Task::ready(Err("id must be a board item id".into()));
            }
            match mono::board::UserAction::from_input(map) {
                Ok(action) => Some((item.to_owned(), action)),
                Err(error) => return gpui::Task::ready(Err(error)),
            }
        } else {
            None
        };
        let store = self.store.clone();
        let target = id.to_owned();
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store)?;
            if let Some((item, action)) = change {
                mono::board::user_action(&db, &target, &item, action, now_ms())?;
            }
            mono::board::user_view(&db, &target, now_ms())
        });
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            if update && result.is_ok() {
                let _ = this.update(cx, |this, cx| {
                    this.board_changed(&id, cx);
                    cx.notify();
                });
            }
            result
        })
    }

    /// `mono.runAction {monoId, actionId}`: sends one of the Mono's actions to its chat.
    pub fn mobile_run_action(
        &mut self,
        id: &str,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let action = params
            .get("actionId")
            .and_then(Value::as_str)
            .filter(|a| !a.is_empty() && a.len() <= 64)
            .ok_or("actionId must be one of the Mono's actions")?;
        let message = self.run_quick_action(id, action, cx)?;
        Ok(json!({ "queued": true, "messageId": message }))
    }

    /// `mono.actionLog`: the Mono's audit trail, newest first, filtered by `{class?, outcome?,
    /// before?, limit?}`, read off the UI thread. Nothing can change a row from here.
    pub fn mobile_action_log(
        &mut self,
        id: &str,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, String>> {
        if self.roster.get(id).is_none() {
            return gpui::Task::ready(Err("Mono is no longer available".into()));
        }
        let filter = match mono::action_log::Filter::from_params(params) {
            Ok(filter) => filter,
            Err(error) => return gpui::Task::ready(Err(error)),
        };
        let store = self.store.clone();
        let target = id.to_owned();
        cx.background_executor().spawn(async move {
            let entries = locked(&store)?.mono_actions(&target, &filter)?;
            Ok(mono::action_log::page_json(&entries, filter.limit))
        })
    }

    /// The soul or memory whole, as the phone's editor opens it, or saved over
    /// the text it opened: a save whose `expectedHash` no longer matches is
    /// refused, so the phone never overwrites what the Mono wrote meanwhile.
    pub fn mobile_file(
        &mut self,
        id: &str,
        params: &Value,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<Value, String>> {
        let path = match params["file"].as_str() {
            Some("soul") => "SOUL.md",
            Some("memory") => "MEMORY.md",
            Some("playbook") => files::PLAYBOOK_FILE,
            _ => return gpui::Task::ready(Err("Unknown file".into())),
        };
        if self.roster.get(id).is_none() {
            return gpui::Task::ready(Err("Mono is no longer available".into()));
        }
        let root = self.root.clone();
        let target = id.to_owned();
        let save = params["text"].as_str().map(|text| {
            (
                text.to_owned(),
                params["expectedHash"].as_str().map(str::to_owned),
            )
        });
        let saving = save.is_some();
        let work = cx.background_executor().spawn(async move {
            match save {
                Some((text, expected)) => {
                    match files::save(&root, &target, None, path, &text, expected.as_deref()) {
                        Ok(hash) => Ok(json!({ "hash": hash })),
                        Err(e) if e == files::CONFLICT => Err(
                            "It changed on the desktop while you were editing. Reopen it to see the latest."
                                .into(),
                        ),
                        Err(e) => Err(e),
                    }
                }
                None => files::read(&root, &target, None, path).map(|file| {
                    json!({ "text": file.text.unwrap_or_default(), "hash": file.hash })
                }),
            }
        });
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            // The desktop's open editor and the next turn read the new text.
            if saving && result.is_ok() {
                let _ = this.update(cx, |this, cx| {
                    this.reload_files(&id, cx);
                    cx.notify();
                });
            }
            result
        })
    }
}
