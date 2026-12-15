//! Settings > Playbook: the process the Mono owns (`PLAYBOOK.md`, `mono::playbook`), which only
//! the user writes, and the opt-in nightly check that reviews the Mono's work against it.
use super::panels::{card, switch_setting, switch_track};
use super::*;
use monocode_core::mono::{files, playbook};

impl Monos {
    /// Turns the Mono's nightly check on or off (its habit), off the UI thread.
    pub fn set_nightly_check(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let target = id.to_owned();
        self.habit_file_work(
            id.to_owned(),
            move || {
                playbook::set_nightly(&root, &target, on, monocode_core::time::now_ms()).map(|_| ())
            },
            cx,
        );
    }

    pub(super) fn playbook_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let on = playbook::nightly_on(&self.habits);
        let id = mono.id.clone();
        let toggle = switch_track("mono-nightly-check", "Nightly check", on)
            .debug_selector(|| "mono-nightly-check".into())
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.set_nightly_check(&id, !on, cx)));
        let nightly = card()
            .child(switch_setting(
                "Nightly check",
                "Off by default. Each night at 02:00 the Mono reviews its board, PRs, sessions and token use against this playbook and reports only what needs you. The run starts with read-only access and without the Mono's browser, and without your own MCP servers, so it cannot change anything. It runs only when the Mono's chat uses Claude or Codex; on any other agent it refuses to start. A check that needs a command that writes, or a login, is reported as \"could not check\". Change the time in Habits.",
                false,
                toggle.into_any_element(),
            ))
            .into_any_element();
        let editor = if let Some(files) = self.files.clone() {
            let editor = self.file_editor(
                files::PLAYBOOK_FILE,
                files.playbook,
                files.playbook_hash,
                cx,
            );
            editor.update(cx, |v, cx| v.set_placeholder(playbook::TEMPLATE, cx));
            let focus = editor.focus_handle(cx);
            div()
                .id("mono-playbook-editor")
                .debug_selector(|| "mono-playbook-editor".into())
                .flex_1()
                .min_h(px(240.))
                .overflow_y_scroll()
                .px_3()
                .py_3()
                .rounded_md()
                .border_1()
                .border_color(content(0.08))
                .font_family(crate::fonts::mono())
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(content(0.85))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
                .child(editor)
                .into_any_element()
        } else {
            div()
                .p_6()
                .text_center()
                .text_size(px(12.))
                .text_color(content(0.45))
                .child("Loading…")
                .into_any_element()
        };
        div()
            .id("mono-playbook-page")
            .debug_selector(|| "mono-playbook-page".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(Self::settings_page_header("Playbook"))
            .child(
                div()
                    .id("mono-playbook-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(content(0.55))
                            .child(format!(
                                "The process {} owns, in your words: what it watches, the steps, what done means, where to look and when to ask you. It reads this in every turn and has no app action that changes it; it proposes changes in the chat. Saved when you leave the editor.",
                                mono.label()
                            )),
                    )
                    .child(div().flex_shrink_0().child(nightly))
                    .child(editor),
            )
            .into_any_element()
    }
}
