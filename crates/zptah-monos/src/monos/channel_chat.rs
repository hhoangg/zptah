//! A plain chat message of a Threads Mono's main channel (`ThreadSource::Chat`), drawn like a
//! message of the Single Mono chat: the user's bubble on the right and the Mono's answer below
//! it as Markdown. It is not a thread: no source badge, no reply line, no click through, and it
//! always shows its whole text (a chat message is never clamped).
use super::channel_ui::{ChatAct, ChatActFn, Post, hex, status_pill};
use super::*;
use gpui::FontWeight;
use monocode_core::mono::threads::{MonoThread, RootBody, ThreadStatus};
use zptah_base::theme::user_bubble_fill;

/// The widest a user's bubble grows, as in the Single chat.
const BUBBLE_MAX: f32 = 576.;

/// What a chat row says, split from its stored body.
pub(super) struct ChatText {
    pub user: String,
    pub reply: Option<String>,
    pub queued: bool,
}

pub(super) fn chat_text(row: &MonoThread) -> ChatText {
    match row.root_body.as_deref().map(RootBody::parse) {
        Some(body) => ChatText {
            user: if body.text.is_empty() {
                row.root_excerpt.clone()
            } else {
                body.text
            },
            reply: body.reply.filter(|reply| !reply.trim().is_empty()),
            queued: body.queued,
        },
        None => ChatText {
            user: row.root_excerpt.clone(),
            reply: None,
            queued: false,
        },
    }
}

/// The answer as Markdown rows, like the transcript's assistant text.
fn reply_body(id: &str, text: &str) -> gpui::Div {
    let mut body = div()
        .debug_selector({
            let id = id.to_owned();
            move || format!("chat-reply-{id}")
        })
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .text_size(px(14.))
        .line_height(px(21.));
    for (ix, mut row) in crate::markdown_model::parse_full(text)
        .blocks
        .iter()
        .flat_map(|b| crate::markdown::rows(&b.block))
        .enumerate()
    {
        crate::markdown::resolve_file_links(&mut row, "");
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .child(crate::markdown::body(
                    &row,
                    format!("chat-reply-{id}-{ix}").into(),
                    crate::markdown::Tone::Normal,
                    None,
                    std::time::Instant::now(),
                )),
        );
    }
    body
}

fn user_bubble(id: &str, text: String) -> gpui::Div {
    div().w_full().flex().justify_end().child(
        div()
            .debug_selector({
                let id = id.to_owned();
                move || format!("chat-user-{id}")
            })
            .max_w(px(BUBBLE_MAX))
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(px(12.))
            .bg(user_bubble_fill())
            .text_size(px(14.))
            .line_height(px(20.))
            .child(text),
    )
}

fn muted_note(selector: &'static str, text: &'static str) -> gpui::Div {
    div()
        .debug_selector(move || selector.into())
        .flex()
        .justify_end()
        .text_size(px(12.))
        .text_color(content(0.5))
        .child(text)
}

/// A small text button under a chat message.
fn action_button(
    selector: &'static str,
    label: &'static str,
    act: Option<ChatActFn>,
    what: ChatAct,
    chat: String,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("{selector}-{chat}")))
        .debug_selector(move || selector.into())
        .px(px(8.))
        .py(px(2.))
        .rounded(px(5.))
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(content(0.7))
        .bg(content(0.08))
        .hover(|s| s.bg(content(0.16)))
        .child(label)
        .when_some(act, move |d, act| {
            d.on_click(move |_, window, cx| act(what, &chat, window, cx))
        })
}

/// The message pair of one chat row. Its states: queued behind another turn (a muted note under
/// the bubble), working (a pulsing dot until the answer arrives), answered, and a status pill for
/// every status that needs the user's eye (Failed, Needs input, Limit).
pub(super) fn chat_element(post: &Post) -> gpui::Div {
    let row = post.row;
    let text = chat_text(row);
    let working = row.status == ThreadStatus::Running && text.reply.is_none();
    let show_pill = matches!(
        row.status,
        ThreadStatus::Failed | ThreadStatus::NeedsInput | ThreadStatus::Limit
    );
    let reply_ready = text.reply.is_some();
    // A page that gives a post no way to act (`Post::act` is `None`, as the thread page does)
    // draws no buttons: a button that does nothing is worse than none.
    let can_act = post.act.is_some();
    let retryable = can_act && matches!(row.status, ThreadStatus::Failed | ThreadStatus::Limit);
    let queued = text.queued;
    let failed_without_reply = row.status == ThreadStatus::Failed && !reply_ready;
    let id = row.id.clone();
    let selector = format!("channel-post-{id}");
    let mut column = div()
        .debug_selector(move || selector.clone())
        .px(px(14.))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(user_bubble(&id, text.user));
    if queued {
        column = column.child(muted_note(
            "chat-queued",
            "Replying to your previous message first",
        ));
    }
    if working {
        column = column.child(
            div()
                .debug_selector(|| "chat-working".into())
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(content(0.55))
                .child(super::workflows_ui::view::running_dot(
                    SharedString::from(format!("chat-working-{id}")),
                    post.color,
                    8.,
                ))
                .child("Working"),
        );
    }
    if reply_ready || show_pill {
        column = column.child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(22.))
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .bg(hex(0x2f3a33))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(avatar::avatar(post.mascot, post.color, "idle", 18., true)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .when_some(text.reply, |d, reply| d.child(reply_body(&id, &reply)))
                        .when(failed_without_reply, |d| {
                            d.child(
                                div()
                                    .debug_selector(|| "chat-failed".into())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hex(0xff8a8a))
                                    .child("This message could not be answered"),
                            )
                        })
                        .when(show_pill, |d| {
                            d.child(div().flex().child(status_pill(row.status)))
                        })
                        // A failed or limited message can be sent again or given up on. What a
                        // question needs is the main session itself, where it is answered.
                        .when(retryable, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(px(6.))
                                    .child(action_button(
                                        "chat-retry",
                                        "Retry",
                                        post.act.clone(),
                                        ChatAct::Retry,
                                        id.clone(),
                                    ))
                                    .child(action_button(
                                        "chat-dismiss",
                                        "Dismiss",
                                        post.act.clone(),
                                        ChatAct::Dismiss,
                                        id.clone(),
                                    )),
                            )
                        })
                        .when(can_act && row.status == ThreadStatus::NeedsInput, |d| {
                            d.child(div().flex().child(action_button(
                                "chat-open-session",
                                "Open to answer",
                                post.act.clone(),
                                ChatAct::OpenSession,
                                id.clone(),
                            )))
                        }),
                ),
        );
    }
    column
}
