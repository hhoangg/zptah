//! The file mentions of an assistant message, found the way the chat draws them.
//!
//! A mention is what the chat turns into a clickable file chip or link: an inline code span that
//! looks like a file (no whitespace, and either its last segment has a dot or it starts with `/`,
//! `~/` or `./`; with whitespace only when the whole span is one absolute path naming a file with
//! an extension, see [`is_spaced_file_path`]), a markdown link destination with no scheme (or `file://`), and a bare word that
//! starts with `/`, `~/` or `./`. Fenced and indented code blocks are not mentions. Trailing
//! punctuation and a `:12`, `:12:3`, `#L12`, `#L12C3` or `#L12-L20` suffix are stripped. The result is the path text as
//! written; resolving it against a folder is `files::links`'s job.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// The longest mention kept, in characters.
pub const MAX_MENTION_CHARS: usize = 1024;

/// The mentions of `text`, in order, without duplicates.
pub fn extract_mentions(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |mention: Option<String>| {
        if let Some(mention) = mention {
            if !found.contains(&mention) {
                found.push(mention);
            }
        }
    };
    let mut in_block = false;
    // Adjacent text events are one run: the parser splits at `_`, escapes and entities.
    let mut run = String::new();
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(text, options) {
        if let (Event::Text(piece), false) = (&event, in_block) {
            run.push_str(piece);
            continue;
        }
        for token in run.split_whitespace() {
            add(bare_token(token));
        }
        run.clear();
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_block = true,
            Event::End(TagEnd::CodeBlock) => in_block = false,
            Event::Code(code) if !in_block => add(code_span(&code)),
            Event::Start(Tag::Link { dest_url, .. }) if !in_block => add(link_dest(&dest_url)),
            _ => {}
        }
    }
    for token in run.split_whitespace() {
        add(bare_token(token));
    }
    found
}

fn has_scheme_marker(text: &str) -> bool {
    text.contains("://") && !text.starts_with("file://")
}

fn path_start(text: &str) -> bool {
    text.starts_with('/') || text.starts_with("~/") || text.starts_with("./")
}

/// An inline code span that names a file.
fn code_span(code: &str) -> Option<String> {
    let code = code.trim();
    if code.is_empty() || has_scheme_marker(code) {
        return None;
    }
    if code.chars().any(char::is_whitespace) {
        return is_spaced_file_path(code).then(|| clean(code, false))?;
    }
    // `foo.rs:12` has its dot in the file name; the suffix is judged after it is cut.
    let cut = clean(code, false)?;
    let name = cut.rsplit('/').next().unwrap_or(&cut);
    (path_start(&cut) || name.contains('.') || is_known_name(name)).then_some(cut)
}

/// Whether `text` (a whole code span or quoted string, its `:12` or `#L12` suffix allowed) is
/// ONE absolute path with whitespace in it that names a file with an extension. The text is
/// never split into parts: such a mention names exactly the file with that whole name.
///
/// Refused, because it reads as a command or as prose: a start that is not `/`, `~/` or a
/// Windows drive, or that is only the root and one name (`/review x.txt`); a program (a first word in a
/// `bin` or `sbin` folder, or one with its own extension, `/tmp/run.sh a.txt`); and a later word
/// that is another path (`/`, `~/`, `./`, `../`, a drive), a flag, or a shell operator.
///
/// The web chat applies the same rule (`web/app/src/features/markdown/fileLinks.ts`,
/// `isSpacedFilePath`): change both together.
pub fn is_spaced_file_path(text: &str) -> bool {
    if text.chars().any(char::is_control) || !text.chars().any(char::is_whitespace) {
        return false;
    }
    let text = strip_location(text);
    if text.chars().count() > MAX_MENTION_CHARS || text.contains("://") {
        return false;
    }
    // The web refuses `..` too.
    if text.split(['/', '\\']).any(|part| part == "..") {
        return false;
    }
    let mut words = text.split_whitespace();
    let Some(first) = words
        .next()
        .filter(|_| !text.starts_with(char::is_whitespace))
    else {
        return false;
    };
    // What follows the root of the first word.
    let below = if let Some(rest) = first.strip_prefix("~/") {
        rest
    } else if is_drive_start(first) {
        &first[3..]
    } else if let Some(rest) = first.strip_prefix('/') {
        // `//x` is a network path; `/name` alone is more often a slash command than a folder.
        if rest.starts_with('/') || !rest.contains('/') {
            return false;
        }
        rest
    } else {
        return false;
    };
    if below.is_empty() {
        return false;
    }
    let mut folders = first.rsplit(['/', '\\']);
    let first_name = folders.next().unwrap_or("");
    if matches!(folders.next(), Some("bin" | "sbin")) || has_extension(first_name) {
        return false;
    }
    let other_argument = |word: &str| {
        word.starts_with(['/', '|', '>', '<', '$'])
            || word.starts_with("~/")
            || word.starts_with("./")
            || word.starts_with("../")
            || word.starts_with("2>")
            || (word.len() > 1 && word.starts_with('-'))
            || matches!(word, "&&" | ";")
            || is_drive_start(word)
    };
    if words.any(other_argument) {
        return false;
    }
    let name = text.rsplit(['/', '\\']).next().unwrap_or("");
    has_extension(name)
}

/// `C:\` or `C:/` at the start.
fn is_drive_start(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic())
}

/// A name, a dot and a short extension that starts with a letter (`demo.mp4`, not `v2.0`).
fn has_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.trim().is_empty()
            && extension.len() <= 12
            && extension.starts_with(|c: char| c.is_ascii_alphabetic())
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// Extension-less names the web chat also turns into a file chip
/// (`web/app/src/features/markdown/fileLinks.ts`, `KNOWN_NAMES`), in any case.
const KNOWN_NAMES: [&str; 5] = ["dockerfile", "makefile", "gemfile", "license", "readme"];

pub(super) fn is_known_name(name: &str) -> bool {
    KNOWN_NAMES
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}

/// A markdown link destination that points at a file.
fn link_dest(dest: &str) -> Option<String> {
    let dest = dest.trim();
    if dest.is_empty()
        || dest.starts_with('#')
        || dest.starts_with("mailto:")
        || has_scheme_marker(dest)
    {
        return None;
    }
    clean(dest, false)
}

/// A bare word that starts like a path.
fn bare_token(token: &str) -> Option<String> {
    let token = token.trim_start_matches(['(', '[', '{', '"', '\'', '<', '*', '_', '|']);
    if !path_start(token) || has_scheme_marker(token) {
        return None;
    }
    clean(token, true)
}

/// Trims trailing punctuation (when `punctuation`) and the line suffix; refuses an empty,
/// overlong or control-character result.
fn clean(text: &str, punctuation: bool) -> Option<String> {
    let mut text = text;
    if punctuation {
        text = trim_trailing(text);
    }
    let text = strip_location(text);
    let text = if punctuation {
        trim_trailing(text)
    } else {
        text
    };
    (!text.is_empty()
        && text.chars().count() <= MAX_MENTION_CHARS
        && !text.chars().any(char::is_control))
    .then(|| text.to_owned())
}

/// [`clean`] with trailing punctuation trimmed, for a token taken out of running text.
pub(super) fn clean_path(text: &str) -> Option<String> {
    clean(text, true)
}

fn trim_trailing(text: &str) -> &str {
    text.trim_end_matches([
        '.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\'', '*', '|', '`',
    ])
}

/// The text after `#L` of a line anchor: `12`, `12C3`, `12-20`, `12-L20`, `12C3-L20C5`.
fn is_line_anchor(anchor: &str) -> bool {
    fn position(part: &str) -> bool {
        let (line, column) = match part.split_once('C') {
            Some((line, column)) => (line, Some(column)),
            None => (part, None),
        };
        let digits =
            |n: &str| !n.is_empty() && n.len() <= 9 && n.bytes().all(|b| b.is_ascii_digit());
        digits(line) && column.is_none_or(digits)
    }
    match anchor.split_once('-') {
        Some((from, to)) => position(from) && position(to.strip_prefix('L').unwrap_or(to)),
        None => position(anchor),
    }
}

/// `path:12`, `path:12:3` and `path#L12` (also `#L12C3`, `#L12-L20`) without the suffix.
fn strip_location(text: &str) -> &str {
    if let Some((file, line)) = text.rsplit_once("#L") {
        if is_line_anchor(line) {
            return file;
        }
    }
    let mut text = text;
    for _ in 0..2 {
        match text.rsplit_once(':') {
            Some((prefix, number))
                if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                text = prefix;
            }
            _ => break,
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<String> {
        extract_mentions(text)
    }

    #[test]
    fn code_spans_that_look_like_files_are_mentions() {
        assert_eq!(found("Open `report.html` now"), ["report.html"]);
        assert_eq!(
            found("see `docs/uiux-findings.md`"),
            ["docs/uiux-findings.md"]
        );
        assert_eq!(
            found("`~/Documents/x/report.html`"),
            ["~/Documents/x/report.html"]
        );
        assert_eq!(found("`./build`"), ["./build"]);
        assert_eq!(found("`/var/log/app`"), ["/var/log/app"]);
    }

    #[test]
    fn code_spans_that_do_not_look_like_files_are_not() {
        assert!(found("run `cargo test` now").is_empty());
        assert!(found("the `Vec` type").is_empty());
        assert!(found("`https://example.com/a.html`").is_empty());
        assert!(found("`two words.txt`").is_empty());
        assert!(found("`` ``").is_empty());
    }

    #[test]
    fn a_code_span_that_is_one_absolute_path_with_spaces_is_a_mention() {
        for path in [
            "/Volumes/My Drive/films/demo.mp4",
            "/Volumes/My Drive 2/game lab/.local/shot 3/phim/clip-3.mp4",
            "~/My Films/demo.mov",
            "/Users/me/Documents/Annual Report (final).pdf",
            "/Users/me/Music/Tom & Jerry - theme.mp3",
            "C:\\My Films\\demo.mp4",
            "d:/My Films/demo.mp4",
            "/Users/me/Phim/Bóng tối.mp4",
        ] {
            assert_eq!(found(&format!("xem `{path}` nhé")), [path], "{path}");
        }
        assert_eq!(
            found("`/Users/me/My Files/notes.md:12`"),
            ["/Users/me/My Files/notes.md"]
        );
    }

    #[test]
    fn commands_and_prose_with_spaces_are_not_mentions() {
        for span in [
            "cat /a/b.txt",
            "/bin/ls /tmp/a.txt",
            "/usr/bin/foo /etc/x.txt",
            "/usr/bin/python3 script.py",
            "/opt/venv/bin/python tools/run.py",
            "/tmp/run.sh input.txt",
            "/etc/a.conf and b.conf",
            "/tmp/tool/run --out x.txt",
            "/tmp/tool/run -o x.txt",
            "/tmp/my tool ~/x.txt",
            "/tmp/my tool ./x.txt",
            "/tmp/my tool ../x.txt",
            "/tmp/my list > out.txt",
            "/tmp/my list | head.txt",
            "/tmp/my list && rm x.txt",
            "/tmp/my list $HOME.txt",
            "C:\\tools\\x C:\\a.txt",
            "/review main.rs",
            "/ is the root, see a.txt",
            "//server/My Share/a.txt",
            "/Users/me/My Folder",
            "/Users/me/My Folder/build",
            "/Users/me/version 2.0",
            "src/My File.rs",
            "./My File.rs",
            "two words.txt",
            "see /tmp/My File.txt",
            "file:///tmp/My File.txt",
            "/Users/me/My Films/../secret.txt",
        ] {
            assert!(found(&format!("`{span}`")).is_empty(), "{span}");
        }
        assert!(!is_spaced_file_path("/tmp/a\tb/c d.txt"));
        assert!(!is_spaced_file_path("/tmp/plain.txt"));
    }

    #[test]
    fn links_to_paths_with_spaces_count_escaped_or_bracketed() {
        assert_eq!(
            found("[a](</Volumes/My Drive/films/demo.mp4>)"),
            ["/Volumes/My Drive/films/demo.mp4"]
        );
        assert_eq!(
            found("[a](/Volumes/My%20Drive/films/demo.mp4)"),
            ["/Volumes/My%20Drive/films/demo.mp4"]
        );
    }

    #[test]
    fn line_suffixes_and_trailing_punctuation_are_stripped() {
        assert_eq!(found("`src/a.rs:12`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs:12:3`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs#L12`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs#L12-L20`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs#L12C3`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs#L12C3-L20C5`"), ["src/a.rs"]);
        assert_eq!(found("`src/a.rs#L12-20`"), ["src/a.rs"]);
        assert_eq!(found("see ./notes/a.md."), ["./notes/a.md"]);
        assert_eq!(found("(see ~/x/a.md:7)."), ["~/x/a.md"]);
        assert_eq!(found("it is at /tmp/out.html, then"), ["/tmp/out.html"]);
    }

    #[test]
    fn known_extensionless_names_are_mentions_like_on_the_web() {
        assert_eq!(
            found("see `Makefile` and `docker/Dockerfile`"),
            ["Makefile", "docker/Dockerfile"]
        );
        assert_eq!(
            found("`LICENSE` `readme` `Gemfile:3`"),
            ["LICENSE", "readme", "Gemfile"]
        );
        assert!(found("the `Makefiles` and `build` words").is_empty());
    }

    #[test]
    fn markdown_links_count_unless_they_have_a_scheme() {
        assert_eq!(
            found("[the report](report.html) and [x](docs/a.md#L3)"),
            ["report.html", "docs/a.md"]
        );
        assert_eq!(
            found("[x](file:///tmp/a%20b.html)"),
            ["file:///tmp/a%20b.html"]
        );
        assert!(found("[x](https://example.com/a.html)").is_empty());
        assert!(found("[x](#section)").is_empty());
        assert!(found("[x](mailto:a@b.c)").is_empty());
        assert_eq!(found("[x](<my file.html>)"), ["my file.html"]);
    }

    #[test]
    fn bare_words_need_a_path_prefix() {
        assert_eq!(
            found("wrote ~/Documents/x/report.html today"),
            ["~/Documents/x/report.html"]
        );
        assert_eq!(
            found("wrote ./out.html and /tmp/a.md"),
            ["./out.html", "/tmp/a.md"]
        );
        assert!(found("wrote out.html and src/lib.rs").is_empty());
        assert!(found("see https://example.com/a/b.html").is_empty());
    }

    #[test]
    fn code_blocks_are_not_mentions() {
        let text = "```\ncat /etc/passwd\n`x.html`\n```\n\n    ~/indented/a.md\n\nok `real.md`";
        assert_eq!(found(text), ["real.md"]);
    }

    #[test]
    fn a_path_split_by_the_parser_is_one_mention() {
        assert_eq!(
            found("see ~/my_file_name_v2.md now"),
            ["~/my_file_name_v2.md"]
        );
    }

    #[test]
    fn duplicates_collapse_and_order_is_kept() {
        assert_eq!(found("`b.md` `a.md` `b.md`"), ["b.md", "a.md"]);
    }

    #[test]
    fn overlong_and_control_character_mentions_are_dropped() {
        let long = format!("`{}.md`", "a".repeat(2000));
        assert!(found(&long).is_empty());
    }
}
