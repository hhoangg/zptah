//! Select the rendered text of a transcript; the selection state lives in `markdown::selection`.
use super::*;
use crate::markdown::selection::{MENU_DELAY, menu_anchor};
pub(crate) use crate::markdown::selection::{Selection, TextSelection};
use gpui::{AnyElement, MouseButton};
use std::rc::Rc;
impl TranscriptView {
    pub(super) fn selection_turn(&self) -> Option<usize> {
        let state = self.selection.0.borrow();
        state.menu?;
        self.messages
            .iter()
            .find(|m| m.start == state.response)
            .map(|m| m.turn)
    }
    pub(super) fn text_selection(
        &self,
        row: (usize, usize),
        response: usize,
        quote: bool,
        cx: &Context<Self>,
    ) -> Option<TextSelection> {
        let view = cx.weak_entity();
        Some(TextSelection {
            state: self.selection.clone(),
            pressed: Rc::new(move |window, cx| {
                let _ = view.update(cx, |view, cx| {
                    if let Some(focus) = &view.selection_focus {
                        window.focus(focus, cx)
                    }
                    cx.notify();
                });
            }),
            row,
            response,
            offset: 0,
            // A document has no chat or note to add the selection to; its
            // menu offers Copy only.
            quote: quote && !self.document,
            row_text: None,
            cursor: gpui::CursorStyle::IBeam,
        })
    }
    pub(super) fn move_selection(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.selection.pending();
        let pressed = event.pressed_button == Some(MouseButton::Left);
        let changed = self.selection.drag_to(event.position, pressed);
        // A margin press became a selection: take focus so Copy and Escape
        // reach this view, as a press on a text run does.
        if pending
            && !self.selection.pending()
            && self.selection.dragging()
            && let Some(focus) = &self.selection_focus
        {
            window.focus(focus, cx)
        }
        if changed {
            cx.notify()
        }
    }
    pub(super) fn finish_selection(
        &mut self,
        event: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut state = self.selection.0.borrow_mut();
        if state.drag.take().is_none() {
            return;
        }
        state.menu = None;
        let (anchor, head) = (state.anchor, state.head);
        drop(state);
        cx.notify();
        if anchor == head {
            return;
        }
        // Wait out a quick select-and-go before offering the menu, and drop
        // it if the selection moved on in the meantime.
        let fallback = event.position;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MENU_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                let mut state = this.selection.0.borrow_mut();
                if state.drag.is_some() || state.anchor != anchor || state.head != head {
                    return;
                }
                state.menu = Some(menu_anchor(&state).unwrap_or(fallback));
                drop(state);
                cx.notify();
            });
        })
        .detach();
    }
    fn selectable_rows(&self) -> impl Iterator<Item = ((usize, usize), usize, String)> + '_ {
        self.rows.iter().filter_map(|row| {
            let text = match &row.body {
                Body::Markdown(md) => crate::markdown::selection_text(md),
                Body::Plain(text) => text.to_string(),
                Body::Interjection(note) => note.text.clone(),
                _ => return None,
            };
            Some((row.key, self.messages[row.message].start, text))
        })
    }
    /// "Add to chat": the chat that owns this transcript puts the text in its own composer.
    /// One request for every chat kind (session, Mono, Chief, floating panel), so no owner
    /// has to subscribe to a kind-specific event for the click to land.
    pub(super) fn quote_selection(&mut self, text: String, cx: &mut Context<Self>) {
        cx.emit(ResponseRequest::QuoteSelection { text });
        self.selection.clear();
        cx.notify();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn quote_selection_for_test(&mut self, text: &str, cx: &mut Context<Self>) {
        self.quote_selection(text.to_owned(), cx)
    }
    pub(super) fn selected_text(&self) -> Option<String> {
        self.selection.text_of(self.selectable_rows())
    }
    /// Select All in a document view selects the whole document. A chat
    /// keeps it unhandled: its selection never crosses responses.
    pub(super) fn select_all(
        &mut self,
        _: &crate::input::SelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows: Vec<_> = self.selectable_rows().collect();
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            cx.propagate();
            return;
        };
        if !self.document {
            cx.propagate();
            return;
        }
        let (first, response, last, end) = (first.0, first.1, last.0, last.2.len());
        self.selection.select_rows(response, first, last, end);
        cx.notify();
    }
    pub(super) fn copy_selection(
        &mut self,
        _: &crate::input::Copy,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.stop_propagation()
        }
    }
    pub(super) fn selection_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.selection.0.borrow();
        let position = state.menu?;
        let quote = state.quote;
        let response = state.response;
        drop(state);
        let text = self.selected_text()?;
        let copy = text.clone();
        let note = text.clone();
        let turn = self
            .messages
            .iter()
            .find(|m| m.start == response)
            .map_or(response, |m| m.turn);
        let button = |id: &'static str, label: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .gap_2()
                .h(px(32.))
                .px_2p5()
                .rounded(px(8.))
                .text_size(px(13.))
                .hover(|s| s.bg(content(0.05)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(glyph, 14.))
                .child(label)
        };
        let panel = div()
            .id("transcript-selection-actions")
            .role(Role::Toolbar)
            .aria_label("Selected text actions")
            .p_1()
            .min_w(px(144.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                button("selection-copy", "Copy", "copy").on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                    },
                )),
            )
            .when(quote, |d| {
                d.child(
                    button("selection-chat", "Add to chat", "comment-add").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.quote_selection(text.clone(), cx);
                        },
                    )),
                )
            })
            .when(quote, |d| {
                d.child(
                    button("selection-note", "Add to notes", "response-note").on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.note_pending.insert(turn) {
                                cx.emit(ResponseRequest::SaveNote {
                                    turn,
                                    text: note.clone(),
                                    selection: true,
                                });
                                cx.notify()
                            }
                        }),
                    ),
                )
            })
            .when_some(
                self.note_feedback
                    .get(&turn)
                    .and_then(|result| result.as_ref().err()),
                |d, error| {
                    d.child(
                        div()
                            .id("selection-note-error")
                            .role(Role::Alert)
                            .max_w(px(280.))
                            .px_2p5()
                            .py_1()
                            .text_size(px(11.))
                            .text_color(rgb(0xf87171))
                            .child(format!("Could not save note: {error}")),
                    )
                },
            );
        let weak = cx.weak_entity();
        Some(
            popover("transcript-selection", Anchor::Point(position))
                .allow_outside_press()
                .side(Side::Top)
                .align(crate::popover::Align::Center)
                .child(panel)
                .on_dismiss(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.selection.0.borrow_mut().menu = None;
                        cx.notify()
                    });
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::selection::Position;
    use gpui::{Point, TestAppContext};
    use monocode_core::tool::{ToolCall, ToolState};
    #[gpui::test]
    fn rendered_selection_crosses_markdown_and_code_without_chrome_or_other_responses(
        cx: &mut TestAppContext,
    ) {
        let view = cx.new(|_| TranscriptView::new());
        view.update(cx,|view,cx|{
            view.patch(0,vec![Row{role:"assistant".into(),text:"Hello **café**.\n\n```rs\nlet x = 1;\n```\n\nTail".into(),first:true,sent_at:None},Row{role:"user".into(),text:"Next".into(),first:true,sent_at:None},Row{role:"assistant".into(),text:"Other response".into(),first:true,sent_at:None}],cx);
            let first=view.rows.iter().find(|row|matches!(&row.body,Body::Markdown(md) if crate::markdown::selection_text(md)=="Hello café.")).unwrap().key;
            let code=view.rows.iter().find(|row|matches!(&row.body,Body::Markdown(md) if matches!(md.part,Part::Code{..}))).unwrap().key;
            {let mut selection=view.selection.0.borrow_mut();selection.response=0;selection.quote=true;selection.anchor=Some(Position{row:first,byte:6});selection.head=Some(Position{row:code,byte:10});}
            assert_eq!(view.selected_text().as_deref(),Some("café.\nlet x = 1;"));
            {let mut selection=view.selection.0.borrow_mut();let anchor=selection.anchor;selection.anchor=selection.head;selection.head=anchor;}
            assert_eq!(view.selected_text().as_deref(),Some("café.\nlet x = 1;"));
            view.selection.clear();assert!(view.selected_text().is_none());
        });
    }
    fn open(cx: &mut TestAppContext, rows: Vec<Row>) -> gpui::WindowHandle<TranscriptView> {
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| TranscriptView::new())
            })
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| view.patch(0, rows, cx))
            .unwrap();
        window
    }
    /// Bounds of the rendered text runs, in reading order.
    fn runs(view: &TranscriptView) -> Vec<(String, Bounds<Pixels>)> {
        let state = view.selection.0.borrow();
        let mut runs: Vec<_> = state
            .layouts
            .values()
            .map(|f| ((f.row, f.offset), f.text.to_string(), f.layout.bounds()))
            .collect();
        runs.sort_by_key(|(key, ..)| *key);
        runs.into_iter().map(|(_, t, b)| (t, b)).collect()
    }
    fn drag(visual: &mut gpui::VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
        let mid = gpui::point((from.x + to.x) / 2., (from.y + to.y) / 2.);
        visual.simulate_mouse_down(from, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(mid, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(to, MouseButton::Left, Default::default());
        visual.simulate_mouse_up(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
    }
    fn paragraphs() -> Vec<Row> {
        vec![Row {
            role: "assistant".into(),
            text: "First paragraph here.\n\nSecond one.".into(),
            first: true,
            sent_at: None,
        }]
    }

    #[gpui::test]
    fn dragging_from_the_left_margin_selects_from_the_nearest_line_start(cx: &mut TestAppContext) {
        let window = open(cx, paragraphs());
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let runs = window.update(visual, |view, _, _| runs(view)).unwrap();
        let first = runs
            .iter()
            .find(|(t, _)| t == "First paragraph here.")
            .unwrap()
            .1;
        let second = runs.iter().find(|(t, _)| t == "Second one.").unwrap().1;
        assert!(first.left() > px(4.), "the message has a left margin");
        // From the margin beside the first line to past the end of the second.
        let from = gpui::point(px(2.), first.center().y);
        let to = gpui::point(second.right() + px(40.), second.center().y);
        drag(visual, from, to);
        window
            .update(visual, |view, _, _| {
                assert_eq!(
                    view.selected_text().as_deref(),
                    Some("First paragraph here.\nSecond one.")
                );
            })
            .unwrap();
        // From the gap between the paragraphs, just above the second one,
        // back up into the first: the selection starts at the second line's
        // start, not mid-way through either paragraph.
        let gap = gpui::point(px(2.), second.top() - px(1.));
        let start = window
            .update(visual, |view, _, _| {
                view.selection
                    .0
                    .borrow()
                    .layouts
                    .values()
                    .find(|f| f.text.as_ref() == "First paragraph here.")
                    .unwrap()
                    .layout
                    .position_for_index(6)
                    .unwrap()
            })
            .unwrap();
        drag(visual, gap, start + gpui::point(px(1.), px(2.)));
        window
            .update(visual, |view, _, _| {
                assert_eq!(view.selected_text().as_deref(), Some("paragraph here."));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_plain_click_beside_the_text_selects_nothing_and_controls_still_click(
        cx: &mut TestAppContext,
    ) {
        let mut call = ToolCall::new("chain", "Bash");
        call.input = serde_json::json!({
            "command": "cd /repo && git status --short && cat package.json && sed -n '1,260p' scripts/build-native.mjs && sed -n '1,260p' scripts/dev-native.mjs",
        })
        .to_string();
        call.state = ToolState::Completed;
        let window = open(
            cx,
            vec![
                Row {
                    role: "user".into(),
                    text: "Find model settings".into(),
                    first: true,
                    sent_at: None,
                },
                Row {
                    role: "tool".into(),
                    text: serde_json::to_string(&call).unwrap(),
                    first: true,
                    sent_at: None,
                },
            ],
        );
        window
            .update(cx, |view, _, cx| {
                view.work_folds.insert(1, true);
                view.phases.insert(1, true);
                view.rebuild(0, cx);
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.simulate_resize(gpui::size(px(900.), px(600.)));
        visual.run_until_parked();
        // A click in the margin neither selects nor arms a lasting drag.
        visual.simulate_click(gpui::point(px(2.), px(2.)), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |view, _, _| assert!(!view.has_selection()))
            .unwrap();
        assert!(visual.debug_bounds("tool-steps-1").is_none());
        let row = visual.debug_bounds("tool-1").unwrap();
        visual.simulate_click(
            gpui::point(row.right() - px(8.), row.center().y),
            Default::default(),
        );
        visual.run_until_parked();
        assert!(
            visual.debug_bounds("tool-steps-1").is_some(),
            "the tool row still expands"
        );
        window
            .update(visual, |view, _, _| assert!(!view.has_selection()))
            .unwrap();
    }

    /// Bounds of the two paragraphs.
    fn paragraph_bounds(
        visual: &mut gpui::VisualTestContext,
        window: gpui::WindowHandle<TranscriptView>,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let runs = window.update(visual, |view, _, _| runs(view)).unwrap();
        let first = runs
            .iter()
            .find(|(t, _)| t == "First paragraph here.")
            .unwrap()
            .1;
        let second = runs.iter().find(|(t, _)| t == "Second one.").unwrap().1;
        (first, second)
    }
    fn selected(
        visual: &mut gpui::VisualTestContext,
        window: gpui::WindowHandle<TranscriptView>,
    ) -> Option<String> {
        window
            .update(visual, |view, _, _| view.selected_text())
            .unwrap()
    }

    #[gpui::test]
    fn dragging_past_the_text_vertically_selects_through_its_boundary(cx: &mut TestAppContext) {
        let window = open(cx, paragraphs());
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let (first, second) = paragraph_bounds(visual, window);
        // Down from the first character to below the last line, near the
        // left text edge: through the end of the response, not that column.
        let start = gpui::point(first.left() + px(1.), first.center().y);
        drag(
            visual,
            start,
            gpui::point(second.left() + px(2.), second.bottom() + px(30.)),
        );
        assert_eq!(
            selected(visual, window).as_deref(),
            Some("First paragraph here.\nSecond one.")
        );
        // Up from past the last character to above the first line: back to
        // the start of the response.
        let end = gpui::point(second.right() - px(1.), second.center().y);
        let above = gpui::point(first.right() - px(40.), first.top() - px(1.));
        drag(visual, end, above);
        assert_eq!(
            selected(visual, window).as_deref(),
            Some("First paragraph here.\nSecond one.")
        );
        // Into the gap just under the first paragraph, near the left edge:
        // the whole first paragraph, not its first character.
        drag(
            visual,
            start,
            gpui::point(first.left() + px(2.), first.bottom() + px(1.)),
        );
        assert_eq!(
            selected(visual, window).as_deref(),
            Some("First paragraph here.")
        );
    }
}
