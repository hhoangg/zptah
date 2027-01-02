//! Tests of the tool registry (`commands.rs`): the behavior of every existing tool at every level
//! is pinned to literal tables, and the registry is checked against its consumers both ways.
use super::commands::{self, Class, Handler, LevelRule, ReadTool, ROWS};
use super::upstream::flow_model::{kind_of, StepKind, KIND_HEADS};
use super::upstream::{tool_definitions, ACT_TOOLS, FULL_AUTO_TOOLS, TOOLS};
use crate::mono::browser::gate::{Policy, Verdict, APPROVAL_TOOL};
use crate::mono::browser::trust::{tier_of, BrowserLevel, Tier};
use crate::mono::browser::{defense, ALWAYS_BLOCKED_TOOLS};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const LEVELS: [BrowserLevel; 3] = [
    BrowserLevel::ReadOnly,
    BrowserLevel::Act,
    BrowserLevel::FullAuto,
];

/// The old behavior, written as literals (not read from the registry): the 14 read tools.
const OLD_READ: [&str; 14] = [
    "browser_open",
    "browser_navigate",
    "browser_back",
    "browser_forward",
    "browser_reload",
    "browser_snapshot",
    "browser_read",
    "browser_screenshot",
    "browser_tabs",
    "browser_console",
    "browser_errors",
    "browser_scroll",
    "flow_list",
    "flow_show",
];
/// The old act group.
const OLD_ACT: [&str; 11] = [
    "browser_click",
    "browser_type",
    "browser_fill",
    "browser_fill_secret",
    "browser_press",
    "browser_select",
    "browser_check",
    "browser_hover",
    "browser_upload",
    "flow_run",
    "flow_save",
];
/// The phase 1 pointer tools: offered and allowed at Act and Full auto only.
const POINTER: [&str; 2] = ["browser_mouse", "browser_drag"];

/// Flow verbs `kind_of` knows that have no tool yet (design spec 8.2). A word leaves this list when
/// its tool is added to the registry.
const NOT_A_TOOL: &[&str] = &[
    "find",
    "wait",
    "get",
    "fill-otp",
    "eval",
    "evaluate",
    "js",
    "script",
    "addinitscript",
    "removeinitscript",
    "cdp",
    "batch",
    "pushstate",
];

/// Arguments that pass the address check of every tool.
fn args_for(tool: &str) -> Value {
    match tool {
        "browser_tabs" => json!({"action": "list"}),
        _ => json!({"url": "https://example.com/"}),
    }
}

fn policy(level: BrowserLevel, uploads: bool) -> Policy {
    Policy::ardia(level, vec![]).with_uploads(uploads)
}

// ---- the old behavior, pinned ----

#[test]
fn existing_tools_behave_as_before_at_every_level() {
    for level in LEVELS {
        for uploads in [true, false] {
            let p = policy(level, uploads);
            for tool in OLD_READ {
                assert_eq!(p.evaluate(tool, &args_for(tool)), Verdict::Allow, "{tool}");
                assert!(p.offers(tool), "{tool} offered at {level:?}");
            }
            for tool in OLD_ACT {
                let upload_missing = tool == "browser_upload" && !uploads;
                let verdict = p.evaluate(tool, &args_for(tool));
                let allowed = level != BrowserLevel::ReadOnly && !upload_missing;
                assert_eq!(
                    verdict == Verdict::Allow,
                    allowed,
                    "{tool} at {level:?} uploads {uploads}"
                );
                assert!(matches!(verdict, Verdict::Allow | Verdict::Deny(_)));
                assert_eq!(p.offers(tool), allowed, "{tool} offered");
            }
            // The approval tool is allowed above ReadOnly and never listed by the upstream.
            assert_eq!(
                p.evaluate(APPROVAL_TOOL, &json!({})) == Verdict::Allow,
                level != BrowserLevel::ReadOnly
            );
            assert!(!p.offers(APPROVAL_TOOL));
            // `adopt_active` is denied at ReadOnly only, the other tab actions run.
            let adopt = p.evaluate("browser_tabs", &json!({"action": "adopt_active"}));
            assert_eq!(adopt == Verdict::Allow, level != BrowserLevel::ReadOnly);
            for action in ["list", "new", "select", "close"] {
                let args = json!({"action": action, "url": "https://example.com/"});
                assert_eq!(
                    p.evaluate("browser_tabs", &args),
                    Verdict::Allow,
                    "{action}"
                );
            }
            for tool in ALWAYS_BLOCKED_TOOLS {
                assert!(matches!(p.evaluate(tool, &json!({})), Verdict::Deny(_)));
                assert!(!p.offers(tool));
            }
            assert!(matches!(
                p.evaluate("browser_unheard_of", &json!({})),
                Verdict::Deny(m) if m == "browser_unheard_of is not an available browser tool."
            ));
            assert!(!p.offers("browser_unheard_of"));
        }
    }
}

#[test]
fn deny_messages_are_unchanged() {
    let read_only = policy(BrowserLevel::ReadOnly, true);
    assert_eq!(
        read_only.evaluate("browser_click", &json!({})),
        Verdict::Deny("browser_click is not available: this Mono can only read the browser. Tell the user what to do, or that the browser level must be raised.".into())
    );
    assert_eq!(
        policy(BrowserLevel::Act, false).evaluate("browser_upload", &json!({})),
        Verdict::Deny("browser_upload is not available on this system: there is no private folder for the copies of uploaded files.".into())
    );
}

#[test]
fn disabled_tools_are_the_old_lists_plus_the_pointer_tools() {
    for uploads in [true, false] {
        let mut act = ALWAYS_BLOCKED_TOOLS.to_vec();
        if !uploads {
            act.push("browser_upload");
        }
        let mut at_act = act.clone();
        at_act.extend(FULL_AUTO_TOOLS);
        assert_eq!(BrowserLevel::Act.disabled_tools_ardia_for(uploads), at_act);
        assert_eq!(
            BrowserLevel::FullAuto.disabled_tools_ardia_for(uploads),
            act
        );
        let mut read_only = act.clone();
        read_only.extend(OLD_ACT);
        read_only.extend(FULL_AUTO_TOOLS);
        read_only.extend(POINTER);
        read_only.push(APPROVAL_TOOL);
        read_only.push(defense::DECLARE_TOOL);
        assert_eq!(
            BrowserLevel::ReadOnly.disabled_tools_ardia_for(uploads),
            read_only
        );
    }
}

#[test]
fn pointer_tools_are_act_level_tools() {
    for tool in POINTER {
        let row = commands::row(tool).unwrap();
        assert_eq!(row.class, Class::Pointer);
        assert_eq!(row.handler, Handler::Pointer);
        assert!(row.resolves_target);
        assert!(commands::is_act_tool(tool));
        assert!(!commands::may_repeat(tool));
        for uploads in [true, false] {
            assert!(matches!(
                policy(BrowserLevel::ReadOnly, uploads).evaluate(tool, &json!({})),
                Verdict::Deny(_)
            ));
            assert!(!policy(BrowserLevel::ReadOnly, uploads).offers(tool));
            for level in [BrowserLevel::Act, BrowserLevel::FullAuto] {
                assert_eq!(
                    policy(level, uploads).evaluate(tool, &json!({})),
                    Verdict::Allow
                );
                assert!(policy(level, uploads).offers(tool));
            }
        }
    }
}

#[test]
fn the_public_consts_equal_the_registry() {
    let reads: Vec<&str> = ROWS
        .iter()
        .filter(|r| matches!(r.handler, Handler::Read(_)))
        .map(|r| r.name)
        .collect();
    assert_eq!(reads, TOOLS);
    let acts: Vec<&str> = ROWS
        .iter()
        .filter(|r| {
            matches!(
                r.handler,
                Handler::Act | Handler::FlowRun | Handler::FlowSave
            )
        })
        .map(|r| r.name)
        .collect();
    assert_eq!(acts, ACT_TOOLS);
    for tool in TOOLS {
        assert!(!commands::is_act_tool(tool), "{tool}");
        assert!(commands::may_repeat(tool), "{tool}");
    }
    for tool in ACT_TOOLS {
        assert!(commands::is_act_tool(tool), "{tool}");
        assert!(!commands::may_repeat(tool), "{tool}");
    }
    assert!(!commands::is_act_tool(APPROVAL_TOOL));
    assert!(!commands::may_repeat(APPROVAL_TOOL));
    assert!(!commands::may_repeat("browser_unheard_of"));
}

// ---- the registry against its consumers ----

#[test]
fn every_row_has_one_handler_and_every_handler_has_one_row() {
    let names: BTreeSet<&str> = ROWS.iter().map(|r| r.name).collect();
    assert_eq!(names.len(), ROWS.len(), "tool names are unique");
    let count = |want: Handler| ROWS.iter().filter(|r| r.handler == want).count();
    assert_eq!(count(Handler::Approval), 1);
    assert_eq!(count(Handler::FlowRun), 1);
    assert_eq!(count(Handler::FlowSave), 1);
    assert_eq!(count(Handler::Pointer), POINTER.len());
    assert_eq!(count(Handler::EmailedCode), 1);
    // Every `ReadTool` is the handler of exactly one row (the `match` lists every variant, so a
    // new variant does not compile until it is added here).
    let all = [
        ReadTool::Open,
        ReadTool::Navigate,
        ReadTool::Back,
        ReadTool::Forward,
        ReadTool::Reload,
        ReadTool::Snapshot,
        ReadTool::Read,
        ReadTool::Screenshot,
        ReadTool::Tabs,
        ReadTool::Console,
        ReadTool::Errors,
        ReadTool::Scroll,
        ReadTool::FlowList,
        ReadTool::FlowShow,
        ReadTool::SiteList,
        ReadTool::SiteRead,
        ReadTool::SiteCheck,
    ];
    for tool in all {
        match tool {
            ReadTool::Open
            | ReadTool::Navigate
            | ReadTool::Back
            | ReadTool::Forward
            | ReadTool::Reload
            | ReadTool::Snapshot
            | ReadTool::Read
            | ReadTool::Screenshot
            | ReadTool::Tabs
            | ReadTool::Console
            | ReadTool::Errors
            | ReadTool::Scroll
            | ReadTool::FlowList
            | ReadTool::FlowShow
            | ReadTool::SiteList
            | ReadTool::SiteRead
            | ReadTool::SiteCheck => {}
        }
        assert_eq!(count(Handler::Read(tool)), 1, "{tool:?}");
    }
    assert_eq!(
        ROWS.iter().filter(|r| r.handler == Handler::Act).count(),
        9,
        "the element actions"
    );
    assert_eq!(ROWS.len(), all.len() + 9 + 2 + POINTER.len() + 2);
    // Every row is found by its own name, and aliases do not collide with names or each other.
    let mut seen: BTreeSet<&str> = names.clone();
    for r in ROWS {
        assert_eq!(commands::row(r.name).unwrap().name, r.name);
        assert_eq!(commands::lookup(r.name).unwrap().name, r.name);
        for alias in r.aliases {
            assert_eq!(*alias, alias.to_lowercase());
            assert!(seen.insert(alias), "alias {alias} is not unique");
            assert_eq!(commands::lookup(alias).unwrap().name, r.name);
        }
    }
}

#[test]
fn repeatable_is_the_read_group_only() {
    for r in ROWS {
        assert_eq!(
            r.repeatable,
            matches!(r.handler, Handler::Read(_)),
            "{}",
            r.name
        );
        if matches!(r.class, Class::Read | Class::Navigate) {
            assert!(r.repeatable, "{}", r.name);
        }
        if r.repeatable {
            // Only `browser_tabs` is repeatable outside the read and navigate classes (as before).
            assert!(
                matches!(r.class, Class::Read | Class::Navigate) || r.name == "browser_tabs",
                "{}",
                r.name
            );
        }
    }
}

#[test]
fn every_classifier_name_is_known_to_the_tier_table() {
    for r in ROWS {
        assert_eq!(commands::classifier_name(r.name), r.classifier);
        let tier = tier_of(r.classifier, &json!({"action": "list"}));
        assert!(
            matches!(tier, Tier::Read | Tier::Act | Tier::Always),
            "{} classifier {} is {tier:?}",
            r.name,
            r.classifier
        );
        if r.handler != Handler::Approval && r.levels[1] == LevelRule::AlwaysAsk {
            assert_eq!(tier, Tier::Always, "{}", r.name);
        }
    }
    assert_eq!(commands::classifier_name("browser_mouse"), "browser_click");
    assert_eq!(commands::classifier_name("browser_drag"), "browser_drag");
    assert_eq!(commands::classifier_name("browser_check"), "browser_click");
    assert_eq!(
        commands::classifier_name("browser_press"),
        "browser_press_key"
    );
    assert_eq!(
        commands::classifier_name("browser_unheard_of"),
        APPROVAL_TOOL
    );
}

#[test]
fn tab_action_tiers_are_unchanged() {
    for (action, tier) in [
        ("list", Tier::Read),
        ("select", Tier::Read),
        ("new", Tier::Act),
        ("close", Tier::Act),
        ("adopt", Tier::Act),
        ("release", Tier::Act),
        ("adopt_active", Tier::Refused),
    ] {
        assert_eq!(
            tier_of("browser_tabs", &json!({"action": action})),
            tier,
            "{action}"
        );
    }
}

/// The level table of design spec section 5, for the classes that exist, one literal row each.
#[test]
fn the_level_table_holds_for_every_row_and_level() {
    use LevelRule::{AlwaysAsk, Deny, Risk, Run};
    let expect = |tool: &str| -> [LevelRule; 3] {
        match tool {
            "flow_save" | APPROVAL_TOOL => [Deny, AlwaysAsk, AlwaysAsk],
            // Full auto answers an upload itself after the file checks; Act always asks.
            "browser_upload" => [Deny, AlwaysAsk, Risk],
            t if OLD_READ.contains(&t) => [Run, Run, Run],
            // The structured site reads: read-only adapters, refused (never carded) when the flow
            // classifier finds anything.
            "site_list" | "site_read" | "site_check" => [Run, Run, Run],
            t if OLD_ACT.contains(&t) || POINTER.contains(&t) => [Deny, Risk, Risk],
            "browser_fill_emailed_code" => [Deny, Deny, Risk],
            t => panic!("no expectation for {t}"),
        }
    };
    for r in ROWS {
        let want = expect(r.name);
        assert_eq!(r.levels, want, "{}", r.name);
        for (i, level) in LEVELS.into_iter().enumerate() {
            assert_eq!(r.rule(level), want[i], "{} at {level:?}", r.name);
        }
    }
    let class = |name: &str| commands::row(name).unwrap().class;
    assert_eq!(class("browser_tabs"), Class::OwnTab);
    assert_eq!(class("browser_open"), Class::Navigate);
    assert_eq!(class("browser_snapshot"), Class::Read);
    assert_eq!(class("browser_click"), Class::Act);
    assert_eq!(class("browser_hover"), Class::Act);
    assert_eq!(class("browser_upload"), Class::File);
    assert_eq!(class("flow_save"), Class::File);
    assert_eq!(class("flow_run"), Class::Flow);
    assert_eq!(class("browser_mouse"), Class::Pointer);
}

#[test]
fn policy_offers_and_the_deny_list_follow_the_level_table() {
    for level in LEVELS {
        for uploads in [true, false] {
            let p = policy(level, uploads);
            let disabled = level.disabled_tools_ardia_for(uploads);
            for r in ROWS {
                let denied = r.rule(level) == LevelRule::Deny;
                let missing = r.needs_uploads && !uploads;
                let tool = r.name;
                assert_eq!(
                    p.evaluate(tool, &args_for(tool)) == Verdict::Allow,
                    !denied && !missing,
                    "evaluate {tool} at {level:?} uploads {uploads}"
                );
                assert_eq!(
                    p.offers(tool),
                    !denied && !missing && r.handler != Handler::Approval,
                    "offers {tool} at {level:?} uploads {uploads}"
                );
                assert_eq!(
                    disabled.contains(&tool),
                    denied || missing,
                    "disabled {tool} at {level:?} uploads {uploads}"
                );
            }
            // The deny list names only registry rows, the always blocked tools and the gate-only
            // declared-intent tool.
            for tool in disabled {
                assert!(
                    commands::row(tool).is_some()
                        || ALWAYS_BLOCKED_TOOLS.contains(&tool)
                        || tool == defense::DECLARE_TOOL,
                    "{tool}"
                );
            }
        }
    }
}

/// The tools the MCP `tools/list` defines are the registry rows the upstream defines. This fails
/// until `tool_definitions` has a definition for `browser_mouse` and `browser_drag`.
#[test]
fn tool_definitions_match_the_registry() {
    for uploads in [true, false] {
        let defined: BTreeSet<String> = tool_definitions(uploads)
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_owned())
            .collect();
        let rows: BTreeSet<String> = commands::defined(uploads)
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(defined, rows, "uploads {uploads}");
        assert_eq!(
            tool_definitions(uploads).len(),
            defined.len(),
            "no tool is defined twice"
        );
        // Every defined tool is offered at Full auto; at Act all but the Full auto only ones, and
        // at ReadOnly exactly when its row allows it.
        for name in &defined {
            assert!(
                policy(BrowserLevel::FullAuto, uploads).offers(name),
                "{name}"
            );
            assert_eq!(
                policy(BrowserLevel::Act, uploads).offers(name),
                !FULL_AUTO_TOOLS.contains(&name.as_str()),
                "{name}"
            );
            let r = commands::row(name).unwrap();
            assert_eq!(
                policy(BrowserLevel::ReadOnly, uploads).offers(name),
                r.levels[0] != LevelRule::Deny,
                "{name}"
            );
        }
    }
}

#[test]
fn every_flow_verb_is_a_registry_name_or_alias_or_has_no_tool_yet() {
    for word in KIND_HEADS {
        let known = commands::lookup(word).is_some();
        let listed = NOT_A_TOOL.contains(word);
        assert!(
            known != listed,
            "flow verb {word}: in the registry {known}, in NOT_A_TOOL {listed} (exactly one)"
        );
        // The list is honest: `kind_of` really maps the word to a known step kind.
        let command: Vec<String> = if *word == "find" {
            ["find", "text", "x", "click"].map(String::from).to_vec()
        } else {
            vec![(*word).to_owned()]
        };
        assert!(
            !matches!(kind_of(&command, ""), StepKind::Unknown(_)),
            "{word} is not a step head of kind_of"
        );
    }
    for word in NOT_A_TOOL {
        assert!(KIND_HEADS.contains(word), "{word} is not a flow verb");
    }
}

/// A provider refuses an argument the tool does not declare, before the handler sees it.
#[test]
fn the_tab_tools_declare_every_argument_their_handlers_read() {
    let tools = super::upstream::tool_definitions(false);
    for (tool, argument, kind) in [
        ("browser_open", "url", "string"),
        ("browser_open", "profile", "string"),
        ("browser_open", "new_tab", "boolean"),
        ("browser_tabs", "action", "string"),
        ("browser_tabs", "tab", "string"),
        ("browser_tabs", "tabs", "array"),
        ("browser_tabs", "scope", "string"),
        ("browser_tabs", "even_if_busy", "boolean"),
        ("browser_tabs", "url", "string"),
        ("browser_tabs", "profile", "string"),
    ] {
        let found = tools.iter().find(|t| t["name"] == tool).unwrap();
        let declared = &found["inputSchema"]["properties"][argument]["type"];
        assert_eq!(declared, kind, "{tool} {argument}");
    }
}
