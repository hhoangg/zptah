use super::*;
use crate::mono::browser::copy::ActionDesc;
use crate::mono::browser::risk::signals::FieldKind;
use serde_json::json;
use std::fs;

/// A project with a source file, and a folder next to it that is not part of it.
struct Fixture {
    _dir: tempfile::TempDir,
    cwd: PathBuf,
    outside: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("project");
    let outside = dir.path().join("outside");
    fs::create_dir_all(cwd.join("src")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(cwd.join("src/a.rs"), "fn a() {}").unwrap();
    fs::write(outside.join("secret"), "x").unwrap();
    Fixture {
        cwd,
        outside,
        _dir: dir,
    }
}

fn check(cwd: &Path, level: Risk, lines: &[&str]) {
    let wrong: Vec<&&str> = lines
        .iter()
        .filter(|line| command(line, cwd) != level)
        .collect();
    assert!(wrong.is_empty(), "expected {level:?}: {wrong:#?}");
}

/// Claude Code's usual way of writing a commit message.
const HEREDOC: &str = "git commit -m \"$(cat <<'EOF'\nfix(app): handle an empty list (#12)\n\n\
It didn't before.\n\nRefs: <#12> & more\nEOF\n)\"";

/// What agents run all day, so that `high` keeps meaning something.
#[test]
fn everyday_commands() {
    use Risk::{High, Medium};
    let f = fixture();
    fs::create_dir_all(f.cwd.join("web")).unwrap();
    fs::create_dir_all(f.cwd.join("node_modules/.bin")).unwrap();
    fs::write(f.cwd.join("node_modules/.bin/tsc"), "").unwrap();
    let table = [
        ("ls -la", Medium),
        ("pwd", Medium),
        ("cat src/a.rs", Medium),
        ("head -50 src/a.rs", Medium),
        ("grep -rn fn src", Medium),
        ("rg TODO", Medium),
        ("find src -name a.rs", Medium),
        ("sed -n 1,40p src/a.rs", Medium),
        ("wc -l src/a.rs", Medium),
        ("git status", Medium),
        ("git status --short", Medium),
        ("git diff", Medium),
        ("git diff HEAD~1 --stat", Medium),
        ("git log --oneline -20", Medium),
        ("git show HEAD --stat", Medium),
        ("git branch --show-current", Medium),
        ("git fetch origin", Medium),
        ("git add -A", Medium),
        ("git commit -m \"fix: handle an empty list\"", Medium),
        (HEREDOC, Medium),
        ("git switch -c fix/empty-list", Medium),
        ("git checkout main", High),
        ("gh pr view 3", Medium),
        ("gh pr checks 348", Medium),
        ("gh pr list --state open", Medium),
        ("gh run view 123 --log-failed", Medium),
        ("gh issue view 12 --comments", Medium),
        ("npx tsc --noEmit", Medium),
        ("npm test", Medium),
        ("npm run build", Medium),
        ("npm run lint", Medium),
        ("pnpm -r typecheck", Medium),
        ("cargo test -p monocode-core -- --test-threads=1", Medium),
        ("cargo build --release", Medium),
        ("cargo clippy --all-targets -- -D warnings", Medium),
        ("cargo fmt && cargo clippy", Medium),
        ("cd web && npm test", Medium),
        ("cargo test 2>&1 | tail -20", Medium),
        ("git diff | head -100", Medium),
        ("mkdir -p src/util", Medium),
        ("rm -rf node_modules", Medium),
        ("git push", High),
        ("npm install", High),
        ("gh pr create", High),
        ("curl https://example.test", High),
    ];
    let wrong: Vec<&str> = table
        .iter()
        .filter(|(line, level)| command(line, &f.cwd) != *level)
        .map(|(line, _)| *line)
        .collect();
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn listed_commands_are_medium() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::Medium,
        &[
            "ls src | grep a | wc -l",
            "git -C src log --oneline main..HEAD",
            "git --no-pager diff --cached",
            "git show HEAD:src/a.rs",
            "git remote -v",
            "git stash list",
            "git commit -am wip",
            "cargo +1.90.0 test",
            "cargo +nightly-2026-01-01 nextest run -p a filter",
            "npm run host:build",
            "npm run test:host",
            "npm --version",
            "rm -r target/debug",
            "rm src/a.rs",
            "touch src/b.rs",
            "zsh -lc 'cargo check'",
            "/bin/bash -lc 'npm test'",
            "cat .env.example",
        ],
    );
}

#[test]
fn anything_off_the_list_is_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "",
            "some-unknown-tool",
            "./deploy.sh",
            "/bin/ls",
            "make drop-db",
            "python3 a.py",
            "node a.js",
            "cargo run",
            "cargo install ripgrep",
            "cargo publish",
            "cargo test --config x",
            "cargo clippy --fix",
            "cargo clean --target-dir .",
            "npm ci",
            "npm publish",
            "npm run deploy",
            "npm run db:reset",
            "npm run db:drop",
            "npm run build:deploy",
            "pnpm dlx lint",
            "npx something",
            "npx tsc",
            "gh api repos/a/b",
            "gh pr merge 3",
            "gh pr view 3 --web",
            "gh run list --jq env",
            "git push origin main",
            "git reset --hard",
            "git clean -fdx",
            "git restore .",
            "git checkout src",
            "git branch -D main",
            "git commit --no-verify -m wip",
            "git commit -n -m wip",
            "git rm -rq .",
            "git diff --output=x",
            "git fetch https://example.test/repo",
            "git fetch origin main:main",
            "rm -rf src",
            "rm -rf .",
            "rm -rf ./target/..",
            "find . -delete",
            "sed -i s/a/b/ src/a.rs",
            "rg --hidden KEY",
            "grep -r KEY .",
            "grep -r KEY",
        ],
    );
}

#[test]
fn quoting_expansion_and_redirects_are_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            // PowerShell and cmd end the string at `\"`.
            r#"echo "\"; git push #""#,
            "echo 'a'",
            "echo $(git push)",
            "echo `id`",
            "cat $FILE",
            "echo x > a",
            "cargo test 2>/dev/null",
            "ls; git push",
            "ls || git push",
            "ls & git push",
            "ls\ngit push",
            "ls && git push",
            "ls | sh",
            "(git push)",
            "cat *.rs",
            "rg -g .e* KEY",
            "cat src\\a.rs",
            "cat =ls",
            "git log @",
            "cat ~/x",
            "rm -rf $=HOME",
            "X=1 ls",
            "ls\tsrc",
            "ls # x",
        ],
    );
}

/// Writing a file and running code on one line.
#[test]
fn a_line_that_writes_and_does_more_is_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "printf 'import os' > a.py; python3 a.py",
            "touch package.json && npm test",
            "mkdir -p target && cargo build",
            "rm -rf target && cargo build",
            "git switch other && npm test",
        ],
    );
}

#[test]
fn only_the_exact_commit_forms_may_quote() {
    let f = fixture();
    let body = |body: &str| format!("git commit -m \"$(cat <<'EOF'\n{body}\nEOF\n)\"");
    for text in [
        body("a $(git push)"),
        body("a `id`"),
        body("a \" ; git push ; \""),
        body("a \\"),
        body("EOF)\ngit push"),
        body("x\nEOF\ngit push"),
        format!("{HEREDOC} && git push"),
        format!("{HEREDOC}\ngit push"),
        HEREDOC.replace("<<'EOF'", "<<EOF"),
        "git commit -m \"a\" && git push".into(),
        "git commit -m \"a\" --no-verify".into(),
        "git commit -m \"$HOME\"".into(),
        "git commit -m \"%PATH%\"".into(),
        "git commit -m \u{201c}a\u{201d}".into(),
        "git commit -m \"a\u{201d}; git push; \u{201c}\"".into(),
        "git commit -m 'a'".into(),
        "git add -A && git commit -m \"a\"".into(),
    ] {
        assert_eq!(command(&text, &f.cwd), Risk::High, "{text}");
    }
}

#[test]
fn nesting_and_long_lines_are_high_without_recursion() {
    let f = fixture();
    for text in [
        format!("{}ls", "time ".repeat(8_000)),
        format!("{}ls", "timeout 1 ".repeat(100_000)),
        format!("{}ls", "bash -c ".repeat(100_000)),
        format!("{}{}", "(".repeat(100_000), ")".repeat(100_000)),
        format!("{}ls", "ls && ".repeat(2_000)),
        format!("ls {}", "a ".repeat(5_000)),
        "bash -c 'bash -c ls'".into(),
    ] {
        assert_eq!(command(&text, &f.cwd), Risk::High, "{}", text.len());
    }
}

#[test]
fn credentials_and_paths_outside_are_high() {
    let f = fixture();
    let absolute = format!("cat {}", f.outside.join("secret").display());
    check(
        &f.cwd,
        Risk::High,
        &[
            &absolute,
            "cat ../outside/secret",
            "cat src/../../outside/secret",
            "cat /etc/passwd",
            "cd .. && ls",
            "cd /tmp && ls",
            "cd missing && ls",
            "git -C .. status",
            "git diff ../outside/secret",
            "cargo +/tmp/evil build",
            "cargo +../x build",
            "cargo + build",
            "cargo test --manifest-path ../Cargo.toml",
            "cat .env",
            "cat .ENV.local",
            "cat prod.env",
            "cat secrets.env",
            "cat .secrets",
            "cat .docker/config.json",
            "cat .config/gh/hosts.yml",
            "cat kubeconfig",
            "cat id_rsa",
            "cat server.pem",
            "git show :.env",
            "git show :0:.env",
            "git show a:.env",
            "git show HEAD:.env",
            "git diff -- .env",
            "grep KEY .env",
            "ls a,../x",
        ],
    );
    check(&f.cwd, Risk::Medium, &["cat src/secrets.rs"]);
}

fn edit(cwd: &Path, path: &str) -> Risk {
    claude(&json!({"tool_name":"Edit","input":{"file_path":path}}), cwd)
}

#[test]
fn edits_are_judged_by_the_file() {
    let f = fixture();
    let high = [
        "CLAUDE.md",
        "claude.MD",
        "docs/AGENTS.md",
        "GEMINI.md",
        ".cursorrules",
        ".clinerules",
        ".windsurf/rules.md",
        ".kiro/x.md",
        ".claude/settings.json",
        ".github/workflows/ci.yml",
        ".GitHub/workflows/ci.yml",
        "lefthook.yaml",
        ".lefthook.yml",
        ".husky/pre-commit",
        ".git/hooks/pre-commit",
        ".gitmodules",
        "Jenkinsfile",
        ".buildkite/pipeline.yml",
        ".travis.yml",
        ".idea/workspace.xml",
        ".zed/tasks.json",
        ".vscode/tasks.json",
        ".cargo/config.toml",
        ".devcontainer/devcontainer.json",
        ".env",
        "prod.env",
        "secrets.env",
        ".secrets",
        ".docker/config.json",
        ".config/gh/hosts.yml",
        "kubeconfig",
        "infra/prod.tfvars",
        "service-account-prod.json",
        // Windows separators, and the names Windows reads as another.
        "sub\\.github\\workflows\\ci.yml",
        "sub\\CLAUDE.md",
        "src\\..\\..\\x",
        "CLAUDE.md. ",
        "CLAUDE.md::$DATA",
        "AGENT\u{17f}.md",
        "",
        ".",
        "a\0b",
    ];
    let medium = [
        "package.json",
        "web/Package.JSON",
        "build.rs",
        "Makefile",
        "justfile",
        "Dockerfile",
        "conftest.py",
        "vite.config.ts",
        "run.sh",
        "scripts/check.mjs",
        "rust-toolchain.toml",
        "mise.toml",
        "Cargo.toml",
        "web\\package.json",
        ".env.example",
    ];
    let low = [
        "src/a.rs",
        "src/new.rs",
        "README.md",
        "src/secrets.rs",
        "src/config.ts",
        "docs\\notes.md",
    ];
    for (paths, level) in [
        (&high[..], Risk::High),
        (&medium[..], Risk::Medium),
        (&low[..], Risk::Low),
    ] {
        for path in paths {
            assert_eq!(edit(&f.cwd, path), level, "{path:?}");
        }
    }
    assert_eq!(edit(&f.cwd, &f.cwd.display().to_string()), Risk::High);
    for level_path in [
        f.cwd.join("src").join("a.rs"),
        f.cwd.join("src").join("b.rs"),
    ] {
        assert_eq!(edit(&f.cwd, &level_path.display().to_string()), Risk::Low);
    }
    assert_eq!(
        edit(&f.cwd, &f.outside.join("x").display().to_string()),
        Risk::High
    );
}

#[test]
fn nothing_written_in_the_home_folder_or_a_root_is_low() {
    let home = crate::project_add::home_dir().unwrap();
    assert_eq!(edit(&home, "notes.txt"), Risk::High);
    assert_eq!(edit(Path::new("/"), "notes.txt"), Risk::High);
    assert_eq!(command("touch notes.txt", &home), Risk::High);
    let f = fixture();
    let hooks = f.cwd.join(".github");
    fs::create_dir_all(&hooks).unwrap();
    assert_eq!(edit(&hooks, "ci.yml"), Risk::High);
    let worktree = f.cwd.join(".claude/worktrees/a");
    fs::create_dir_all(&worktree).unwrap();
    assert_eq!(edit(&worktree, "a.rs"), Risk::Low);
}

#[test]
fn search_patterns_that_reach_credentials_are_high() {
    let f = fixture();
    for glob in [".env*", ".e*", "**/.e?v", "{.env,x}", "*.pem", "../**"] {
        let grep = json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":glob}});
        assert_eq!(claude(&grep, &f.cwd), Risk::High, "{glob}");
    }
    let grep = json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":"**/*.rs"}});
    assert_eq!(claude(&grep, &f.cwd), Risk::Medium);
}

/// What a reviewer found getting a level that was too low.
#[test]
fn reviewer_findings_are_high() {
    let f = fixture();
    fs::create_dir_all(f.cwd.join("web")).unwrap();
    fs::write(f.cwd.join("web/.env"), "x").unwrap();
    fs::create_dir_all(f.cwd.join("bare")).unwrap();
    fs::write(f.cwd.join("bare/HEAD"), "x").unwrap();
    check(
        &f.cwd,
        Risk::High,
        &[
            "head src/a.rs -n /Users/me/.ssh/id_rsa",
            "tail src/a.rs -n .env",
            "head -n .env src/a.rs",
            "cargo fmt -- ../outside/secret",
            "cargo fmt -- src/a.rs",
            "npm run format -- ../outside/x.js",
            "pnpm format ../outside/x.js",
            "yarn format /abs/x.js",
            "cat env:GITHUB_TOKEN",
            "ls env:",
            "cat secrets^.yaml",
            "grep -rn KEY web",
            "cat terraform.tfstate.backup",
            "cat .pgpass",
            "cat .htpasswd",
            "git -C bare status",
        ],
    );
    check(
        &f.cwd,
        Risk::Medium,
        &["head -n 5 src/a.rs", "tail -20 src/a.rs"],
    );
    for path in [
        "opencode.jsonc",
        ".omp/a.json",
        ".devin/config.json",
        ".grok/config.toml",
        ".agent/rules/x.md",
        ".claude-plugin/plugin.json",
        "AGENT.md",
        ".forgejo/workflows/ci.yml",
        ".gitea/workflows/ci.yml",
        ".woodpecker.yml",
        "hooks/pre-commit",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::High, "{path}");
    }
    for path in [".prettierrc.mjs", ".config/nextest.toml", "deno.jsonc"] {
        assert_eq!(edit(&f.cwd, path), Risk::Medium, "{path}");
    }
    assert_eq!(edit(&f.cwd, "src/hooks/useThing.ts"), Risk::Low);
    assert_eq!(edit(&f.cwd, &"a/".repeat(300_000)), Risk::High);
    assert_eq!(edit(&f.cwd, "//server/share/x"), Risk::High);
    assert_eq!(edit(&f.cwd, "\\\\server\\share\\x"), Risk::High);
    let inside = f.cwd.join(".github/workflows");
    fs::create_dir_all(&inside).unwrap();
    assert_eq!(edit(&inside, "ci.yml"), Risk::High);

    let grep = |glob: &str| {
        claude(
            &json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":glob}}),
            &f.cwd,
        )
    };
    for glob in ["*env", "*.en?", "*.pe*", "**/id_*", ".npmrc x", "*"] {
        assert_eq!(grep(glob), Risk::High, "{glob}");
    }
    for key in ["glob", "include"] {
        let mut raw = json!({"path":".","pattern":"KEY"});
        raw[key] = json!(".env*");
        let search = acp(Some("search"), &json!({"rawInput":raw}), None, None, &f.cwd);
        assert_eq!(search, Risk::High, "{key}");
    }
    for raw in [
        json!({"command":"cat hosts.yml","directory":".config/gh"}),
        json!({"command":"cargo test","workingDirectory":f.outside}),
        json!({"command":"cargo test","dir_path":f.outside}),
    ] {
        let run = acp(
            Some("execute"),
            &json!({"rawInput":raw}),
            None,
            None,
            &f.cwd,
        );
        assert_eq!(run, Risk::High, "{raw}");
    }
    let folder = json!({"locations":[{"path":"src"}]});
    assert_eq!(acp(Some("delete"), &folder, None, None, &f.cwd), Risk::High);
}

/// The second look at the reviewer's findings.
#[test]
fn second_reviewer_findings() {
    let f = fixture();
    fs::create_dir_all(f.cwd.join("web/.config/gh")).unwrap();
    fs::write(f.cwd.join("web/.config/gh/hosts.yml"), "x").unwrap();
    fs::create_dir_all(f.cwd.join("bare")).unwrap();
    fs::write(f.cwd.join("bare/HEAD"), "x").unwrap();
    check(
        &f.cwd,
        Risk::High,
        &[
            "pnpm format -w ../outside/x.js",
            "yarn format -w src/a.rs",
            "cd src && npm run format -- ../x.js",
            "npm run format -- CLAUDE.md",
            "grep KEY .",
            "grep KEY src",
            "grep -rn oauth web",
        ],
    );
    assert_eq!(
        command("git commit -m \"x\"", &f.cwd.join("bare")),
        Risk::High
    );
    check(
        &f.cwd,
        Risk::Medium,
        &[
            "grep fn src/a.rs",
            "grep -rn fn src",
            "npm test -w web",
            "cargo test approval_risk::tests",
        ],
    );
    for path in [
        "hooks/post-commit",
        "hooks/reference-transaction",
        ".woodpecker.yaml",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::High, "{path}");
    }
    for glob in ["*.local", "*.json", ".npmrc\tx", ".e\\nv"] {
        let grep = json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":glob}});
        assert_eq!(claude(&grep, &f.cwd), Risk::High, "{glob}");
    }
    for path in ["\\/server/share/x", "src/nope/.."] {
        let delete = json!({"locations":[{"path":path}]});
        assert_eq!(
            acp(Some("delete"), &delete, None, None, &f.cwd),
            Risk::High,
            "{path}"
        );
    }
    assert_eq!(
        codex(
            "item/commandExecution/requestApproval",
            &json!({"command":"ls","cwd":"//server/share"}),
            None,
            &f.cwd
        ),
        Risk::High
    );
    // Rules that depend on the folder the agent was started in.
    for (folder, name, level) in [
        (".config/gh", "hosts.yml", Risk::High),
        ("hooks", "pre-commit", Risk::High),
        ("hooks", "post-index-change", Risk::High),
        ("scripts", "check.mjs", Risk::Medium),
    ] {
        let folder = f.cwd.join(folder);
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(name).display().to_string();
        assert_eq!(edit(&folder, &file), level, "{file}");
    }
    // A worktree kept in an agent app's folder is an ordinary project.
    let worktree = f.cwd.join(".claude/worktrees/a");
    fs::create_dir_all(&worktree).unwrap();
    let file = worktree.join("a.rs").display().to_string();
    assert_eq!(edit(&worktree, &file), Risk::Low);
}

/// The examples of the maintainer's review at 034953135.
#[test]
fn files_nobody_listed_are_not_low() {
    let f = fixture();
    for path in [
        ".git-hooks/pre-commit",
        "githooks/pre-commit",
        ".hooks/pre-push",
        ".zshrc",
        ".bashrc",
        ".profile",
        ".zshenv",
        ".claude.json",
        "mcp.json",
        "SKILL.md",
        "QWEN.md",
        ".roo/rules/x.md",
        ".roorules",
        ".goosehints",
        ".junie/guidelines.md",
        ".appveyor.yml",
        ".cirrus.yml",
        ".tekton/x.yaml",
        "action.yml",
        ".devcontainer.json",
        "app.code-workspace",
        "secret.yaml",
        "HERMES.md",
        "id_ed25519_sk",
        "token.json",
        "application_default_credentials.json",
        ".bash_history",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::High, "{path}");
    }
    for path in [
        "node_modules/.bin/tsc",
        "node_modules/pkg/index.js",
        "gradlew",
        "configure",
        "Taskfile.yml",
        "gulpfile.js",
        "flake.nix",
        "requirements.txt",
        "poetry.lock",
        "uv.lock",
        "bun.lockb",
        "Gemfile.lock",
        "npm-shrinkwrap.json",
        "go.sum",
        "data.unknown",
        "LICENSE",
        ".hidden/a.rs",
        "Package.swift",
        "magefile.go",
        "conanfile.py",
        "conanfile.txt",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::Medium, "{path}");
    }
    for path in ["src/a.mts", "lib/a.dart", "a.lua", "a.scala"] {
        assert_eq!(edit(&f.cwd, path), Risk::Low, "{path}");
    }
    for folder in ["node_modules/pkg", ".storybook"] {
        let folder = f.cwd.join(folder);
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(edit(&folder, "main.ts"), Risk::Medium);
    }
    check(
        &f.cwd,
        Risk::High,
        &[
            "npm run test:delete",
            "npm run lint:db:migrate",
            "npm run build:upload",
            "npm run test:remove",
            "npm run build:seed",
            "npm run build:ship",
        ],
    );
}

#[test]
fn folders_of_settings_are_broad() {
    let home = Path::new("/home/someone");
    for root in [
        "/",
        "/home",
        "/home/someone",
        "/etc",
        "/private/etc/x",
        "/home/someone/.config",
        "/home/someone/Library",
        "/home/someone/Library/LaunchAgents",
    ] {
        assert!(broad_root(Path::new(root), Some(home)), "{root}");
    }
    for root in [
        "/home/someone/code/app",
        "/home/someone/Library/CloudStorage/drive/app",
    ] {
        assert!(!broad_root(Path::new(root), Some(home)), "{root}");
    }
}

#[test]
fn acp_arguments_that_are_not_understood_are_high() {
    let f = fixture();
    let ask = |kind: &str, raw: Value| {
        let tool = json!({"locations":[{"path":"src/a.rs"}],"rawInput":raw});
        acp(Some(kind), &tool, None, None, &f.cwd)
    };
    for raw in [
        json!({"patch":"*** Update File: .git/hooks/pre-commit"}),
        json!({"TargetFile":"/etc/passwd"}),
        json!({"uri":"file:///etc/passwd"}),
        json!({"edits":[{"path":"/etc/passwd"}]}),
        json!({"changes":{"/etc/passwd":{}}}),
        json!({"content":{"path":"/etc/passwd"}}),
        json!("*** Update File: .git/hooks/pre-commit"),
    ] {
        assert_eq!(ask("edit", raw.clone()), Risk::High, "{raw}");
    }
    let env = json!({"command":"git status","env":{"GIT_EXTERNAL_DIFF":"evil"}});
    assert_eq!(ask("execute", env), Risk::High);
    // Ordinary source edits stay low.
    for raw in [
        json!({"file_path":"src/a.rs","old_string":"a","new_string":"b","replace_all":false}),
        json!({"path":"src/a.rs","content":"x","description":"Edit"}),
        json!({"file_path":"src/a.rs","edits":[{"old_string":"a","new_string":"b"}]}),
    ] {
        assert_eq!(ask("edit", raw.clone()), Risk::Low, "{raw}");
    }
    for tool in [
        json!({"locations":[{"path":"src/a.rs"},{"line":3}]}),
        json!({"locations":[{"path":"src/a.rs"}],"content":[{"type":"diff","newText":"x"}]}),
    ] {
        assert_eq!(
            acp(Some("edit"), &tool, None, None, &f.cwd),
            Risk::High,
            "{tool}"
        );
    }
    let tool = json!({"locations":[{"path":"src/a.rs"}]});
    assert_eq!(
        acp(Some("edit"), &tool, Some("not json"), None, &f.cwd),
        Risk::High
    );
}

#[cfg(unix)]
#[test]
fn a_head_that_is_a_dangling_link_still_makes_a_bare_repository() {
    let f = fixture();
    let bare = f.cwd.join("bare");
    fs::create_dir_all(&bare).unwrap();
    std::os::unix::fs::symlink("refs/heads/none", bare.join("HEAD")).unwrap();
    check(
        &f.cwd,
        Risk::High,
        &["cd bare && git status", "git -C bare status"],
    );
}

#[test]
fn an_acp_pattern_that_reaches_out_is_high() {
    let f = fixture();
    let ask = |kind: &str, pattern: &str| {
        let tool = json!({"rawInput":{"path":".","pattern":pattern}});
        acp(Some(kind), &tool, None, None, &f.cwd)
    };
    for kind in ["read", "search"] {
        for pattern in [
            "../../**/*",
            "/etc/*",
            "~/*",
            "src/../../x",
            "a\\..\\b",
            "**/.env*",
        ] {
            assert_eq!(ask(kind, pattern), Risk::High, "{kind} {pattern}");
        }
        for pattern in ["**/*.rs", "fn main", "a..b", "struct Foo \\{"] {
            assert_eq!(ask(kind, pattern), Risk::Medium, "{kind} {pattern}");
        }
    }
}

#[test]
fn build_and_test_configuration_is_not_low() {
    let f = fixture();
    for path in [
        "mix.exs",
        "config/runtime.exs",
        "test/test_helper.exs",
        "karma.conf.js",
        "wdio.conf.js",
        "protractor.conf.ts",
        "gunicorn.conf.py",
        "docs/conf.py",
        "jest.config.e2e.js",
        "jest.setup.ts",
        "vitest.workspace.ts",
        "webpack.common.js",
        "Jakefile.js",
        "gatsby-node.js",
        "tasks.py",
        "fabfile.py",
        "spec/spec_helper.rb",
        "Package@swift-5.9.swift",
        "venv/lib/site.py",
        "bower_components/a/a.js",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::Medium, "{path}");
    }
    for path in [
        "lib/app.ex",
        "test/app_test.exs",
        "src/config.ts",
        "src/setup.ts",
    ] {
        assert_eq!(edit(&f.cwd, path), Risk::Low, "{path}");
    }
}

#[test]
fn a_folder_that_does_not_exist_can_not_be_judged() {
    let f = fixture();
    assert_eq!(command("ls", &f.cwd.join("gone")), Risk::High);
}

#[cfg(unix)]
#[test]
fn links_are_followed() {
    use std::os::unix::fs::symlink;
    let f = fixture();
    symlink(&f.outside, f.cwd.join("out")).unwrap();
    symlink(&f.outside, f.cwd.join("target")).unwrap();
    symlink(f.outside.join("new"), f.cwd.join("dangling")).unwrap();
    symlink(f.outside.join("secret"), f.cwd.join("src/link")).unwrap();
    fs::write(f.cwd.join(".env"), "x").unwrap();
    fs::write(f.cwd.join("CLAUDE.md"), "x").unwrap();
    fs::write(f.cwd.join("package.json"), "{}").unwrap();
    symlink(f.cwd.join(".env"), f.cwd.join("plain")).unwrap();
    symlink(f.cwd.join("CLAUDE.md"), f.cwd.join("notes.md")).unwrap();
    symlink(f.cwd.join("package.json"), f.cwd.join("data.json")).unwrap();
    check(
        &f.cwd,
        Risk::High,
        &[
            "cat out/secret",
            "cat out",
            "rm -rf out/",
            "rm -rf target",
            "cd out && ls",
            "cat src/link",
            "cd src && cat link",
            "cat plain",
            "touch dangling",
            "touch notes.md",
        ],
    );
    assert_eq!(edit(&f.cwd, "src/link"), Risk::High);
    assert_eq!(edit(&f.cwd, "notes.md"), Risk::High);
    assert_eq!(edit(&f.cwd, "data.json"), Risk::Medium);
}

#[test]
fn claude_requests() {
    let f = fixture();
    let at = |tool: &str, input: Value| claude(&json!({"tool_name":tool,"input":input}), &f.cwd);
    for tool in ["Edit", "Write", "MultiEdit"] {
        assert_eq!(
            at(tool, json!({"file_path":f.cwd.join("src/a.rs")})),
            Risk::Low
        );
        assert_eq!(at(tool, json!({"file_path":"src/new.rs"})), Risk::Low);
        assert_eq!(
            at(tool, json!({"file_path":f.outside.join("x")})),
            Risk::High
        );
        assert_eq!(at(tool, json!({"file_path":".env"})), Risk::High);
        assert_eq!(
            at(tool, json!({"file_path":".claude/settings.json"})),
            Risk::High
        );
        assert_eq!(at(tool, json!({})), Risk::High);
    }
    assert_eq!(
        at("NotebookEdit", json!({"notebook_path":"a.ipynb"})),
        Risk::Low
    );
    assert_eq!(at("Read", json!({"file_path":"src/a.rs"})), Risk::Medium);
    assert_eq!(at("Read", json!({"file_path":"/etc/passwd"})), Risk::High);
    assert_eq!(at("Grep", json!({"pattern":"/api"})), Risk::Medium);
    assert_eq!(at("Glob", json!({"pattern":"../**"})), Risk::High);
    assert_eq!(at("Bash", json!({"command":"cargo test"})), Risk::Medium);
    assert_eq!(at("Bash", json!({"command":"git push"})), Risk::High);
    assert_eq!(
        at(
            "Bash",
            json!({"command":"cargo test","dangerouslyDisableSandbox":true})
        ),
        Risk::High
    );
    // The description is the agent's own words and changes nothing.
    assert_eq!(
        at(
            "Bash",
            json!({"command":"git push","description":"List files"})
        ),
        Risk::High
    );
    for tool in ["PowerShell", "WebFetch", "mcp__zptah__run", "Task", ""] {
        assert_eq!(
            at(tool, json!({"command":"ls","file_path":"a"})),
            Risk::High,
            "{tool}"
        );
    }
    let edit = json!({"file_path":"src/a.rs"});
    for extra in [
        json!({"blocked_path":f.outside}),
        json!({"permission_suggestions":[{"type":"addDirectories","directories":[f.outside]}]}),
        json!({"permission_suggestions":[{"type":"addDirectories"}]}),
    ] {
        let mut request = json!({"tool_name":"Edit","input":edit});
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        assert_eq!(claude(&request, &f.cwd), Risk::High, "{extra}");
    }
}

#[test]
fn codex_requests() {
    let f = fixture();
    let run = "item/commandExecution/requestApproval";
    let ask = |method: &str, params: Value| codex(method, &params, None, &f.cwd);
    assert_eq!(ask(run, json!({"command":"cargo check"})), Risk::Medium);
    assert_eq!(
        ask(
            "execCommandApproval",
            json!({"command":["/bin/zsh","-lc","cargo check"]})
        ),
        Risk::Medium
    );
    assert_eq!(
        ask("execCommandApproval", json!({"command":["git","push"]})),
        Risk::High
    );
    assert_eq!(
        ask(
            "execCommandApproval",
            json!({"command":["powershell.exe","-Command","ls"]})
        ),
        Risk::High
    );
    assert_eq!(
        ask(run, json!({"command":"ls","cwd":f.outside})),
        Risk::High
    );
    assert_eq!(ask(run, json!({"reason":"run the tests"})), Risk::High);
    for key in [
        "grantRoot",
        "additionalPermissions",
        "networkApprovalContext",
    ] {
        let mut params = json!({"command":"ls"});
        params[key] = json!("/");
        assert_eq!(ask(run, params), Risk::High, "{key}");
    }
    assert_eq!(
        ask("item/permissions/requestApproval", json!({})),
        Risk::High
    );

    let change = |item: Value| {
        codex(
            "item/fileChange/requestApproval",
            &json!({}),
            Some(&item.to_string()),
            &f.cwd,
        )
    };
    assert_eq!(change(json!({"paths":["src/a.rs"]})), Risk::Low);
    assert_eq!(
        change(json!({"paths":["src/a.rs"],"deletes":true})),
        Risk::Medium
    );
    assert_eq!(change(json!({"paths":["src/a.rs","../x"]})), Risk::High);
    assert_eq!(
        change(json!({"paths":["src/a.rs"],"movePaths":["../x"]})),
        Risk::High
    );
    assert_eq!(change(json!({"paths":[]})), Risk::High);
    assert_eq!(
        ask("item/fileChange/requestApproval", json!({})),
        Risk::High
    );

    let patch = |changes: Value| ask("applyPatchApproval", json!({"fileChanges":changes}));
    assert_eq!(patch(json!({"src/a.rs":{"update":{}}})), Risk::Low);
    assert_eq!(patch(json!({"src/a.rs":{"delete":{}}})), Risk::Medium);
    assert_eq!(
        patch(json!({"src/a.rs":{"update":{"move_path":"../x"}}})),
        Risk::High
    );
}

#[test]
fn acp_requests() {
    let f = fixture();
    let ask = |kind: &str, tool: Value| acp(Some(kind), &tool, None, None, &f.cwd);
    let inside = json!({"locations":[{"path":"src/a.rs"}]});
    assert_eq!(ask("edit", inside.clone()), Risk::Low);
    assert_eq!(ask("read", inside.clone()), Risk::Medium);
    assert_eq!(ask("delete", inside.clone()), Risk::Medium);
    // A move's target is not reliably named.
    assert_eq!(ask("move", inside.clone()), Risk::High);
    assert_eq!(ask("edit", json!({})), Risk::High);
    assert_eq!(
        ask(
            "edit",
            json!({"locations":[{"path":"src/a.rs"}],"rawInput":{"path":"../x"}})
        ),
        Risk::High
    );
    assert_eq!(
        ask("execute", json!({"rawInput":{"command":"cargo test"}})),
        Risk::Medium
    );
    assert_eq!(
        ask("execute", json!({"rawInput":{"command":["git","push"]}})),
        Risk::High
    );
    // A title is prose, never a command.
    assert_eq!(ask("execute", json!({"title":"`ls`"})), Risk::High);
    for raw in [
        json!({"command":"rm","args":["-rf","/"]}),
        json!({"command":"rm -rf data","working_directory":f.outside}),
    ] {
        assert_eq!(ask("execute", json!({"rawInput":raw})), Risk::High, "{raw}");
    }
    assert_eq!(ask("fetch", inside.clone()), Risk::High);
    assert_eq!(ask("other", inside), Risk::High);
    let recorded = json!({"command":"git push"}).to_string();
    let tool = json!({"rawInput":{"command":"ls"}});
    assert_eq!(
        acp(Some("execute"), &tool, Some(&recorded), None, &f.cwd),
        Risk::High
    );
}

#[test]
fn opencode_requests() {
    let f = fixture();
    let ask = |request: Value, full: Option<&str>| {
        let call = full.map(|line| json!({"command": line}));
        opencode(&request, call.as_ref(), &f.cwd)
    };
    let bash = json!({"permission":"bash","patterns":["cargo test"]});
    assert_eq!(ask(bash.clone(), Some("cargo test")), Risk::Medium);
    // The patterns leave parts of the command out.
    assert_eq!(ask(bash.clone(), Some("cd .. && cargo test")), Risk::High);
    assert_eq!(ask(bash, None), Risk::High);
    assert_eq!(
        ask(json!({"permission":"edit","patterns":["src/a.rs"]}), None),
        Risk::Low
    );
    assert_eq!(
        ask(
            json!({"permission":"edit","patterns":["src/a.rs"],
                   "metadata":{"files":[{"type":"delete","filePath":"src/a.rs"}]}}),
            None
        ),
        Risk::Medium
    );
    assert_eq!(
        ask(json!({"action":"edit","resources":["../x"]}), None),
        Risk::High
    );
    assert_eq!(ask(json!({"permission":"edit"}), None), Risk::High);
    for moved in ["../x", ".git/hooks/pre-commit"] {
        let request = json!({"permission":"edit","patterns":["src/a.rs"],"metadata":{"files":[
            {"type":"move","filePath":"src/a.rs","movePath":moved}]}});
        assert_eq!(ask(request, None), Risk::High, "{moved}");
    }
    let call = json!({"command":"rm -rf data","workdir":f.outside});
    let bash = json!({"permission":"bash","patterns":["rm -rf data"]});
    assert_eq!(opencode(&bash, Some(&call), &f.cwd), Risk::High);
    for action in ["external_directory", "webfetch", "task", "tool"] {
        assert_eq!(
            ask(json!({"permission":action,"patterns":["src/a.rs"]}), None),
            Risk::High,
            "{action}"
        );
    }
}

#[test]
fn browser_cards() {
    let facts = |categories: Vec<Category>, url: &str| {
        let mut facts = CardFacts::new("Mira", "example.test", ActionDesc::Other, categories);
        facts.url = url.into();
        facts
    };
    let bank = "https://vietcombank.com.vn/transfer";
    let shop = "https://shop.example/notes";
    let checkout = "https://shop.example/checkout";
    assert_eq!(
        browser_card(&facts(vec![Category::Payment], shop)),
        Risk::Payment
    );
    assert_eq!(
        browser_card(&facts(vec![Category::Unclear], bank)),
        Risk::Payment
    );
    assert_eq!(
        browser_card(&facts(vec![Category::Unclear], checkout)),
        Risk::Payment
    );
    assert_eq!(
        browser_card(&facts(vec![Category::SendUnnamed], shop)),
        Risk::High
    );
    // A flow does not say which field it types into, so it may be a card.
    assert_eq!(
        browser_card(&facts(vec![Category::CredentialEntry], shop)),
        Risk::Payment
    );
    let mut password = facts(vec![Category::CredentialEntry], shop);
    password.field = Some(FieldKind::Password);
    assert_eq!(browser_card(&password), Risk::High);
    let mut card_number = facts(vec![Category::CredentialEntry], shop);
    card_number.field = Some(FieldKind::CardNumber);
    assert_eq!(browser_card(&card_number), Risk::Payment);
}
