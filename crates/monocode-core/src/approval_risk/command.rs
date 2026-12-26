//! The short list of commands judged `medium`. Every other command is `high`.
//!
//! This is not a shell parser and must not grow into one. A line is split at spaces, and any
//! word with a character outside [`plain`] makes the whole line `high`: no quotes, expansions,
//! patterns or redirects are read. The only exceptions are written out exactly: a trailing
//! `2>&1`, the `zsh -lc '…'` wrapper an agent adds, and [`commit_message`].

use super::{holds_secret, network, Risk, Scope};
use std::path::{Path, PathBuf};

/// A longer line is not read.
const LINE_MAX: usize = 8 * 1024;

/// What a listed command does to the files of the project.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Does {
    /// Reads them.
    Reads,
    /// Runs the project's code, or changes only Git's own records.
    Runs,
    /// Creates, changes or removes files. Not allowed on a line with another command.
    Writes,
}

/// A command line run in `dir`, a folder of the project at `root`.
pub(super) fn line(text: &str, root: &Path, dir: &Path) -> Risk {
    judge(root, dir, |scope, dir| {
        text.len() <= LINE_MAX && scope.line(unwrap_shell(text), dir)
    })
}

/// A command given as its program and arguments.
pub(super) fn argv(words: &[&str], root: &Path, dir: &Path) -> Risk {
    judge(root, dir, |scope, dir| {
        if words.iter().map(|word| word.len() + 1).sum::<usize>() > LINE_MAX {
            return false;
        }
        match words {
            [shell, "-c" | "-lc", script] if is_shell(shell) => scope.line(script, dir),
            _ => words.iter().all(|word| plain(word)) && scope.part(words, dir).is_some(),
        }
    })
}

fn judge(root: &Path, dir: &Path, listed: impl FnOnce(&Scope, &Path) -> bool) -> Risk {
    let Some(scope) = Scope::new(root) else {
        return Risk::High;
    };
    if network(&dir.to_string_lossy()) {
        return Risk::High;
    }
    match dir.canonicalize() {
        Ok(dir) if dir.starts_with(&scope.root) && listed(&scope, &dir) => Risk::Medium,
        _ => Risk::High,
    }
}

fn is_shell(program: &str) -> bool {
    let name = program
        .strip_prefix("/bin/")
        .or_else(|| program.strip_prefix("/usr/bin/"))
        .unwrap_or(program);
    matches!(name, "bash" | "zsh" | "sh")
}

/// The script of `zsh -lc 'script'`, which is how Codex words a command; else the line itself.
/// Unwrapped once only.
fn unwrap_shell(line: &str) -> &str {
    let script = || {
        let (shell, rest) = line.split_once(' ')?;
        let rest = rest
            .strip_prefix("-lc ")
            .or_else(|| rest.strip_prefix("-c "))?;
        let inner = rest.strip_prefix('\'')?.strip_suffix('\'')?;
        (is_shell(shell) && !inner.contains('\'')).then_some(inner)
    };
    script().unwrap_or(line)
}

/// A word that every shell passes on as written.
fn plain(word: &str) -> bool {
    let bytes = word.as_bytes();
    // zsh reads `=name` as the path of a program, PowerShell `@name` as a list.
    if bytes.is_empty() || matches!(bytes[0], b'=' | b'@') {
        return false;
    }
    bytes.iter().enumerate().all(|(at, byte)| match byte {
        b'-' | b'_' | b'.' | b'/' | b':' | b'=' | b',' | b'@' | b'+' => true,
        // Only as in `HEAD~2` or `HEAD^`.
        b'~' | b'^' => {
            at > 0
                && (bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'~' | b'^'))
                && bytes
                    .get(at + 1)
                    .is_none_or(|next| next.is_ascii_digit() || matches!(next, b'~' | b'^'))
        }
        byte => byte.is_ascii_alphanumeric(),
    })
}

/// `git commit -m "message"` or Claude Code's `git commit -m "$(cat <<'EOF' … EOF\n)"`, alone
/// on the line.
///
/// Both put the message inside double quotes, so only `"`, `$`, a backtick or a backslash
/// could end it or run something, and none may appear. That holds even where an old shell
/// misreads where the here-document ends. A line starting `EOF` is refused, so nothing can
/// follow the here-document inside the `$( )`.
fn commit_message(line: &str) -> bool {
    let Some(quoted) = line
        .strip_prefix("git commit -m \"")
        .or_else(|| line.strip_prefix("git commit -am \""))
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return false;
    };
    let literal = |text: &str| !text.contains(['"', '$', '`', '\\', '\0']);
    if let Some(body) = quoted
        .strip_prefix("$(cat <<'EOF'\n")
        .and_then(|rest| rest.strip_suffix("\nEOF\n)"))
    {
        return literal(body)
            && !body
                .split('\n')
                .any(|line| line.trim_start().starts_with("EOF"));
    }
    // ASCII, since PowerShell also ends a string at a curly quote; `%` is for cmd.
    literal(quoted)
        && quoted.is_ascii()
        && !quoted.contains(['%', '\n', '\r'])
        && !quoted.is_empty()
}

/// Flags and operands of a command, against what it is allowed to take.
struct Args<'a> {
    operands: Vec<&'a str>,
    /// Each flag given, with its value.
    flags: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Args<'a> {
    /// `letters` are one-letter flags that may be bundled, `#` standing for `-20`; `long` are
    /// flags without a value and `valued` flags with one. `None` for any other flag.
    fn read(args: &[&'a str], letters: &str, long: &[&str], valued: &[&str]) -> Option<Self> {
        let mut read = Args {
            operands: Vec::new(),
            flags: Vec::new(),
        };
        let mut words = args.iter().copied();
        while let Some(word) = words.next() {
            if !word.starts_with('-') || word == "-" {
                read.operands.push(word);
            } else if long.contains(&word) {
                read.flags.push((word, None));
            } else if valued.contains(&word) {
                let value = words.next().filter(|value| !value.starts_with('-'))?;
                read.flags.push((word, Some(value)));
            } else if let Some((name, value)) = word
                .split_once('=')
                .filter(|(name, _)| name.starts_with("--") && valued.contains(name))
            {
                read.flags.push((name, Some(value)));
            } else {
                let bundle = &word[1..];
                let number = letters.contains('#') && bundle.bytes().all(|b| b.is_ascii_digit());
                let known = bundle.chars().all(|c| c != '#' && letters.contains(c));
                if bundle.is_empty() || !(number || known) {
                    return None;
                }
                read.flags.push((word, None));
            }
        }
        Some(read)
    }

    fn has_letter(&self, letter: char) -> bool {
        self.flags
            .iter()
            .any(|(flag, _)| !flag.starts_with("--") && flag[1..].contains(letter))
    }
}

/// A branch, remote, package or toolchain name.
fn name(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !word.contains("..")
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '@'))
}

/// Whether a package script is a test, build or lint and not named for something that can not
/// be taken back.
fn safe_script(script: &str) -> bool {
    let script = script.to_ascii_lowercase();
    let wanted = [
        "test",
        "tests",
        "build",
        "lint",
        "typecheck",
        "check",
        "fmt",
        "format",
    ];
    let refused = [
        "reset", "drop", "deploy", "release", "publish", "push", "clean", "wipe", "destroy",
        "purge", "delete", "remove", "migrate", "seed", "upload", "ship",
    ];
    script
        .split([':', '-', '_', '.'])
        .any(|part| wanted.contains(&part))
        && !refused.iter().any(|word| script.contains(word))
}

/// The `gh` commands that only read.
const GH_READS: [(&str, &str); 14] = [
    ("pr", "view"),
    ("pr", "checks"),
    ("pr", "list"),
    ("pr", "diff"),
    ("pr", "status"),
    ("issue", "view"),
    ("issue", "list"),
    ("issue", "status"),
    ("run", "view"),
    ("run", "list"),
    ("release", "view"),
    ("release", "list"),
    ("repo", "view"),
    ("workflow", "list"),
];

impl Scope {
    fn line(&self, line: &str, dir: &Path) -> bool {
        let line = line.trim_matches([' ', '\n', '\r']);
        if commit_message(line) {
            return !self.bare_repository(dir);
        }
        let words: Vec<&str> = line.split(' ').filter(|word| !word.is_empty()).collect();
        let mut dir = dir.to_path_buf();
        let mut words = words.as_slice();
        // `cd folder && …`, first only.
        if let ["cd", folder, "&&", rest @ ..] = words {
            match self.folder(&dir, folder) {
                Some(folder) => dir = folder,
                None => return false,
            }
            words = rest;
        }
        let parts: Vec<&[&str]> = words.split(|word| matches!(*word, "&&" | "|")).collect();
        let joined = parts.len() > 1;
        parts.into_iter().all(|mut part| {
            while let [rest @ .., "2>&1"] = part {
                part = rest;
            }
            part.iter().all(|word| plain(word))
                && self
                    .part(part, &dir)
                    .is_some_and(|does| !(joined && does == Does::Writes))
        })
    }

    /// A folder laid out as a bare repository brings its own Git configuration, which can
    /// run programs.
    fn bare_repository(&self, dir: &Path) -> bool {
        dir.ancestors()
            .take_while(|folder| folder.starts_with(&self.root))
            // Git also takes a `HEAD` that is a link to a branch not there yet.
            .any(|folder| folder.join("HEAD").symlink_metadata().is_ok())
    }

    /// A folder under the one `dir` names, to run commands in.
    fn folder(&self, dir: &Path, folder: &str) -> Option<PathBuf> {
        if !plain(folder) || folder.starts_with('-') || folder.split('/').any(|part| part == "..") {
            return None;
        }
        self.readable(dir, folder).filter(|path| path.is_dir())
    }

    /// One command with its arguments; `None` when it is not on the list.
    fn part(&self, words: &[&str], dir: &Path) -> Option<Does> {
        let (&program, args) = words.split_first()?;
        if args == ["--version"]
            && matches!(
                program,
                "cargo" | "gh" | "git" | "node" | "npm" | "pnpm" | "python3" | "rustc" | "yarn"
            )
        {
            return Some(Does::Reads);
        }
        let does = match program {
            "pwd" => args.is_empty().then_some(Does::Reads),
            "echo" | "which" => Some(Does::Reads),
            "ls" => self.reads(dir, Args::read(args, "1adhlrtARSFG", &[], &[])?),
            "cat" => self.reads(dir, Args::read(args, "bn", &[], &[])?),
            "head" | "tail" => self.reads(dir, head_args(args)?),
            "wc" => self.reads(dir, Args::read(args, "clmw", &[], &[])?),
            "grep" => self.search(
                dir,
                Args::read(args, "EFHchilnorsvw", &[], &["-A", "-B", "-C", "-m"])?,
                true,
            ),
            "rg" => self.search(
                dir,
                Args::read(
                    args,
                    "FSchilnosw",
                    &["--files", "--line-number"],
                    &["-A", "-B", "-C", "-m", "-t", "--type"],
                )?,
                false,
            ),
            "sed" => match args {
                ["-n", range, files @ ..] if print_range(range) => files
                    .iter()
                    .all(|file| !file.starts_with('-') && self.path(dir, file))
                    .then_some(Does::Reads),
                _ => None,
            },
            "find" => self.find(dir, args),
            "mkdir" => self.writes(dir, Args::read(args, "p", &[], &[])?),
            "touch" => self.writes(dir, Args::read(args, "", &[], &[])?),
            "rm" => self.remove(dir, Args::read(args, "frRv", &[], &[])?),
            "git" => self.git(dir, args),
            "gh" => gh(args),
            "cargo" => self.cargo(dir, args),
            "npm" | "pnpm" | "yarn" => self.package_script(dir, program, args),
            "npx" => self.tsc(dir, args),
            _ => None,
        }?;
        // In the home folder there is no project to keep a change inside.
        (!(self.broad && does == Does::Writes)).then_some(does)
    }

    fn path(&self, dir: &Path, word: &str) -> bool {
        // PowerShell reads `a,b` as two paths and `env:NAME` as a variable.
        !word.contains([',', ':']) && self.readable(dir, word).is_some()
    }

    fn reads(&self, dir: &Path, args: Args) -> Option<Does> {
        args.operands
            .iter()
            .all(|word| self.path(dir, word))
            .then_some(Does::Reads)
    }

    /// Whether a folder has a credential file in it, or more than is left to look through.
    fn secret_under(&self, folder: &Path) -> bool {
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                return true;
            };
            for entry in entries {
                let Ok(entry) = entry else { return true };
                let path = entry.path();
                let left = self.search_budget.get();
                if left == 0 || self.below(&path).is_none_or(|path| holds_secret(&path)) {
                    return true;
                }
                self.search_budget.set(left - 1);
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    folders.push(path);
                }
            }
        }
        false
    }

    /// `grep` and `rg`: a pattern, then paths.
    fn search(&self, dir: &Path, args: Args, grep: bool) -> Option<Does> {
        let files = args.flags.iter().any(|(flag, _)| *flag == "--files");
        let paths = args.operands.get(usize::from(!files)..)?;
        // `grep` reads hidden files such as `.env`: a folder is searched only with `-r`, and
        // only one below the root with no credential in it. Claude Code's `grep` also reads
        // the files of a folder without `-r`.
        if grep {
            let recursive = args.has_letter('r');
            let folders_clear = paths.iter().all(|path| {
                self.readable(dir, path).is_some_and(|path| {
                    !path.is_dir() || (recursive && path != self.root && !self.secret_under(&path))
                })
            });
            if !folders_clear || (recursive && paths.is_empty()) {
                return None;
            }
        }
        paths
            .iter()
            .all(|path| self.path(dir, path))
            .then_some(Does::Reads)
    }

    fn find(&self, dir: &Path, mut args: &[&str]) -> Option<Does> {
        while let [first, rest @ ..] = args {
            if first.starts_with('-') {
                break;
            }
            if !self.path(dir, first) {
                return None;
            }
            args = rest;
        }
        while let [flag, value, rest @ ..] = args {
            let known = match *flag {
                "-type" => matches!(*value, "f" | "d"),
                "-maxdepth" => value.bytes().all(|b| b.is_ascii_digit()),
                "-name" => true,
                _ => false,
            };
            if !known {
                return None;
            }
            args = rest;
        }
        args.is_empty().then_some(Does::Reads)
    }

    fn writes(&self, dir: &Path, args: Args) -> Option<Does> {
        let ok = !args.operands.is_empty()
            && args
                .operands
                .iter()
                .all(|path| !path.contains(',') && self.write_level(dir, path) < Risk::High);
        ok.then_some(Does::Writes)
    }

    /// `rm` of named files, and `rm -r` of build output only.
    fn remove(&self, dir: &Path, args: Args) -> Option<Does> {
        if args.has_letter('r') || args.has_letter('R') {
            let built = args.operands.iter().all(|path| {
                self.resolve(dir, path).is_some_and(|target| {
                    target.strip_prefix(&self.root).is_ok_and(|rest| {
                        rest.components().any(|part| {
                            matches!(
                                part.as_os_str().to_str(),
                                Some("target" | "dist" | "node_modules")
                            )
                        })
                    })
                })
            });
            if !built {
                return None;
            }
        }
        self.writes(dir, args)
    }

    fn git(&self, dir: &Path, mut args: &[&str]) -> Option<Does> {
        let mut dir = dir.to_path_buf();
        loop {
            match args {
                ["--no-pager", rest @ ..] => args = rest,
                ["-C", folder, rest @ ..] => {
                    dir = self.folder(&dir, folder)?;
                    args = rest;
                }
                _ => break,
            }
        }
        let (&command, args) = args.split_first()?;
        if self.bare_repository(&dir) {
            return None;
        }
        const SHOWN: [&str; 14] = [
            "--all",
            "--cached",
            "--check",
            "--decorate",
            "--graph",
            "--name-only",
            "--name-status",
            "--no-color",
            "--no-merges",
            "--numstat",
            "--oneline",
            "--reverse",
            "--staged",
            "--stat",
        ];
        match command {
            "status" => {
                let args = Args::read(args, "bs", &["--short", "--porcelain", "--branch"], &[])?;
                self.revisions(&dir, &args.operands)
            }
            "diff" | "log" | "show" => {
                let args = Args::read(
                    args,
                    "pw#",
                    &SHOWN,
                    &["-n", "--author", "--max-count", "--since"],
                )?;
                self.revisions(&dir, &args.operands)
            }
            "rev-parse" => {
                let long = ["--abbrev-ref", "--short", "--show-toplevel"];
                let args = Args::read(args, "", &long, &[])?;
                self.revisions(&dir, &args.operands)
            }
            "branch" => {
                let long = ["--list", "--show-current", "--merged", "--no-merged"];
                let args = Args::read(args, "arv", &long, &[])?;
                args.operands.is_empty().then_some(Does::Reads)
            }
            "remote" => (args.is_empty() || args == ["-v"]).then_some(Does::Reads),
            "stash" => (args == ["list"]).then_some(Does::Reads),
            // A remote by name, never a URL, a folder or a refspec.
            "fetch" => {
                let long = ["--all", "--prune", "--tags"];
                let args = Args::read(args, "pqt", &long, &[])?;
                let named = args.operands.first().is_none_or(|remote| {
                    !remote.contains('/') && args.operands.iter().all(|word| name(word))
                });
                named.then_some(Does::Runs)
            }
            "add" => {
                let args = Args::read(args, "Au", &["--all", "--update"], &[])?;
                args.operands
                    .iter()
                    .all(|path| self.path(&dir, path))
                    .then_some(Does::Runs)
            }
            // `--no-verify` and `-n` skip the hooks, and are not here.
            "commit" => match args {
                ["-m" | "-am", _] => Some(Does::Runs),
                _ => None,
            },
            // `git checkout name` also restores a file of that name, dropping its changes;
            // `git switch name` only takes a branch.
            "switch" => match args {
                [branch] if name(branch) => Some(Does::Writes),
                ["-c", branch] if name(branch) => Some(Does::Runs),
                _ => None,
            },
            "checkout" => match args {
                ["-b", branch] if name(branch) => Some(Does::Runs),
                _ => None,
            },
            _ => None,
        }
    }

    /// Revisions and paths of a Git command. Every side of a `:` is checked, since any of
    /// them can name the file, as in `HEAD:.env` and `:0:.env`.
    fn revisions(&self, dir: &Path, words: &[&str]) -> Option<Does> {
        words
            .iter()
            .flat_map(|word| word.split(':'))
            .filter(|side| !side.is_empty())
            // A stage number, as in `:0:path`.
            .filter(|side| !matches!(*side, "0" | "1" | "2" | "3"))
            .all(|side| self.path(dir, side))
            .then_some(Does::Reads)
    }

    fn cargo(&self, dir: &Path, mut args: &[&str]) -> Option<Does> {
        if let [toolchain, rest @ ..] = args {
            if let Some(toolchain) = toolchain.strip_prefix('+') {
                let simple = toolchain
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
                if toolchain.is_empty() || !simple {
                    return None;
                }
                args = rest;
            }
        }
        let (command, args) = match args {
            ["nextest", "run", rest @ ..] => ("test", rest),
            [command, rest @ ..] => (*command, rest),
            [] => return None,
        };
        if command == "clean" {
            return match args {
                [] => Some(Does::Writes),
                ["-p", package] if name(package) => Some(Does::Writes),
                _ => None,
            };
        }
        if !matches!(
            command,
            "build"
                | "check"
                | "clippy"
                | "fmt"
                | "test"
                | "tree"
                | "nbuild"
                | "ncheck"
                | "nclippy"
                | "ntest"
        ) {
            return None;
        }
        let split = args.iter().position(|word| *word == "--");
        let (own, passed) = match split {
            Some(at) => (&args[..at], &args[at + 1..]),
            None => (args, &[][..]),
        };
        let own = Args::read(
            own,
            "qv",
            &[
                "--all",
                "--all-features",
                "--all-targets",
                "--bins",
                "--check",
                "--frozen",
                "--lib",
                "--locked",
                "--no-default-features",
                "--no-fail-fast",
                "--no-run",
                "--offline",
                "--quiet",
                "--release",
                "--tests",
                "--verbose",
                "--workspace",
            ],
            &[
                "--bin",
                "--example",
                "--exclude",
                "--features",
                "--jobs",
                "--manifest-path",
                "--package",
                "--profile",
                "--test",
                "-F",
                "-j",
                "-p",
            ],
        )?;
        let inside = own.operands.iter().chain(passed).all(|word| {
            word.starts_with('-') || (below(word) && self.readable(dir, word).is_some())
        });
        let manifest_inside = own.flags.iter().all(|(flag, value)| {
            *flag != "--manifest-path" || value.is_some_and(|path| self.path(dir, path))
        });
        let passed_known = passed.iter().all(|word| {
            !word.starts_with('-')
                || matches!(
                    *word,
                    "--exact"
                        | "--ignored"
                        | "--include-ignored"
                        | "--list"
                        | "--nocapture"
                        | "--quiet"
                        | "--check"
                        | "-A"
                        | "-D"
                        | "-W"
                )
                || word.starts_with("--test-threads=")
        });
        // `cargo fmt -- file` rewrites that file.
        let formats_more = command == "fmt"
            && (!own.operands.is_empty() || passed.iter().any(|word| *word != "--check"));
        (inside && manifest_inside && passed_known && !formats_more).then_some(Does::Runs)
    }

    /// `npx tsc --noEmit`, with the project's own compiler: `npx` fetches one it does not find.
    fn tsc(&self, dir: &Path, args: &[&str]) -> Option<Does> {
        let (installed_only, args) = match args {
            ["--no-install", rest @ ..] => (true, rest),
            _ => (false, args),
        };
        let ["tsc", rest @ ..] = args else {
            return None;
        };
        let rest = Args::read(rest, "", &["--noEmit", "--pretty"], &["-p", "--project"])?;
        let checks_only = rest.operands.is_empty()
            && rest.flags.iter().any(|(flag, _)| *flag == "--noEmit")
            && rest
                .flags
                .iter()
                .all(|(_, value)| value.is_none_or(|path| self.path(dir, path)));
        let installed = dir
            .ancestors()
            .take_while(|folder| folder.starts_with(&self.root))
            .any(|folder| folder.join("node_modules/.bin/tsc").exists());
        (checks_only && (installed_only || installed)).then_some(Does::Runs)
    }
}

/// `head` and `tail` take `-n` and `-c` with a number, before the files. macOS reads anything
/// after the first file as another file.
fn head_args<'a>(args: &[&'a str]) -> Option<Args<'a>> {
    let read = Args::read(args, "q#", &[], &["-n", "-c"])?;
    let numbers = read.flags.iter().all(|(_, value)| {
        value.is_none_or(|n| {
            let n = n.strip_prefix('+').unwrap_or(n);
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
        })
    });
    let flags_first = args
        .iter()
        .skip(args.len() - read.operands.len())
        .eq(read.operands.iter());
    (numbers && flags_first).then_some(read)
}

/// Without `..`: a tool may read it from a folder above the one the command runs in.
fn below(word: &str) -> bool {
    !word.split('/').any(|part| part == "..")
}

/// `10p` or `10,20p`.
fn print_range(range: &str) -> bool {
    range.strip_suffix('p').is_some_and(|numbers| {
        numbers
            .split(',')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn gh(args: &[&str]) -> Option<Does> {
    let [group, command, rest @ ..] = args else {
        return None;
    };
    if !GH_READS.contains(&(*group, *command)) {
        return None;
    }
    // Not `--web`, and not `--jq` or `--template`, which can print the environment.
    Args::read(
        rest,
        "",
        &[
            "--comments",
            "--log",
            "--log-failed",
            "--name-only",
            "--patch",
            "--required",
            "--watch",
        ],
        &[
            "--author",
            "--base",
            "--branch",
            "--head",
            "--job",
            "--json",
            "--label",
            "--limit",
            "--repo",
            "--state",
            "--workflow",
            "-L",
            "-R",
        ],
    )?;
    Some(Does::Reads)
}

impl Scope {
    /// A test, build or lint script run through a package manager.
    fn package_script(&self, dir: &Path, manager: &str, mut args: &[&str]) -> Option<Does> {
        loop {
            match args {
                ["-s" | "--silent", rest @ ..] => args = rest,
                ["-r" | "--recursive", rest @ ..] if manager == "pnpm" => args = rest,
                ["--filter", package, rest @ ..] if manager == "pnpm" && name(package) => {
                    args = rest
                }
                ["-w" | "--workspace", package, rest @ ..] if manager == "npm" && name(package) => {
                    args = rest
                }
                _ => break,
            }
        }
        let rest = match args {
            ["test", rest @ ..] => rest,
            ["run", script, rest @ ..] if safe_script(script) => rest,
            // pnpm and yarn run a script by its name.
            [script, rest @ ..] if manager != "npm" && safe_script(script) => rest,
            _ => return None,
        };
        let split = rest.iter().position(|word| *word == "--");
        let (own, passed) = match split {
            Some(at) => (&rest[..at], &rest[at + 1..]),
            None => (rest, &[][..]),
        };
        let own = Args::read(
            own,
            "s",
            &["--if-present", "--silent", "--workspaces"],
            // To pnpm and yarn, and the script they pass it to, `-w` is something else.
            if manager == "npm" {
                &["-w", "--workspace"]
            } else {
                &[]
            },
        )?;
        let passed_known = passed.iter().chain(&own.operands).all(|word| {
            !word.starts_with('-') || matches!(*word, "--coverage" | "--run" | "--watch=false")
        });
        let workspaces = own.flags.iter().all(|(_, value)| value.is_none_or(name));
        // A script may rewrite the files it is given, and runs at its package's root.
        let inside = workspaces
            && passed.iter().chain(&own.operands).all(|word| {
                word.starts_with('-') || (below(word) && self.write_level(dir, word) < Risk::High)
            });
        (passed_known && inside).then_some(Does::Runs)
    }
}
