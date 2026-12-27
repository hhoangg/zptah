//! `conversation.attachment`: a small picture of a file attached to a user message. The rules
//! for the file live in `monocode_core::mobile::attachment`; this finds the message, under the
//! same access as `conversation.read`, and hands its stored list over off the main thread.
use super::*;
use monocode_core::mobile::attachment::{self, Ask};
use monocode_core::{files::path_key, today::attachments::tasks_behind};
use std::collections::HashSet;

impl Shell {
    pub(super) fn mobile_attachment(&mut self, request: Request, cx: &mut Context<Self>) {
        let conversation = string(&request.params, "conversationId").unwrap_or_default();
        let target = match self.mobile_target(&conversation, &request.device, cx) {
            Ok(target) => target,
            Err(error) => return request.reply(Err(error)),
        };
        let ask = match Ask::parse(&request.params) {
            Ok(ask) => ask,
            Err(error) => return request.reply(Err(error)),
        };
        let row = ask.row;
        let sent = move |rows: &[Row]| {
            let list = turns::attachment_list(rows, row)?;
            Some((list, turns::message_text(rows, row)))
        };
        // An open chat answers from memory. Everything else is read from the store, below.
        let live = if ask.page.is_some() {
            None
        } else {
            self.with_live_snapshot(&target, &request.device, cx, |snapshot| sent(snapshot.rows))
        };
        let session = match &target {
            Target::Session(id) => Some(*id),
            Target::Mono(id) => self
                .monos
                .as_ref()
                .and_then(|monos| monos.read(cx).roster.get(id)?.session_id),
            Target::Chief => self
                .monos
                .as_ref()
                .and_then(|monos| monos.read(cx).chief_session()),
        };
        let selected = self.selected_projects(&request.device, cx);
        let store = self.store.clone();
        cx.background_executor()
            .spawn(async move {
                // Before the history is read, so that no more than two are in memory at a time.
                let _slot = attachment::slot().await;
                // Nobody hears the answer any more: leave the place to the next one.
                if request.is_abandoned() {
                    return;
                }
                let answer = || -> Result<Value, Failure> {
                    let found = match (live, session) {
                        (Some(found), _) => found,
                        (None, None) => None,
                        (None, Some(session)) => {
                            let store = locked(&store)?;
                            let rows = match ask.page {
                                // An older turn: the rows of the store page its ID names, of
                                // this conversation only.
                                Some(cursor) => store.load_before(session, cursor, false)?.rows,
                                None => store.load(session)?.rows,
                            };
                            sent(&rows)
                        }
                    };
                    let (list, text) = found.ok_or_else(attachment::missing)?;
                    if let Some(selected) = &selected
                        && let Some(path) = attachment::stored_path(&list, ask.index)
                    {
                        may_see_note_picture(&store, &path, &text, selected)?;
                    }
                    attachment::render(&list, ask.index, ask.side)
                };
                let answer = answer();
                request.reply(answer);
            })
            .detach();
    }

    /// The projects a narrowed device selected, as path keys. `None`: no narrowing.
    fn selected_projects(&self, device: &DeviceContext, cx: &App) -> Option<HashSet<String>> {
        device.projects.as_ref()?;
        Some(
            self.mobile_projects(cx)
                .iter()
                .filter(|path| in_selection(&device.projects, &project_id(path)))
                .map(|path| path_key(path))
                .collect(),
        )
    }
}

/// `conversation.read` shows a mention of a Today task as the words that were typed, never the
/// task or its notes. A picture out of such a note goes to a narrowed device only when the task is
/// in a project it selected; as with sessions, a task without a project is not.
fn may_see_note_picture(
    store: &Arc<Mutex<monocode_core::store::Store>>,
    path: &Path,
    text: &str,
    selected: &HashSet<String>,
) -> Result<(), Failure> {
    for task in tasks_behind(path, text) {
        let project = locked(store)?.today_task(&task)?.and_then(|t| t.project);
        if !project.is_some_and(|project| selected.contains(&path_key(&project))) {
            return Err(not_selected());
        }
    }
    Ok(())
}
