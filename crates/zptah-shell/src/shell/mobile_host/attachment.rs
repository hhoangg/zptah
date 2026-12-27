//! `conversation.attachment`: a small picture of a file attached to a user message. The rules
//! for the file live in `monocode_core::mobile::attachment`; this finds the message, under the
//! same access as `conversation.read`, and hands its stored list over off the main thread.
use super::*;
use monocode_core::mobile::attachment::{self, Ask};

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
        let list: Task<Result<Option<String>, String>> = if let Some(cursor) = ask.page {
            // An older turn: the rows of the store page its ID names, of this conversation only.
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
            let store = self.store.clone();
            cx.background_executor().spawn(async move {
                let Some(session) = session else {
                    return Ok(None);
                };
                let page = locked(&store)?.load_before(session, cursor, false)?;
                Ok(turns::attachment_list(&page.rows, row))
            })
        } else if let Some(list) =
            self.with_live_snapshot(&target, &request.device, cx, |snapshot| {
                turns::attachment_list(snapshot.rows, row)
            })
        {
            Task::ready(Ok(list))
        } else {
            let load = self.load_saved(&target, &request.device, cx);
            cx.background_executor()
                .spawn(async move { Ok(turns::attachment_list(&load.await?.rows, row)) })
        };
        cx.background_executor()
            .spawn(async move {
                let list = match list.await {
                    Ok(Some(list)) => list,
                    Ok(None) => return request.reply(Err(attachment::missing())),
                    Err(error) => return request.reply(Err(error.into())),
                };
                let _slot = attachment::slot().await;
                // Nobody hears the answer any more: leave the place to the next one.
                if request.is_abandoned() {
                    return;
                }
                request.reply(attachment::render(&list, ask.index, ask.side));
            })
            .detach();
    }
}
