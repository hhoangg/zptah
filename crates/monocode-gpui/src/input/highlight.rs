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
    /// Bytes at each end drawn in a faded ink (the braces), still part of the chip.
    pub dim: usize,
}

impl PartialEq for HighlightRun {
    fn eq(&self, other: &Self) -> bool {
        self.range == other.range
            && self.dim == other.dim
            && std::ptr::fn_addr_eq(self.ink, other.ink)
    }
}

/// Computes the runs of a whole content string.
pub(crate) type Highlighter = fn(&str) -> Vec<HighlightRun>;

/// Every `{{path}}` the workflow template engine would substitute, braces included. The
/// engine's own scanner decides what counts (whitespace inside the braces, no newline-free
/// assumption, no nested braces), so the editor never marks what a run would leave as text.
pub(crate) fn template_highlights(text: &str) -> Vec<HighlightRun> {
    monocode_core::mono::workflows::template::variable_spans(text)
        .into_iter()
        .map(|range| HighlightRun {
            range,
            ink: crate::theme::accent_color,
            dim: 2,
        })
        .collect()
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
        // The engine needs a path, so an empty pair is plain text.
        assert!(found("{{}}").is_empty());
        assert!(found("plain text { } {x}").is_empty());
    }

    #[test]
    fn follows_the_engine_rules_for_whitespace_newlines_and_nesting() {
        // Spaces and newlines around the path are part of the variable.
        assert_eq!(found("{{ a.b }} {{\na\n}}"), ["{{ a.b }}", "{{\na\n}}"]);
        // A path never holds white space or braces, so these stay text.
        assert!(found("{{a b}} {{a\nb}} {{ }} {{}} {{a}").is_empty());
        // A nested opener leaves the inner variable only; `{{/if}}` and `{{#if x}}` are not variables.
        assert_eq!(found("{{ {{a}} }}"), ["{{a}}"]);
        assert_eq!(found("{{#if x}}{{x}}{{/if}}"), ["{{x}}"]);
        assert!(found("{{a").is_empty());
    }

    #[test]
    fn agrees_with_the_engine_variable_list() {
        use monocode_core::mono::workflows::template::template_vars;
        for text in [
            "Fix {{trigger.item.title}} at {{ trigger.item.url }}.",
            "{{r.issues}} {{a}}{{b}} {{a}}",
            "{{a b}} {{ {{c}} }} {{d",
            "Sửa 🙂 {{item.name}}\n{{\nx\n}}",
        ] {
            let mut marked: Vec<String> = template_highlights(text)
                .iter()
                .map(|run| {
                    text[run.range.clone()]
                        .trim_matches(['{', '}'])
                        .trim()
                        .to_string()
                })
                .collect();
            let mut seen = Vec::new();
            marked.retain(|path| {
                let new = !seen.contains(path);
                seen.push(path.clone());
                new
            });
            assert_eq!(marked, template_vars(text), "{text}");
        }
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
