use super::*;
use crate::mono::browser::copy::ActionDesc;
use crate::mono::browser::gate;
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

#[test]
fn ordinary_commands_inside_the_folder_are_medium() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::Medium,
        &[
            "ls -la",
            "cat src/a.rs | grep fn | head -5",
            "cargo test -p monocode-core -- --test-threads=1",
            "cargo fmt && cargo clippy --all-targets -- -D warnings",
            "npm test",
            "npm run build",
            "npm ci",
            "pnpm -r typecheck",
            "git status",
            "git add -A && git commit -m 'fix /etc and .env handling'",
            "git commit --message=\"see ../notes\"",
            "git -C src log --oneline main..HEAD",
            "git --no-pager diff HEAD~1",
            "git fetch origin",
            "cd src && cat a.rs",
            "rm -rf target",
            "mkdir -p out/logs; touch out/logs/a",
            "echo hi > out.txt 2>&1",
            "echo done >&2",
            "RUST_BACKTRACE=1 cargo test 2>/dev/null",
            "timeout 60 npm test",
            "bash -lc 'cargo build'",
            "find . -name '*.rs'",
            "grep \"end$\" src/a.rs",
            "sed -n '1,20p' src/a.rs",
            "python3 -m pytest",
            "[ -f src/a.rs ]",
            "ls # git push",
            "cat src/*.rs",
        ],
    );
}

#[test]
fn pushing_publishing_and_discarding_git_work_are_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "git push",
            "git push origin main",
            "git push --force-with-lease",
            "git -C src push",
            "git -c alias.st=push st",
            "git config user.name x",
            "git reset --hard",
            "git clean -fdx",
            "git checkout -- .",
            "git restore .",
            "git branch -D main",
            "git stash drop",
            "git rebase -i main",
            "git remote add other url",
            "git fetch https://example.test/repo",
            "git pull origin main:main",
            "git worktree add ../x",
            "gh pr create",
            "npm publish",
            "npm run deploy",
            "npm run host:release",
            "cargo publish",
            "cargo install ripgrep",
            "npm install left-pad",
            "npm i -g typescript",
            "npx something",
            "pnpm dlx something",
            "make deploy",
        ],
    );
}

#[test]
fn a_risky_part_makes_the_whole_line_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "ls && git push",
            "ls; git push",
            "ls || git push",
            "ls\ngit push",
            "ls & git push",
            "ls | sh",
            "(git push)",
            "{ git push; }",
            "echo $(git push)",
            "echo \"$(git push)\"",
            "echo `id`",
            "cat <(ls)",
            "cat > f <<EOF\nx\nEOF",
            "X=$HOME ls",
            "cat $FILE",
            "cat ${FILE}",
            "cat $'\\x2e\\x2e/x'",
            "GIT_SSH_COMMAND=x git fetch",
            "PATH=. ls",
            "env git status",
            "sudo ls",
            "sh -c 'git push'",
            "bash -c 'ls && git push'",
            "eval ls",
            "for f in *; do rm $f; done",
            "find . | xargs rm",
            "ls 'unterminated",
            "",
            "ls >",
        ],
    );
}

#[test]
fn what_can_not_be_judged_is_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "some-unknown-tool",
            "./deploy.sh",
            "/bin/ls",
            "curl https://example.test",
            "ssh host ls",
            "python3 -c 'print(1)'",
            "python3",
            "node -e 'x'",
            "node --print=1",
            "find . -delete",
            "find . -exec rm {} \\;",
            "sed -i s/a/b/ src/a.rs",
            "sed -n 'w out' src/a.rs",
            "awk '{print}' src/a.rs",
            "grep -R x .",
            "rg -L x",
            "rg --pre sh x",
            "chmod 777 src/a.rs",
            "security find-generic-password",
            "printenv",
            "powershell -Command ls",
        ],
    );
}

#[test]
fn reaching_outside_the_folder_is_high() {
    let f = fixture();
    let absolute = format!("cat '{}'", f.outside.join("secret").display());
    check(
        &f.cwd,
        Risk::High,
        &[
            &absolute,
            "rm -rf ..",
            "rm -rf ../outside",
            "rm -rf /",
            "rm -rf ~",
            "rm -rf .",
            "cat /etc/passwd",
            "cat src/../../outside/secret",
            "cat ../project/src/a.rs",
            "cd .. && ls",
            "cd && ls",
            "cd /tmp",
            "cd missing && ls",
            "git -C .. status",
            "git diff --output=../x",
            "git diff -m ../outside/secret",
            "sort -o../x src/a.rs",
            "echo x > ../out",
            "echo x >> ~/.zshrc",
            "cat .*/x",
            "rm -rf .*",
            "cat {..,}/x",
            "cat */../x",
        ],
    );
    let inside = format!("cat '{}'", f.cwd.join("src/a.rs").display());
    check(&f.cwd, Risk::Medium, &[&inside]);
}

#[test]
fn credentials_and_files_that_run_code_are_high() {
    let f = fixture();
    check(
        &f.cwd,
        Risk::High,
        &[
            "cat .env",
            "cat .ENV.local",
            "cat .e*",
            "cat id_rsa",
            "cat server.pem",
            "cat ~/.ssh/id_rsa",
            "git show HEAD:.env",
            "grep -f.env x",
            "echo x > .git/hooks/pre-commit",
            "echo x > .claude/settings.json",
            "cp src/a.rs .github/workflows/ci.yml",
            "rm -rf .git",
        ],
    );
    check(&f.cwd, Risk::Medium, &["cat .env.example"]);
}

/// What a reviewer found getting a level that was too low.
#[test]
fn shell_and_flag_tricks_are_high() {
    let f = fixture();
    fs::write(f.cwd.join("id_rsa"), "x").unwrap();
    fs::create_dir_all(f.cwd.join("sub")).unwrap();
    check(
        &f.cwd,
        Risk::High,
        &[
            "rm -rf $=HOME/x",
            "cat $~HOME/x",
            "rm -rf $\\\nHOME/x",
            "rm -rf \"$\\\nHOME/x\"",
            "echo x >! ../out",
            "echo x >>! ../out",
            "sleep 0 &>! ../x",
            "rm =node",
            "git grep --open-files='sh -c x' y",
            "git grep -nOsh x",
            "sort -S 1b --compress-prog=sh a",
            "printf -v 'a[$(git push)]' x",
            "[ -v 'a[$(git push)]' ]",
            "make 'AB:=$(shell git push)'",
            "make --eval='$(shell git push)'",
            "make -f -",
            "just --command gh pr merge",
            "just -c git reset --hard",
            "node --title x",
            "node --run deploy",
            "go run --exec=sh .",
            "go build --toolexec='git push'",
            "bun run git push",
            "bun run curl x",
            "git reset --har",
            "git checkout src/a.rs",
            "git checkout main",
            "git checkout :/.",
            "git checkout ':(top)'",
            "git merge --abort",
            "git cherry-pick --abort",
            "rg -e -- --pre=sh",
            "git grep -e -- --open-files=x y",
            "sort -o -- --compress-program=sh -S 1b a",
            "grep -e -- -R x .",
            "echo key >\\\n! ~/.zshrc",
            "npm run -- deploy",
            "npm i --filter some-pkg",
            "npm i -F some-pkg",
            "cat *a*a*a*a*b",
            "git checkout ./",
            "git checkout HEAD~3 src",
            "git checkout '*'",
            "git switch --force-create main HEAD~3",
            "git switch --discard-ch x",
            "git branch --del --forc main",
            "git tag --del v1",
            "git rm --forc x",
            "git remote -v set-url origin https://example.test/x",
            "git remote -v remove origin",
            "npm run -w pkg deploy",
            "pnpm run --filter x release",
            "pnpm -w dlx lint",
            "npm i -gf",
            "npm i --glob",
            "sort -uo/etc/x a",
            "cp -vt/tmp x",
            "tree -ao/tmp/f",
            "make -sf../../x/Makefile",
            "cat id_rs?",
            "cat id_*",
            "rm -rf *",
            "rm -rf ./*",
            "jq -n env",
            "date -f/etc/passwd",
        ],
    );
    check(
        &f.cwd,
        Risk::Medium,
        &[
            "git checkout -b feature",
            "git stash push -m 'see ../x'",
            "git remote get-url origin",
            "git log -5 --oneline",
            "npm run -w pkg test",
            "pnpm -w test",
            "make -C sub build -j 4",
            "rm -rf sub/*",
            "head -n5 src/a.rs",
            "grep -rn -A3 fn src",
            "cargo clippy -p a --all-targets -- -D warnings",
        ],
    );
    let grep = json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":".env*"}});
    assert_eq!(claude(&grep, &f.cwd), Risk::High);
    let braces = json!({"tool_name":"Grep","input":{"pattern":"KEY","glob":"{.env,.env.local}"}});
    assert_eq!(claude(&braces, &f.cwd), Risk::High);
    for path in [
        ".cargo/config.toml",
        ".devcontainer/devcontainer.json",
        ".yarnrc.yml",
        ".opencode/plugin.ts",
        "infra/prod.tfvars",
        "service-account-prod.json",
    ] {
        let edit = json!({"tool_name":"Edit","input":{"file_path":path}});
        assert_eq!(claude(&edit, &f.cwd), Risk::High, "{path}");
    }
}

#[cfg(unix)]
#[test]
fn cd_follows_dot_dot_as_the_shell_reads_it() {
    use std::os::unix::fs::symlink;
    let f = fixture();
    fs::create_dir_all(f.cwd.join("store/a/b/pkg")).unwrap();
    symlink(f.cwd.join("store/a/b/pkg"), f.cwd.join("pkg")).unwrap();
    // Through the link this stays inside; read as text it leaves.
    assert_eq!(command("cd pkg/../.. && ls", &f.cwd), Risk::High);
    let absolute = format!(
        "cd '{}/pkg/../..' && ls",
        f.cwd.canonicalize().unwrap().display()
    );
    assert_eq!(command(&absolute, &f.cwd), Risk::High);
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
    symlink(f.outside.join("new"), f.cwd.join("dangling")).unwrap();
    symlink(f.outside.join("secret"), f.cwd.join("src/link")).unwrap();
    fs::write(f.cwd.join(".env"), "x").unwrap();
    symlink(f.cwd.join(".env"), f.cwd.join("plain")).unwrap();
    check(
        &f.cwd,
        Risk::High,
        &[
            "cat out/secret",
            "cat out",
            "rm -rf out/",
            "cd out",
            "echo x > dangling",
            "cat src/link",
            "cat src/*",
            "cd src && cat link",
            "cat plain",
        ],
    );
    let edit = json!({"tool_name":"Edit","input":{"file_path":f.cwd.join("src/link")}});
    assert_eq!(claude(&edit, &f.cwd), Risk::High);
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
fn browser_cards_and_requests() {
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

    let request = |category, url: &str| {
        browser_request(&gate::ApprovalRequest {
            category,
            action: "Send".into(),
            url: url.into(),
            details: String::new(),
        })
    };
    assert_eq!(request(gate::Category::Payment, shop), Risk::Payment);
    assert_eq!(request(gate::Category::Other, bank), Risk::Payment);
    assert_eq!(request(gate::Category::Other, shop), Risk::High);
    assert_eq!(request(gate::Category::Other, checkout), Risk::Payment);
}
