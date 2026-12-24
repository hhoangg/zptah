//! The risk of a shell command: medium only when every part of it is understood and on the
//! known list, else high. It reads POSIX shell syntax; PowerShell and `cmd` are not on the list.
use super::{Risk, Scope};
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
struct Word {
    text: String,
    /// Holds an unquoted `*`, `?` or `[`.
    glob: bool,
    /// Holds no quote or escape, so a leading `NAME=` is an assignment.
    bare: bool,
}

#[derive(Default)]
struct Simple {
    words: Vec<Word>,
    redirects: Vec<Word>,
}

/// The commands of a line. `None` for what can not be judged: expansions, substitutions,
/// subshells, groups, here documents and unfinished quotes.
fn parse(line: &str) -> Option<Vec<Simple>> {
    let mut commands = Vec::new();
    let mut command = Simple::default();
    let mut word: Option<Word> = None;
    let mut redirect = false;
    let mut chars = line.chars().peekable();
    fn finish(word: &mut Option<Word>, command: &mut Simple, redirect: &mut bool) {
        if let Some(word) = word.take() {
            if std::mem::take(redirect) {
                command.redirects.push(word);
            } else {
                command.words.push(word);
            }
        }
    }
    fn current(word: &mut Option<Word>) -> &mut Word {
        word.get_or_insert_with(|| Word {
            bare: true,
            ..Word::default()
        })
    }
    // Only a `$` that ends its word is literal: shells differ on what else it starts, and a
    // line continuation can join it to a name.
    let literal_dollar = |next: Option<&char>, quoted: bool| match next {
        None => true,
        Some('"') => quoted,
        Some(c) => matches!(c, ' ' | '\t' | '\n'),
    };
    // A line continuation joins operators and names after they were read; none is accepted.
    if line.contains("\\\n") {
        return None;
    }
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => finish(&mut word, &mut command, &mut redirect),
            '\'' => {
                let word = current(&mut word);
                word.bare = false;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => word.text.push(c),
                    }
                }
            }
            '"' => {
                let word = current(&mut word);
                word.bare = false;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '`' => return None,
                        '$' if !literal_dollar(chars.peek(), true) => return None,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => word.text.push(c),
                            c => word.text.extend(['\\', c]),
                        },
                        c => word.text.push(c),
                    }
                }
            }
            '\\' => {
                let c = chars.next()?;
                let word = current(&mut word);
                word.bare = false;
                word.text.push(c);
            }
            '$' if !literal_dollar(chars.peek(), false) => return None,
            // zsh reads `=name` as the path of that program.
            '=' if word.is_none() => return None,
            '`' | '(' | ')' | '{' | '}' | '\r' => return None,
            '#' if word.is_none() => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '<' | '>' => {
                // `2>` names a stream, not a word.
                if word
                    .as_ref()
                    .is_some_and(|w| w.bare && w.text.chars().all(|c| c.is_ascii_digit()))
                {
                    word = None;
                }
                finish(&mut word, &mut command, &mut redirect);
                if redirect || (c == '<' && chars.peek() == Some(&'<')) {
                    return None;
                }
                if c == '>' && matches!(chars.peek(), Some('>' | '|')) {
                    chars.next();
                }
                if chars.next_if_eq(&'&').is_some() {
                    // `>&2` and `>&-` move a stream; `>&file` writes one.
                    let mut moved = false;
                    while chars.next_if(|c| c.is_ascii_digit() || *c == '-').is_some() {
                        moved = true;
                    }
                    if moved {
                        if chars.peek().is_some_and(|c| !" \t\n;&|<>".contains(*c)) {
                            return None;
                        }
                        continue;
                    }
                }
                // `>!` is zsh's forced write, so the file comes after.
                if matches!(chars.peek(), Some('(' | '!')) {
                    return None;
                }
                redirect = true;
            }
            '&' if chars.peek() == Some(&'>') => finish(&mut word, &mut command, &mut redirect),
            ';' | '&' | '|' | '\n' => {
                finish(&mut word, &mut command, &mut redirect);
                if redirect {
                    return None;
                }
                commands.push(std::mem::take(&mut command));
            }
            c => {
                let word = current(&mut word);
                word.glob |= matches!(c, '*' | '?' | '[');
                word.text.push(c);
            }
        }
    }
    finish(&mut word, &mut command, &mut redirect);
    if redirect {
        return None;
    }
    commands.push(command);
    commands.retain(|c| !c.words.is_empty() || !c.redirects.is_empty());
    (!commands.is_empty()).then_some(commands)
}

struct Run {
    scope: Scope,
    /// Every folder the line may be in: the start, and each one it changes to.
    bases: Vec<PathBuf>,
}

/// `text` as a command line run from `dir`, inside `root`.
pub(super) fn line(text: &str, root: &Path, dir: &Path) -> Risk {
    match Run::new(root, dir) {
        Some(mut run) => run.line(text, 0),
        None => Risk::High,
    }
}

/// An argument list run from `dir`, inside `root`.
pub(super) fn argv(words: &[&str], root: &Path, dir: &Path) -> Risk {
    let Some(mut run) = Run::new(root, dir) else {
        return Risk::High;
    };
    if let Some(script) = shell_script(words) {
        return run.line(script, 1);
    }
    let words = words
        .iter()
        .map(|text| Word {
            text: (*text).to_owned(),
            ..Word::default()
        })
        .collect::<Vec<_>>();
    level(run.command(&words, 0))
}

fn level(known: bool) -> Risk {
    if known {
        Risk::Medium
    } else {
        Risk::High
    }
}

/// The script of `bash -lc <script>` and the like, as Codex wraps its commands.
fn shell_script<'a>(words: &[&'a str]) -> Option<&'a str> {
    let [shell, flag, script] = words else {
        return None;
    };
    let known = [
        "sh",
        "bash",
        "zsh",
        "/bin/sh",
        "/bin/bash",
        "/bin/zsh",
        "/usr/bin/bash",
        "/usr/bin/zsh",
    ]
    .contains(shell);
    (known && matches!(*flag, "-c" | "-lc")).then_some(script)
}

/// Variables that change how output looks and nothing about what runs.
const HARMLESS_VARIABLES: [&str; 10] = [
    "CI",
    "FORCE_COLOR",
    "NO_COLOR",
    "LANG",
    "LC_ALL",
    "TZ",
    "NODE_ENV",
    "RUST_LOG",
    "RUST_BACKTRACE",
    "RUST_TEST_THREADS",
];

/// The flags a program may be given. Anything else makes the command high, so a flag that runs
/// a program, follows links or installs system wide needs no list of its own, nor do the
/// abbreviations and bundles of one.
struct Flags {
    /// Short flags without a value.
    short: &'static str,
    /// Short flags whose value is the rest of the word or the next one.
    valued: &'static str,
    /// Long flags, exactly as written, without `=value`.
    long: &'static [&'static str],
}

const fn flags(short: &'static str, valued: &'static str, long: &'static [&'static str]) -> Flags {
    Flags {
        short,
        valued,
        long,
    }
}

/// Commands that only read, write or remove the files they are given.
fn file_command(program: &str) -> Option<Flags> {
    Some(match program {
        "ls" => flags(
            "1aAbcCdfFghGiklmnopqrRsStTuUx@eO",
            "",
            &["--all", "--color", "--human-readable"],
        ),
        "cat" => flags("AbeEnstTuv", "", &[]),
        "head" | "tail" => flags("fFqrvz", "bcn", &["--bytes", "--lines"]),
        "wc" => flags("clLmw", "", &[]),
        "pwd" => flags("LP", "", &[]),
        "which" => flags("as", "", &[]),
        "sort" => flags(
            "bcCdfghiMmnRrsuVz",
            "kot",
            &["--ignore-case", "--numeric-sort", "--reverse", "--unique"],
        ),
        "uniq" => flags("cdiu", "fsw", &[]),
        "cut" => flags("nsz", "bcdf", &["--delimiter", "--fields"]),
        "tr" => flags("cCdsu", "", &[]),
        "diff" => flags(
            "abBcinNpqrstuwy",
            "U",
            &["--brief", "--color", "--recursive", "--unified"],
        ),
        "cmp" => flags("bls", "", &[]),
        "stat" => flags("Llnqrsx", "cft", &["--format"]),
        "file" => flags("bhiL", "", &["--mime-type"]),
        "du" => flags("acghkms", "d", &["--human-readable", "--max-depth"]),
        "df" => flags("ghHkmPT", "", &["--human-readable"]),
        "basename" => flags("az", "s", &[]),
        "dirname" => flags("z", "", &[]),
        "realpath" => flags("emqsz", "", &[]),
        "tree" => flags("adCDfFghinpsu", "ILoP", &[]),
        "grep" | "egrep" | "fgrep" => flags(
            "abcEFGhHiIlLnoPqrsvwxz",
            "ABCdDefm",
            &[
                "--after-context",
                "--before-context",
                "--color",
                "--context",
                "--count",
                "--exclude",
                "--exclude-dir",
                "--extended-regexp",
                "--files-with-matches",
                "--fixed-strings",
                "--ignore-case",
                "--include",
                "--line-number",
                "--max-count",
                "--no-messages",
                "--recursive",
                "--word-regexp",
            ],
        ),
        "rg" => flags(
            "cFhHiIlnNopPqsSuUvwx0.",
            "ABCdefgjmMrtT",
            &[
                "--color",
                "--context",
                "--count",
                "--files",
                "--files-with-matches",
                "--fixed-strings",
                "--glob",
                "--heading",
                "--hidden",
                "--ignore-case",
                "--json",
                "--line-number",
                "--max-count",
                "--max-depth",
                "--no-heading",
                "--no-ignore",
                "--smart-case",
                "--sort",
                "--type",
                "--type-not",
                "--word-regexp",
            ],
        ),
        "nl" => flags("p", "bdfhilnsvw", &[]),
        "column" => flags("tx", "cs", &[]),
        "jq" => flags(
            "cCeMnrRsS",
            "",
            &[
                "--arg",
                "--argjson",
                "--compact-output",
                "--raw-output",
                "--slurp",
                "--sort-keys",
            ],
        ),
        "mkdir" => flags("pv", "m", &[]),
        "touch" => flags("acm", "drt", &[]),
        "cp" => flags("afinprRv", "", &["--recursive"]),
        "mv" => flags("finv", "", &[]),
        "rm" => flags("dfiIrRv", "", &["--force", "--recursive"]),
        "rmdir" => flags("pv", "", &[]),
        _ => return None,
    })
}

/// Build, test and lint tools. They run the project's own code whatever their flags.
const TOOLS: [&str; 7] = [
    "tsc", "eslint", "prettier", "vitest", "jest", "pytest", "rustfmt",
];

/// A script or target name that sends something out or installs it system wide.
fn publishes(name: &str) -> bool {
    let name = name.to_lowercase();
    ["publish", "release", "deploy", "push", "upload", "install"]
        .iter()
        .any(|word| name.contains(word))
}

fn number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.')
}

impl Run {
    fn new(root: &Path, dir: &Path) -> Option<Self> {
        let scope = Scope::new(root)?;
        let dir = dir.canonicalize().ok()?;
        dir.starts_with(&scope.root).then(|| Self {
            scope,
            bases: vec![dir],
        })
    }

    fn line(&mut self, text: &str, depth: usize) -> Risk {
        let Some(commands) = parse(text) else {
            return Risk::High;
        };
        for command in &commands {
            if !command
                .redirects
                .iter()
                .all(|target| target.text == "/dev/null" || self.inside(&target.text, target.glob))
            {
                return Risk::High;
            }
            if command.words.is_empty() {
                continue;
            }
            if !self.command(&command.words, depth) {
                return Risk::High;
            }
        }
        Risk::Medium
    }

    fn inside(&self, text: &str, glob: bool) -> bool {
        self.bases
            .iter()
            .all(|base| self.scope.allows(base, text, glob))
    }

    /// Whether a word that names a file, or holds a value, stays inside.
    fn argument(&self, text: &str, glob: bool) -> bool {
        // `HEAD:.env` and `of=/dev/disk0`.
        self.inside(text, glob)
            && text
                .split_once([':', '='])
                .filter(|(before, _)| before.len() > 1)
                .is_none_or(|(_, after)| self.inside(after, glob))
    }

    /// Whether every flag is allowed and every other word, and value, stays inside.
    fn checked(&self, words: &[Word], allowed: &Flags) -> bool {
        let mut plain = false;
        words.iter().all(|word| {
            let text = word.text.as_str();
            if text == "-" || !text.starts_with('-') {
                return self.argument(text, word.glob);
            }
            if plain {
                return false;
            }
            if text == "--" {
                plain = true;
                return true;
            }
            if text.starts_with("--") {
                let (name, value) = text.split_once('=').unwrap_or((text, ""));
                return allowed.long.contains(&name)
                    && (value.is_empty() || self.argument(value, word.glob));
            }
            for (at, flag) in text.char_indices().skip(1) {
                if allowed.valued.contains(flag) {
                    let value = &text[at + flag.len_utf8()..];
                    return value.is_empty() || self.argument(value, word.glob);
                }
                if !flag.is_ascii_digit() && !allowed.short.contains(flag) {
                    return false;
                }
            }
            true
        })
    }

    /// The words of a build tool, whose flags are not listed: a value written into a flag is
    /// checked, and a path glued to a short flag is refused.
    fn tool(&self, words: &[Word]) -> bool {
        words.iter().all(|word| {
            let text = word.text.as_str();
            if !text.starts_with('-') {
                return self.argument(text, word.glob);
            }
            match text.split_once('=') {
                Some((_, value)) => value.is_empty() || self.argument(value, word.glob),
                None => text.starts_with("--") || !text.contains(['/', '\\', '~', '.']),
            }
        })
    }

    /// Whether one command is understood, known and stays inside.
    fn command(&mut self, words: &[Word], depth: usize) -> bool {
        let mut words = words;
        while let Some(first) = words.first() {
            match first.text.split_once('=') {
                Some((name, value))
                    if first.bare
                        && HARMLESS_VARIABLES.contains(&name)
                        && value
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_-.,:=".contains(c)) =>
                {
                    words = &words[1..];
                }
                _ => break,
            }
        }
        let Some((program, rest)) = words.split_first() else {
            return false;
        };
        if program.glob && program.text != "[" {
            return false;
        }
        let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        if let Some(script) = shell_script(&texts) {
            return depth == 0 && self.line(script, depth + 1) == Risk::Medium;
        }
        // Some builtins run a substitution that reaches them quoted, as in `test -v 'a[$(x)]'`.
        if texts.iter().any(|w| w.contains("$(") || w.contains('`')) {
            return false;
        }
        let args = &texts[1..];
        let program = program.text.as_str();
        match program {
            "true" | "false" => true,
            // Printing names no file; redirects are checked on their own. `printf -v` sets a
            // variable.
            "echo" => rest.iter().all(|w| !w.glob || self.argument(&w.text, true)),
            "printf" => {
                !args.iter().any(|a| a.starts_with("-v") || a.contains('['))
                    && rest.iter().all(|w| !w.glob || self.argument(&w.text, true))
            }
            "date" => args
                .iter()
                .all(|a| a.starts_with('+') || matches!(*a, "-u" | "-I" | "-R")),
            "sleep" => args
                .iter()
                .all(|a| number(a.strip_suffix(['s', 'm', 'h']).unwrap_or(a))),
            "[" | "test" => {
                !args.contains(&"-v")
                    && rest.iter().all(|w| {
                        matches!(w.text.as_str(), "[" | "]" | "!" | "=" | "!=")
                            || self.argument(&w.text, w.glob)
                    })
            }
            "time" => !rest.is_empty() && self.command(rest, depth),
            "timeout" => {
                let duration = args
                    .first()
                    .is_some_and(|d| number(d.strip_suffix(['s', 'm', 'h']).unwrap_or(d)));
                duration && rest.len() > 1 && self.command(&rest[1..], depth)
            }
            "cd" => self.cd(rest),
            "git" => self.git(rest),
            "find" => self.find(rest),
            // Only printing lines: a sed script can also write files and run commands.
            "sed" => {
                matches!(args, ["-n", script, files @ ..] if script.ends_with('p')
                    && script.chars().all(|c| c.is_ascii_digit() || ",$p".contains(c))
                    && files.iter().all(|f| !f.starts_with('-')))
                    && rest[2..].iter().all(|w| self.argument(&w.text, w.glob))
            }
            "cargo" => self.cargo(rest),
            "npm" | "pnpm" | "yarn" | "bun" => self.package_manager(program, rest),
            "node" => self.node(rest),
            "python" | "python3" => self.python(rest),
            "go" => self.go(rest),
            "make" | "just" => self.make(program, rest),
            // `jq` can print the environment.
            "jq" if args.iter().any(|a| a.to_lowercase().contains("env")) => false,
            "rm" | "rmdir" | "mv" => {
                file_command(program).is_some_and(|allowed| self.checked(rest, &allowed))
                    && self.spares_the_project(rest)
            }
            _ if TOOLS.contains(&program) => self.tool(rest),
            _ => file_command(program).is_some_and(|allowed| self.checked(rest, &allowed)),
        }
    }

    /// Whether no word removes or moves the whole project, by name or by `*`.
    fn spares_the_project(&self, words: &[Word]) -> bool {
        words.iter().filter(|w| !w.text.starts_with('-')).all(|w| {
            let path = Path::new(&w.text);
            let everything = w.glob
                && path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().chars().all(|c| "*?".contains(c)));
            let named = if everything {
                path.parent().map_or(".", |p| p.to_str().unwrap_or("."))
            } else {
                w.text.as_str()
            };
            let named = if named.is_empty() { "." } else { named };
            self.bases.iter().all(|base| {
                self.scope
                    .resolve(base, named, w.glob && !everything)
                    .is_some_and(|target| target != self.scope.root)
            })
        })
    }

    /// Shells follow `..` in a `cd` by the text, not through links, so both readings must stay
    /// inside.
    fn cd(&mut self, words: &[Word]) -> bool {
        let [target] = words else { return false };
        if target.glob || target.text.starts_with('-') || !self.inside(&target.text, false) {
            return false;
        }
        let path = Path::new(&target.text);
        let parents = path.components().any(|p| p == Component::ParentDir);
        let mut moved = Vec::new();
        for base in &self.bases {
            if parents {
                // As text, from the folder or, for an absolute target, from its root.
                let mut logical = base.clone();
                for part in path.components() {
                    match part {
                        Component::Prefix(_) | Component::RootDir => logical.push(part),
                        Component::Normal(name) => logical.push(name),
                        Component::ParentDir => {
                            logical.pop();
                        }
                        Component::CurDir => {}
                    }
                }
                if !logical.starts_with(&self.scope.root) {
                    return false;
                }
                moved.extend(logical.canonicalize().ok());
            }
            moved.extend(self.scope.resolve(base, &target.text, false));
        }
        moved.retain(|dir| dir.is_dir());
        if moved.iter().any(|dir| !dir.starts_with(&self.scope.root)) {
            return false;
        }
        if moved.is_empty() {
            return false;
        }
        for dir in moved {
            if !self.bases.contains(&dir) {
                self.bases.push(dir);
            }
        }
        self.bases.len() <= 32
    }

    fn find(&self, words: &[Word]) -> bool {
        words.iter().all(|word| {
            let text = word.text.as_str();
            let flag = text.len() > 1
                && text.starts_with('-')
                && !text[1..].chars().all(|c| c.is_ascii_digit());
            if flag {
                matches!(
                    text,
                    "-a" | "-empty"
                        | "-iname"
                        | "-ipath"
                        | "-iregex"
                        | "-maxdepth"
                        | "-mindepth"
                        | "-mmin"
                        | "-mtime"
                        | "-name"
                        | "-newer"
                        | "-not"
                        | "-o"
                        | "-path"
                        | "-print"
                        | "-print0"
                        | "-prune"
                        | "-regex"
                        | "-size"
                        | "-type"
                )
            } else {
                self.argument(text, word.glob)
            }
        })
    }

    fn cargo(&self, words: &[Word]) -> bool {
        const ALLOWED: Flags = flags(
            "qrv",
            "DWAEFjp",
            &[
                "--all",
                "--all-features",
                "--all-targets",
                "--bench",
                "--benches",
                "--bin",
                "--bins",
                "--check",
                "--color",
                "--doc",
                "--example",
                "--examples",
                "--exclude",
                "--features",
                "--format-version",
                "--frozen",
                "--jobs",
                "--lib",
                "--locked",
                "--manifest-path",
                "--message-format",
                "--no-default-features",
                "--no-deps",
                "--no-fail-fast",
                "--offline",
                "--package",
                "--profile",
                "--quiet",
                "--release",
                "--target",
                "--target-dir",
                "--test",
                "--tests",
                "--verbose",
                "--workspace",
            ],
        );
        let mut words = words;
        while words.first().is_some_and(|w| {
            w.text.starts_with('+')
                || matches!(w.text.as_str(), "-q" | "--quiet" | "--locked" | "-v")
        }) {
            words = &words[1..];
        }
        let Some((sub, rest)) = words.split_first() else {
            return false;
        };
        let rest = match sub.text.as_str() {
            "nextest" => match rest.split_first() {
                Some((mode, rest)) if matches!(mode.text.as_str(), "run" | "list") => rest,
                _ => return false,
            },
            "build" | "b" | "check" | "c" | "test" | "t" | "clippy" | "fmt" | "run" | "r"
            | "doc" | "d" | "bench" | "tree" | "metadata" | "clean" | "ncheck" | "ntest"
            | "nclippy" | "nbuild" | "nrun" => rest,
            _ => return false,
        };
        // After `--` the words go to the compiler, the test binary or the program.
        let split = rest
            .iter()
            .position(|w| w.text == "--")
            .unwrap_or(rest.len());
        let (own, passed) = rest.split_at(split);
        self.checked(own, &ALLOWED) && self.tool(passed.get(1..).unwrap_or_default())
    }

    fn package_manager(&self, program: &str, words: &[Word]) -> bool {
        // Skips the flags before a subcommand or script name. `None` for one not listed.
        let skip = |mut words: &'_ [Word]| -> Option<usize> {
            let total = words.len();
            loop {
                let Some(word) = words.first() else {
                    return Some(total);
                };
                let text = word.text.as_str();
                // npm has no `--filter`: it would install the value as a package.
                let valued = matches!(text, "--prefix" | "--workspace")
                    || (matches!(text, "--filter" | "-F") && program != "npm")
                    || (text == "-w" && program == "npm");
                if valued {
                    let value = words.get(1)?;
                    if !self.argument(&value.text, value.glob) {
                        return None;
                    }
                    words = &words[2..];
                } else if matches!(
                    text,
                    "-r" | "--recursive"
                        | "-s"
                        | "--silent"
                        | "--if-present"
                        | "--frozen-lockfile"
                        | "--ignore-scripts"
                        | "--no-audit"
                        | "--no-fund"
                ) || (text == "-w" && program == "pnpm")
                {
                    words = &words[1..];
                } else if text.starts_with('-') && text != "--" {
                    return None;
                } else {
                    return Some(total - words.len());
                }
            }
        };
        let Some(start) = skip(words) else {
            return false;
        };
        let Some((sub, rest)) = words[start..].split_first() else {
            return false;
        };
        // What follows a script name belongs to the script; `bun run` also runs system
        // programs, so only usual script names are taken from it.
        const SCRIPTS: [&str; 8] = [
            "test",
            "lint",
            "build",
            "typecheck",
            "format",
            "check",
            "dev",
            "start",
        ];
        match sub.text.as_str() {
            // Installing a named package fetches and runs code the project does not list.
            "install" | "i" | "ci" => skip(rest) == Some(rest.len()),
            "run" | "run-script" => {
                let Some(at) = skip(rest) else {
                    return false;
                };
                rest.get(at).is_none_or(|script| {
                    let name = script.text.as_str();
                    !name.starts_with('-')
                        && !publishes(name)
                        && (program != "bun" || SCRIPTS.contains(&name))
                        && self.tool(&rest[at + 1..])
                })
            }
            "ls" | "list" | "outdated" => self.tool(rest),
            "test" | "t" | "lint" | "build" | "start" => self.tool(rest),
            "typecheck" | "format" | "check" | "dev" => program != "npm" && self.tool(rest),
            _ => false,
        }
    }

    fn node(&self, words: &[Word]) -> bool {
        let mut words = words;
        let mut alone = false;
        while let Some(word) = words.first() {
            match word.text.as_str() {
                "--test" | "--version" | "-v" => alone = true,
                "--no-warnings"
                | "--trace-warnings"
                | "--enable-source-maps"
                | "--experimental-strip-types" => {}
                flag if flag.starts_with('-') => return false,
                _ => break,
            }
            words = &words[1..];
        }
        // Without a script Node reads one from its input.
        (alone || !words.is_empty()) && self.tool(words)
    }

    fn python(&self, words: &[Word]) -> bool {
        let mut words = words;
        while words
            .first()
            .is_some_and(|w| matches!(w.text.as_str(), "-u" | "-B" | "-I" | "-E" | "-s"))
        {
            words = &words[1..];
        }
        match words.first().map(|w| w.text.as_str()) {
            Some("--version" | "-V") => words.len() == 1,
            Some("-m") => {
                words.get(1).is_some_and(|module| {
                    matches!(
                        module.text.as_str(),
                        "pytest"
                            | "unittest"
                            | "mypy"
                            | "ruff"
                            | "black"
                            | "compileall"
                            | "json.tool"
                    )
                }) && self.tool(&words[2..])
            }
            // Inline code (`-c`) and code read from input can not be judged.
            Some(script) => !script.starts_with('-') && self.tool(words),
            None => false,
        }
    }

    fn go(&self, words: &[Word]) -> bool {
        let Some((sub, mut rest)) = words.split_first() else {
            return false;
        };
        match sub.text.as_str() {
            "build" | "test" | "vet" | "fmt" | "run" | "list" | "version" => {}
            "mod" => match rest.split_first() {
                Some((mode, more))
                    if matches!(mode.text.as_str(), "tidy" | "download" | "verify") =>
                {
                    rest = more;
                }
                _ => return false,
            },
            _ => return false,
        }
        rest.iter().all(|word| {
            let text = word.text.as_str();
            if let Some(flag) = text.strip_prefix('-') {
                // Go takes one or two dashes; `-exec` and `-toolexec` run programs.
                let (name, value) = flag
                    .trim_start_matches('-')
                    .split_once('=')
                    .unwrap_or((flag.trim_start_matches('-'), ""));
                matches!(
                    name,
                    "v" | "race"
                        | "run"
                        | "count"
                        | "cover"
                        | "timeout"
                        | "short"
                        | "bench"
                        | "tags"
                        | "o"
                        | "json"
                        | "failfast"
                        | "p"
                        | "n"
                ) && (value.is_empty() || self.argument(value, word.glob))
            } else {
                // `name@version` fetches code.
                !text.contains('@') && self.argument(text, word.glob)
            }
        })
    }

    fn make(&mut self, program: &str, words: &[Word]) -> bool {
        let mut words = words;
        while let Some((word, rest)) = words.split_first() {
            words = rest;
            let text = word.text.as_str();
            match text {
                "-s" | "-k" | "-B" | "-q" => {}
                "-j" => {
                    if words.first().is_some_and(|w| number(&w.text)) {
                        words = &words[1..];
                    }
                }
                _ if text.strip_prefix("-j").is_some_and(number) => {}
                "-C" if program == "make" => {
                    let Some((dir, rest)) = words.split_first() else {
                        return false;
                    };
                    if !self.cd(std::slice::from_ref(dir)) {
                        return false;
                    }
                    words = rest;
                }
                // Only plain target names: variables and other flags can run anything.
                _ => {
                    if text.starts_with('-')
                        || text.contains(['=', '$', ':', '('])
                        || publishes(text)
                        || !self.argument(text, word.glob)
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn git(&mut self, mut words: &[Word]) -> bool {
        loop {
            match words.first().map(|w| w.text.as_str()) {
                Some("--no-pager" | "-P") => words = &words[1..],
                Some("-C") => {
                    let Some(dir) = words.get(1) else {
                        return false;
                    };
                    if dir.glob || !self.inside(&dir.text, false) {
                        return false;
                    }
                    let moved: Vec<PathBuf> = self
                        .bases
                        .iter()
                        .filter_map(|base| self.scope.resolve(base, &dir.text, false))
                        .collect();
                    self.bases.extend(moved);
                    if self.bases.len() > 32 {
                        return false;
                    }
                    words = &words[2..];
                }
                // `-c`, `--git-dir` and the like change what Git runs or where.
                Some(flag) if flag.starts_with('-') => return false,
                _ => break,
            }
        }
        let Some((sub, rest)) = words.split_first() else {
            return false;
        };
        let sub = sub.text.as_str();
        let args: Vec<&str> = rest.iter().map(|w| w.text.as_str()).collect();
        let bare: Vec<&str> = args
            .iter()
            .copied()
            .filter(|a| !a.starts_with('-'))
            .collect();
        const READ: &[&str] = &[
            "--abbrev-ref",
            "--all",
            "--author",
            "--branch",
            "--cached",
            "--color",
            "--count",
            "--decorate",
            "--exclude-standard",
            "--first-parent",
            "--follow",
            "--format",
            "--graph",
            "--ignore-all-space",
            "--ignore-space-change",
            "--ignored",
            "--is-inside-work-tree",
            "--max-count",
            "--merges",
            "--name-only",
            "--name-status",
            "--no-color",
            "--no-ext-diff",
            "--no-merges",
            "--no-patch",
            "--no-textconv",
            "--numstat",
            "--oneline",
            "--others",
            "--patch",
            "--porcelain",
            "--pretty",
            "--reverse",
            "--short",
            "--shortstat",
            "--show-current",
            "--show-toplevel",
            "--since",
            "--staged",
            "--stat",
            "--summary",
            "--unified",
            "--until",
            "--untracked-files",
            "--verify",
            "--word-diff",
        ];
        // `O` opens matches in a program, so it is left out.
        const READ_SHORT: &str = "abcdefghilmnpqrstuvwxzBEFHLMPRSUW";
        let allowed = match sub {
            "status" | "diff" | "log" | "show" | "rev-parse" | "ls-files" | "blame"
            | "describe" | "merge-base" | "cat-file" | "shortlog" | "rev-list" | "for-each-ref"
            | "grep" => flags(READ_SHORT, "", READ),
            "init" => flags("q", "", &["--quiet"]),
            "add" => flags(
                "AnNpuv",
                "",
                &[
                    "--all",
                    "--dry-run",
                    "--intent-to-add",
                    "--patch",
                    "--update",
                ],
            ),
            "mv" => flags("knv", "", &[]),
            "rm" => flags("nqr", "", &["--cached"]),
            "commit" => flags(
                "aqsv",
                "",
                &[
                    "--all",
                    "--allow-empty",
                    "--amend",
                    "--no-edit",
                    "--no-verify",
                    "--quiet",
                    "--signoff",
                ],
            ),
            "merge" => flags(
                "qv",
                "",
                &[
                    "--continue",
                    "--ff-only",
                    "--no-edit",
                    "--no-ff",
                    "--squash",
                ],
            ),
            "cherry-pick" | "revert" => flags("x", "", &["--continue", "--no-edit"]),
            "fetch" => flags(
                "pqtv",
                "",
                &["--all", "--prune", "--quiet", "--tags", "--verbose"],
            ),
            "pull" => flags(
                "qrv",
                "",
                &["--ff-only", "--no-rebase", "--quiet", "--rebase"],
            ),
            "branch" => flags(
                "alrv",
                "",
                &[
                    "--all",
                    "--contains",
                    "--format",
                    "--list",
                    "--merged",
                    "--no-merged",
                    "--remotes",
                    "--show-current",
                    "--sort",
                ],
            ),
            "tag" => flags(
                "aln",
                "",
                &["--annotate", "--contains", "--list", "--merged", "--sort"],
            ),
            "switch" => flags("cq", "", &["--create", "--quiet"]),
            "checkout" => flags("bq", "", &["--quiet"]),
            "reset" => flags("q", "", &["--mixed", "--quiet", "--soft"]),
            "stash" => flags(
                "kpqu",
                "",
                &["--include-untracked", "--keep-index", "--patch", "--stat"],
            ),
            // Only these forms: any of them can be followed by a write.
            "remote" => {
                return matches!(args.as_slice(), [] | ["-v"])
                    || matches!(args.as_slice(), ["show" | "get-url", name] if !name.starts_with('-'));
            }
            "worktree" => return args.first() == Some(&"list") && args.len() <= 2,
            // `push`, `clean`, `restore`, `rebase`, `config` and what is not known.
            _ => return false,
        };
        let known = match sub {
            "grep" => !args.iter().any(|a| a.starts_with('-') && a.contains('O')),
            // A configured remote only: a URL or a refspec can bring in or overwrite anything.
            "fetch" | "pull" => !args.iter().any(|a| a.contains(':')),
            // Only a new branch: a name may be a file, a deleted one or a pattern, and then
            // its changes are discarded.
            "checkout" => matches!(args.as_slice(), ["-b", ..] | ["-q", "-b", ..]),
            "stash" => matches!(
                bare.first(),
                None | Some(&("push" | "pop" | "apply" | "list" | "show"))
            ),
            _ => true,
        };
        if !known {
            return false;
        }
        // The words after `-m` are free text, not a path.
        let text_flag = matches!(sub, "commit" | "tag" | "merge" | "stash");
        let mut kept = Vec::new();
        let mut skip = false;
        for word in rest {
            let text = word.text.as_str();
            if std::mem::take(&mut skip) {
                continue;
            }
            if text_flag && matches!(text, "-m" | "-am" | "--message") {
                skip = true;
            } else if !(text_flag && text.starts_with("--message=")) {
                kept.push(Word {
                    text: text.to_owned(),
                    glob: word.glob,
                    bare: word.bare,
                });
            }
        }
        self.checked(&kept, &allowed)
    }
}
