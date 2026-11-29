//! Content-derived highlight runs: ranges of the text drawn as inline chips (ink, a tinted
//! rounded background and a thin border) without changing the stored text. A field opts in
//! with a [`Highlighter`]; the runs are recomputed only when the content changes.
use gpui::Hsla;
use std::ops::Range;

/// One styled byte range of the content. The ink is a function so a theme switch is picked up
/// on the next paint without recomputing the runs.
#[derive(Clone, Debug)]
pub(crate) struct HighlightRun {
    pub range: Range<usize>,
    pub ink: fn() -> Hsla,
}

impl PartialEq for HighlightRun {
    fn eq(&self, other: &Self) -> bool {
        self.range == other.range && std::ptr::fn_addr_eq(self.ink, other.ink)
    }
}

/// Computes the runs of a whole content string.
pub(crate) type Highlighter = fn(&str) -> Vec<HighlightRun>;

/// Every `{{...}}` variable reference of `text`, braces included. A `{{` that is followed by
/// another `{{` before any `}}` is dropped in favour of the later one, and an unterminated
/// `{{` has no run.
pub(crate) fn template_highlights(text: &str) -> Vec<HighlightRun> {
    let mut runs = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("{{").map(|at| from + at) {
        let body = open + 2;
        let close = text[body..].find("}}").map(|at| body + at);
        let reopen = text[body..].find("{{").map(|at| body + at);
        match (close, reopen) {
            (Some(close), Some(reopen)) if reopen < close => from = reopen,
            (Some(close), _) => {
                runs.push(HighlightRun {
                    range: open..close + 2,
                    ink: crate::theme::accent_color,
                });
                from = close + 2;
            }
            (None, _) => break,
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        template_highlights(text)
            .into_iter()
            .map(|run| &text[run.range])
            .collect()
    }

    #[test]
    fn finds_every_variable_including_adjacent_ones() {
        assert_eq!(
            found("Fix {{trigger.item.title}} at {{trigger.item.url}}."),
            ["{{trigger.item.title}}", "{{trigger.item.url}}"]
        );
        assert_eq!(found("{{a}}{{b}}"), ["{{a}}", "{{b}}"]);
        assert_eq!(found("{{}}"), ["{{}}"]);
        assert!(found("plain text { } {x}").is_empty());
    }

    #[test]
    fn nested_and_unterminated_braces_keep_the_innermost_complete_variable() {
        assert_eq!(found("{{ {{a}} }}"), ["{{a}}"]);
        assert_eq!(found("{{a {{b}}"), ["{{b}}"]);
        assert!(found("{{a").is_empty());
        assert_eq!(found("{{a}} then {{b"), ["{{a}}"]);
        assert!(found("{{a}").is_empty());
    }

    #[test]
    fn ranges_are_byte_offsets_after_multi_byte_text() {
        let text = "Sửa lỗi 🙂 {{item.name}} xong";
        let runs = template_highlights(text);
        assert_eq!(runs.len(), 1);
        assert_eq!(&text[runs[0].range.clone()], "{{item.name}}");
        assert!(text.is_char_boundary(runs[0].range.start));
        assert!(text.is_char_boundary(runs[0].range.end));
    }
}
