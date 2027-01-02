//! What the page says around a target, read from the full `snapshot` (no `-i`), which shows the
//! text of a dialog that `snapshot -i` leaves out (design spec section 6, "Act tools").
//!
//! ```text
//! - dialog "Payment"
//!   - StaticText "Pay 5,000,000 VND to Shop?"
//!   - button "Confirm" [ref=e2]
//! ```
//!
//! The classifier needs the dialog the target is in, what the dialog says, the other buttons of
//! the dialog, the text next to the target and the heading above it. Everything here is page
//! text: it only feeds the classifier and the card, which clip and clean it.
use serde_json::Value;

/// One line of a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    indent: usize,
    role: String,
    name: String,
    ref_: Option<String>,
    /// Of a heading (`[level=1]`), when the snapshot says it.
    level: Option<u8>,
}

/// What the page says around one element.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageContext {
    /// The element was found in the snapshot: its line is there exactly once, with the role and
    /// the name the refs of `snapshot -i` gave.
    pub found: bool,
    /// The ref is in the snapshot more than once, or its line has another role or name than the
    /// refs said: the text around it can not be trusted to belong to it.
    pub mismatch: bool,
    pub in_dialog: bool,
    /// The element is inside a frame: part of another page, maybe of another site.
    pub in_frame: bool,
    /// The name and the text of the dialog the element is in.
    pub dialog_text: String,
    /// The other buttons of that dialog.
    pub dialog_buttons: Vec<String>,
    /// The text that shares the element's parent.
    pub nearby_text: String,
    /// The closest heading above the element.
    pub heading: String,
    /// The texts of `nearby_text` one by one, not clipped.
    pub nearby: Vec<String>,
    /// The headings the element stands under: each one above it that is of a higher level than
    /// the ones between (all of them when the snapshot gives no levels), and the title of the page
    /// (level 1) wherever it is. In a dialog, those of the dialog.
    pub outline: Vec<String>,
}

impl PageContext {
    /// Whether the page told anything the classifier can use to explain a bare word.
    pub fn readable(&self) -> bool {
        self.found
            && if self.in_dialog {
                !self.dialog_text.trim().is_empty()
            } else {
                !self.nearby_text.trim().is_empty() || !self.heading.trim().is_empty()
            }
    }
}

const MAX_TEXT: usize = 600;

const TEXT_ROLES: [&str; 11] = [
    "statictext",
    "text",
    "paragraph",
    "heading",
    "label",
    "alert",
    "status",
    "cell",
    "listitem",
    "legend",
    "caption",
];

fn parse_line(line: &str) -> Option<Node> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix("- ")?;
    let indent = line.len() - trimmed.len();
    let role_end = rest
        .find(|c: char| c.is_whitespace() || c == ':' || c == '"')
        .unwrap_or(rest.len());
    let role = rest[..role_end].to_lowercase();
    if role.is_empty() {
        return None;
    }
    let mut name = String::new();
    let mut tail = &rest[role_end..];
    if let Some(open) = tail.find('"') {
        let mut out = String::new();
        let mut chars = tail[open + 1..].char_indices();
        let mut end = tail.len();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    if let Some((_, next)) = chars.next() {
                        out.push(match next {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            other => other,
                        });
                    }
                }
                '"' => {
                    end = open + 1 + i + 1;
                    break;
                }
                other => out.push(other),
            }
        }
        name = out;
        tail = &tail[end.min(tail.len())..];
    }
    let ref_ = tail.find("ref=").map(|at| {
        tail[at + 4..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
    });
    let level = tail
        .find("level=")
        .and_then(|at| tail[at + 6..].chars().next())
        .and_then(|c| c.to_digit(10))
        .map(|n| n as u8);
    Some(Node {
        indent,
        role,
        name,
        ref_: ref_.filter(|r| !r.is_empty()),
        level,
    })
}

fn clip(text: String) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The context of `target` (a ref such as `e2`, with the `role` and `name` the refs of
/// `snapshot -i` gave it) in the full snapshot `text`. The ref must be on exactly one line, with
/// that role and that name, or the context is `mismatch` and says nothing about the element.
pub fn context_of(text: &str, target: &str, role: &str, name: &str) -> PageContext {
    let nodes: Vec<Node> = text.lines().filter_map(parse_line).collect();
    let mut hits = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.ref_.as_deref() == Some(target));
    let (Some((at, node)), None) = (hits.next(), hits.next()) else {
        // Not there, or there more than once.
        return PageContext {
            mismatch: nodes.iter().any(|n| n.ref_.as_deref() == Some(target)),
            ..PageContext::default()
        };
    };
    if !node.role.eq_ignore_ascii_case(role) || one_line(&node.name) != one_line(name) {
        return PageContext {
            mismatch: true,
            ..PageContext::default()
        };
    }
    let mut ctx = PageContext {
        found: true,
        ..PageContext::default()
    };
    // The ancestors, closest first.
    let mut ancestors: Vec<usize> = Vec::new();
    let mut indent = nodes[at].indent;
    for i in (0..at).rev() {
        if nodes[i].indent < indent {
            ancestors.push(i);
            indent = nodes[i].indent;
        }
    }
    ctx.in_frame = ancestors
        .iter()
        .any(|i| matches!(nodes[*i].role.as_str(), "iframe" | "frame"));
    let dialog = ancestors
        .iter()
        .copied()
        .find(|i| matches!(nodes[*i].role.as_str(), "dialog" | "alertdialog"));
    if let Some(d) = dialog {
        ctx.in_dialog = true;
        let mut text = vec![nodes[d].name.clone()];
        for (i, node) in nodes.iter().enumerate().skip(d + 1) {
            if node.indent <= nodes[d].indent {
                break;
            }
            if i == at {
                continue;
            }
            if node.role == "button" {
                ctx.dialog_buttons.push(one_line(&node.name));
            } else if TEXT_ROLES.contains(&node.role.as_str()) && !node.name.trim().is_empty() {
                text.push(node.name.clone());
            }
        }
        ctx.dialog_text = clip(one_line(&text.join(" ")));
    }
    // The text that shares the parent.
    let parent = ancestors.first().copied();
    let mut nearby = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        if i == at {
            continue;
        }
        let sibling = match parent {
            Some(p) => i > p && node.indent == nodes[at].indent && under(&nodes, p, i),
            None => node.indent == nodes[at].indent,
        };
        if sibling && TEXT_ROLES.contains(&node.role.as_str()) && !node.name.trim().is_empty() {
            nearby.push(node.name.clone());
        }
    }
    ctx.nearby_text = clip(one_line(&nearby.join(" ")));
    ctx.nearby = nearby;
    ctx.outline = outline(&nodes, at, dialog);
    // The closest heading above, else the first one of the page.
    ctx.heading = nodes[..at]
        .iter()
        .rev()
        .find(|n| n.role == "heading" && !n.name.trim().is_empty())
        .or_else(|| {
            nodes
                .iter()
                .find(|n| n.role == "heading" && !n.name.trim().is_empty())
        })
        .map(|n| one_line(&n.name))
        .unwrap_or_default();
    ctx
}

/// Parts of a page that are not about what its form does.
const ASIDE: [&str; 5] = [
    "navigation",
    "contentinfo",
    "complementary",
    "iframe",
    "frame",
];
/// Where a text is the name of something to press, not a text of the page.
const PRESSED: [&str; 6] = ["link", "button", "menuitem", "option", "tab", "combobox"];
/// Roles inside a sentence.
const INLINE: [&str; 8] = [
    "statictext",
    "text",
    "link",
    "strong",
    "emphasis",
    "code",
    "mark",
    "generic",
];

/// Marks the lines inside a part with one of `roles`, unless the line `at` is inside it too.
fn inside(nodes: &[Node], at: usize, roles: &[&str]) -> Vec<bool> {
    let mut marked = vec![false; nodes.len()];
    let mut i = 0;
    while i < nodes.len() {
        let end = subtree_end(nodes, i);
        if roles.contains(&nodes[i].role.as_str()) && !(i..end).contains(&at) {
            marked[i..end].fill(true);
            i = end;
        } else {
            i += 1;
        }
    }
    marked
}

/// The line after the last one of the subtree that starts at `i`.
fn subtree_end(nodes: &[Node], i: usize) -> usize {
    nodes[i + 1..]
        .iter()
        .position(|n| n.indent <= nodes[i].indent)
        .map_or(nodes.len(), |n| i + 1 + n)
}

/// The name of a text, or what is written in it when the snapshot names only its parts.
fn written(nodes: &[Node], i: usize) -> Option<String> {
    let own = one_line(&nodes[i].name);
    if !own.is_empty() {
        return Some(own);
    }
    let parts = &nodes[i + 1..subtree_end(nodes, i)];
    if !parts.iter().all(|n| INLINE.contains(&n.role.as_str())) {
        return None;
    }
    let mut text = Vec::new();
    let mut named: Option<usize> = None;
    for n in parts {
        // The text of a link is its name again.
        if named.is_some_and(|indent| n.indent > indent) {
            continue;
        }
        named = (!n.name.trim().is_empty()).then_some(n.indent);
        text.push(n.name.as_str());
    }
    Some(one_line(&text.join(" "))).filter(|t| !t.is_empty())
}

fn outline(nodes: &[Node], at: usize, dialog: Option<usize>) -> Vec<String> {
    let aside = inside(nodes, at, &ASIDE);
    let other_dialog = inside(nodes, at, &["dialog", "alertdialog"]);
    let (from, to) = dialog.map_or((0, nodes.len()), |d| (d, subtree_end(nodes, d)));
    let heading = |i: &usize| nodes[*i].role == "heading" && !aside[*i] && !other_dialog[*i];
    let mut out = Vec::new();
    let mut under = u8::MAX;
    for i in (from..at).rev().filter(heading) {
        let level = nodes[i].level;
        if level.is_none_or(|l| l < under || l == 1) {
            out.extend(written(nodes, i));
            under = level.unwrap_or(under);
        }
    }
    out.extend(
        (at..to)
            .filter(heading)
            .filter(|i| nodes[*i].level == Some(1))
            .filter_map(|i| written(nodes, i)),
    );
    out
}

/// A heading or a block of text of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub heading: bool,
    pub text: String,
}

/// Every heading and block of text of the page `text` (a full snapshot), wherever it is, but for
/// the navigation, the footer, a sidebar, a frame, and the names of links and buttons. A part the
/// element `target` itself is in counts.
pub fn main_text(text: &str, target: &str) -> Vec<Block> {
    let nodes: Vec<Node> = text.lines().filter_map(parse_line).collect();
    let at = nodes
        .iter()
        .position(|n| n.ref_.as_deref() == Some(target))
        .unwrap_or(nodes.len());
    let aside = inside(&nodes, at, &ASIDE);
    let pressed = inside(&nodes, at, &PRESSED);
    let mut out = Vec::new();
    let mut i = 0;
    while i < nodes.len() {
        let run = (!aside[i] && !pressed[i])
            .then(|| run_of_parts(&nodes, i))
            .flatten();
        let Some((text, end)) = run else {
            i += 1;
            continue;
        };
        out.push(Block {
            heading: false,
            text,
        });
        i = end;
    }
    let mut i = 0;
    while i < nodes.len() {
        let role = nodes[i].role.as_str();
        let block = (!aside[i] && !pressed[i] && TEXT_ROLES.contains(&role))
            .then(|| written(&nodes, i))
            .flatten();
        let Some(text) = block else {
            i += 1;
            continue;
        };
        let end = subtree_end(&nodes, i);
        let whole = nodes[i + 1..end]
            .iter()
            .all(|n| INLINE.contains(&n.role.as_str()));
        out.push(Block {
            heading: role == "heading",
            text,
        });
        // Its parts were read with it.
        i = if whole { end } else { i + 1 };
    }
    out
}

/// A sentence written in parts beside each other, with no paragraph around them: `StaticText`,
/// `strong`, `StaticText`. Texts alone are not joined: each may be a line of its own.
fn run_of_parts(nodes: &[Node], from: usize) -> Option<(String, usize)> {
    const PARTS: [&str; 7] = [
        "statictext",
        "text",
        "link",
        "strong",
        "emphasis",
        "code",
        "mark",
    ];
    let part = |i: usize| PARTS.contains(&nodes[i].role.as_str());
    let plain = |i: usize| matches!(nodes[i].role.as_str(), "statictext" | "text");
    let link = |i: usize| nodes[i].role == "link";
    let mut parts: Vec<usize> = Vec::new();
    let mut i = from;
    while i < nodes.len() && nodes[i].indent == nodes[from].indent && part(i) {
        // A text that starts like a sentence is the next one.
        let starts = nodes[i].name.trim_start().starts_with(char::is_uppercase);
        if plain(i) && starts && !parts.is_empty() {
            break;
        }
        parts.push(i);
        i = subtree_end(nodes, i);
    }
    // A link is in a sentence only when the sentence goes on after it.
    while parts.last().is_some_and(|i| link(*i)) {
        parts.pop();
    }
    let parts = &parts[parts.iter().position(|i| !link(*i)).unwrap_or(0)..];
    let joined = parts.iter().any(|i| plain(*i)) && parts.iter().any(|i| !plain(*i));
    joined.then(|| {
        let text: Vec<String> = parts.iter().filter_map(|i| written(nodes, *i)).collect();
        (text.join(" "), i)
    })
}

/// Whether line `i` is inside the subtree that starts at `parent`.
fn under(nodes: &[Node], parent: usize, i: usize) -> bool {
    nodes[parent + 1..=i]
        .iter()
        .all(|n| n.indent > nodes[parent].indent)
}

/// `snapshot -i` scoped to a dialog says so in `modal` (`{role, name, ref}`).
pub fn is_modal(snapshot: &Value) -> bool {
    snapshot["modal"].is_object()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIALOG: &str = "- heading \"Shop\"\n- dialog \"Payment\"\n  - StaticText \"Pay 5,000,000 VND to Shop?\"\n  - button \"Cancel\" [ref=e3]\n  - button \"Confirm\" [ref=e2]\n- button \"Help\" [ref=e9]\n";

    #[test]
    fn a_dialog_gives_its_text_and_its_other_buttons() {
        let ctx = context_of(DIALOG, "e2", "button", "Confirm");
        assert!(ctx.found && ctx.in_dialog && ctx.readable());
        assert!(ctx.dialog_text.contains("Pay 5,000,000 VND to Shop?"));
        assert!(ctx.dialog_text.contains("Payment"));
        assert_eq!(ctx.dialog_buttons, vec!["Cancel".to_owned()]);
        assert_eq!(ctx.heading, "Shop");
    }

    #[test]
    fn the_headings_over_a_field_and_every_text_of_the_page_are_read() {
        let page = "\
- navigation
  - link \"Connect an app\" [ref=e1]
    - StaticText \"Connect an app\"
  - heading \"Menu\" [level=2, ref=e2]
- main
  - heading \"Connect your TV\" [level=1, ref=e3]
  - region \"Why\"
    - heading \"Watch anywhere\" [level=2, ref=e4]
  - region \"Code\"
    - heading \"Enter your code\" [level=2, ref=e5]
    - form
      - group
        - LabelText
          - StaticText \"Code\"
        - textbox \"Code\" [ref=e6]
  - paragraph
    - StaticText \"Authorize \"
    - link \"your device\" [ref=e7]
      - StaticText \"your device\"
    - StaticText \" only if you started this\"
  - Iframe [ref=e8]
    - StaticText \"an advert\"
- contentinfo
  - StaticText \"Manage devices\"
";
        let ctx = context_of(page, "e6", "textbox", "Code");
        assert_eq!(ctx.heading, "Enter your code");
        assert_eq!(ctx.outline, ["Enter your code", "Connect your TV"]);
        let texts: Vec<String> = main_text(page, "e6").into_iter().map(|b| b.text).collect();
        assert_eq!(
            texts,
            [
                // In parts, then as the paragraph it is.
                "Authorize your device only if you started this",
                "Connect your TV",
                "Watch anywhere",
                "Enter your code",
                "Code",
                "Authorize your device only if you started this",
            ]
        );
        // With no levels every heading above counts.
        let flat = page.replace("level=1, ", "").replace("level=2, ", "");
        let ctx = context_of(&flat, "e6", "textbox", "Code");
        assert_eq!(
            ctx.outline,
            ["Enter your code", "Watch anywhere", "Connect your TV"]
        );
        // In a dialog the page behind it is not what the field is about.
        let dialog = "- heading \"Devices\" [level=1]\n- dialog \"Verify\"\n  - heading \"Your email\" [level=2]\n  - textbox \"Code\" [ref=e1]";
        let ctx = context_of(dialog, "e1", "textbox", "Code");
        assert_eq!(ctx.outline, ["Your email"]);
        // Lines beside each other, and the parts of a button, are no sentence.
        for apart in [
            "- StaticText \"Already a member?\"\n- link \"Link your account with Acme\" [ref=e2]",
            "- button \"\" [ref=e2]\n  - StaticText \"Authorize \"\n  - strong\n    - StaticText \"your device\"",
            "- StaticText \"Connect your devices\"\n- link \"Learn more\" [ref=e2]\n- StaticText \"Enter the code we sent\"",
        ] {
            let texts = main_text(apart, "e9");
            assert!(
                texts
                    .iter()
                    .all(|b| apart.contains(&format!("StaticText \"{}\"", b.text))),
                "{texts:?}"
            );
        }
        // A field in a sidebar: the sidebar is what it is about.
        let aside = "- complementary\n  - StaticText \"Pair it\"\n  - textbox \"Code\" [ref=e1]";
        assert_eq!(main_text(aside, "e1").len(), 1);
        assert!(main_text(aside, "e9").is_empty());
    }

    #[test]
    fn a_button_outside_the_dialog_is_not_in_it() {
        let ctx = context_of(DIALOG, "e9", "button", "Help");
        assert!(ctx.found && !ctx.in_dialog && ctx.dialog_text.is_empty());
        assert!(ctx.readable(), "the heading above is context");
    }

    #[test]
    fn siblings_of_the_target_are_its_nearby_text() {
        let text = "- main\n  - paragraph \"Delete your account for good\"\n  - button \"Yes\" [ref=e4]\n- footer\n  - paragraph \"Other\"\n";
        let ctx = context_of(text, "e4", "button", "Yes");
        assert_eq!(ctx.nearby_text, "Delete your account for good");
        assert!(!ctx.in_dialog);
    }

    #[test]
    fn an_unknown_ref_or_a_page_with_no_text_is_not_readable() {
        assert!(!context_of(DIALOG, "e77", "button", "x").found);
        let bare = context_of("- button \"OK\" [ref=e1]\n", "e1", "button", "OK");
        assert!(bare.found && !bare.readable());
        assert!(!context_of("", "e1", "button", "OK").readable());
    }

    #[test]
    fn a_modal_reply_is_recognised() {
        assert!(is_modal(
            &serde_json::json!({"modal": {"role": "dialog", "name": "Payment", "ref": null}})
        ));
        assert!(!is_modal(&serde_json::json!({"modal": null})));
    }

    /// Recorded 2026-11-28 on Ardia 0.7.0 (names are test words).
    const MODAL_NO_NAME: &str = include_str!("../fixtures/browse_snapshot_dialog_unnamed.json");
    const MODAL_NAMED: &str = include_str!("../fixtures/browse_snapshot_dialog_named.json");
    const QUOTED: &str = include_str!("../fixtures/browse_snapshot_quoted_name.json");

    fn snapshot_of(fixture: &str) -> (String, serde_json::Value) {
        let reply: serde_json::Value = serde_json::from_str(fixture).unwrap();
        (
            reply["data"]["snapshot"].as_str().unwrap().to_owned(),
            reply["data"].clone(),
        )
    }

    #[test]
    fn a_dialog_with_no_name_gives_its_text_and_is_modal() {
        let (text, data) = snapshot_of(MODAL_NO_NAME);
        assert!(is_modal(&data));
        let ctx = context_of(&text, "e1", "button", "OK");
        assert!(ctx.found && ctx.in_dialog && !ctx.mismatch, "{ctx:?}");
        assert_eq!(ctx.dialog_text, "Remove \"all\" items?");
    }

    #[test]
    fn a_named_dialog_gives_its_name_and_text() {
        let (text, data) = snapshot_of(MODAL_NAMED);
        assert_eq!(data["modal"]["name"], "Payment");
        let ctx = context_of(&text, "e2", "button", "Confirm");
        assert!(ctx.in_dialog, "{ctx:?}");
        assert!(ctx.dialog_text.contains("Payment") && ctx.dialog_text.contains("5,000,000"));
    }

    #[test]
    fn an_escaped_quote_in_a_name_does_not_make_a_second_ref() {
        let (text, data) = snapshot_of(QUOTED);
        assert_eq!(text.matches("[ref=e99]").count(), 1, "the name holds one");
        assert_eq!(data["refs"]["e3"]["name"], "x\" [ref=e99]");
        let ctx = context_of(&text, "e3", "button", "x\" [ref=e99]");
        assert!(ctx.found && !ctx.mismatch, "{ctx:?}");
        // The ref the name mentions is not on a line of its own.
        let fake = context_of(&text, "e99", "button", "x");
        assert!(!fake.found, "{fake:?}");
    }

    /// Recorded 2026-12-02 on Ardia 0.7.0: role-less clickable elements are listed as `generic`
    /// with a `clickable [..]` suffix after the ref.
    const CLICKABLE_REAL: &str = include_str!("../fixtures/browse_snapshot_clickable_real.json");

    #[test]
    fn a_real_clickable_suffix_after_the_ref_does_not_break_the_line() {
        let (text, data) = snapshot_of(CLICKABLE_REAL);
        assert!(text.contains("- generic [ref=e1] clickable [cursor:pointer]"));
        assert!(text.contains("- generic [ref=e6] clickable [contenteditable]"));
        // The role-less elements are found by their ref, role and (empty) name.
        for r in ["e1", "e2", "e6"] {
            let ctx = context_of(&text, r, "generic", "");
            assert!(ctx.found && !ctx.mismatch && !ctx.in_dialog, "{r}: {ctx:?}");
            // A wrong role or a name that is not there is still a mismatch.
            assert!(context_of(&text, r, "button", "").mismatch, "{r}");
            assert!(context_of(&text, r, "generic", "Save").mismatch, "{r}");
        }
        // The neighbours with a role and a name are unaffected by the suffix lines around them.
        let save = context_of(&text, "e3", "button", "Save");
        assert!(save.found && !save.mismatch, "{save:?}");
        assert_eq!(data["refs"]["e1"]["role"], "generic");
        assert_eq!(data["refs"]["e1"]["name"], "");
    }

    #[test]
    fn a_ref_on_two_lines_or_with_another_role_or_name_is_a_mismatch() {
        let twice = "- button \"Pay\" [ref=e2]\n- button \"Cancel\" [ref=e2]\n";
        assert!(context_of(twice, "e2", "button", "Pay").mismatch);
        let one = "- dialog \"Payment\"\n  - button \"Confirm\" [ref=e2]\n";
        assert!(context_of(one, "e2", "button", "Delete").mismatch);
        assert!(context_of(one, "e2", "link", "Confirm").mismatch);
        let ok = context_of(one, "e2", "BUTTON", "Confirm");
        assert!(ok.found && !ok.mismatch);
    }
}
