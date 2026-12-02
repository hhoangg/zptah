//! The pointer tools of the Ardia upstream (design spec sections 6, 7, 11 and 16, phase 1): point
//! clicks, drags, `g` refs, the closed set of scripts, read only, Full auto, the audit rows and
//! the rule that a pointer call is never repeated. They run against the pointer page of
//! `fake_page.rs`, through the real calibration.
use super::act_tests::{act_with, Act, LOGIN_URL};
use super::fake_page::{Convention, FailKind, PEl, PointFake};
use super::pointer::scripts::{
    is_pointer_gate_script, CLICKABLE_SCRIPT, HOVER_SCRIPT, PROBE_SCRIPT,
};
use super::tests::no_limits;
use super::upstream::{tool_definitions, POINTER_TOOLS};
use crate::mono::browser::copy::{ActionDesc, PointTarget};
use crate::mono::browser::gate::Upstream;
use crate::mono::browser::risk::Category;
use crate::mono::browser::trust::approval::UserAnswer;
use crate::mono::browser::BrowserLevel;
use serde_json::json;

const ADD: &str = "html:1>body:2>button:1";
const DELETE: &str = "html:1>body:2>button:2";
const PAY: &str = "html:1>body:2>button:3";
const DIV: &str = "html:1>body:2>div:4";
const FRAME: &str = "html:1>body:2>iframe:1";

fn add() -> PEl {
    PEl::button(ADD, "Add", [300.0, 200.0, 120.0, 40.0])
        .attr("type", "button")
        .attr("cursor", "pointer")
}
fn delete() -> PEl {
    PEl::button(DELETE, "Delete account", [600.0, 200.0, 160.0, 40.0]).attr("type", "button")
}
fn pay() -> PEl {
    PEl::button(PAY, "Pay now", [600.0, 400.0, 120.0, 40.0]).attr("type", "button")
}
fn div() -> PEl {
    PEl::new(DIV, "DIV", [40.0, 60.0, 120.0, 40.0])
        .text("Add to cart")
        .interactive()
        .attr("cursor", "pointer")
}
fn frame() -> PEl {
    let mut e = PEl::new(FRAME, "IFRAME", [800.0, 100.0, 200.0, 200.0]);
    e.frame = true;
    e
}
fn page() -> Vec<PEl> {
    vec![add(), delete(), pay(), div(), frame()]
}

/// An Act at `level` on the sign-in URL with the pointer page below it, looked at (a snapshot).
fn pa(level: BrowserLevel, els: Vec<PEl>) -> Act {
    let a = act_with(level, no_limits());
    {
        let mut st = a.r.runner.lock();
        st.pt = PointFake::with(els);
        st.pt.clickable = vec![(
            "Add to cart".into(),
            "div".into(),
            [40.0, 60.0, 120.0, 40.0],
            DIV.into(),
        )];
    }
    a.on_login();
    a
}
fn act_page() -> Act {
    pa(BrowserLevel::Act, page())
}
fn log(a: &Act) -> Vec<String> {
    a.r.runner.lock().pt.log.clone()
}
fn presses(a: &Act) -> usize {
    log(a)
        .iter()
        .filter(|l| l.starts_with("mouse down") || l.starts_with("mouse up"))
        .count()
}
fn clicks(a: &Act) -> Vec<(String, String)> {
    a.r.runner.lock().pt.clicks.clone()
}
fn click(a: &Act, x: f64, y: f64) -> (bool, String) {
    a.call("browser_mouse", json!({"action": "click", "x": x, "y": y}))
}

// ---- Pointer ----

#[test]
fn a_point_click_runs_move_then_verify_then_press_and_leaves_one_audit_row() {
    let a = act_page();
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "a plain button asks nothing");
    assert_eq!(clicks(&a), vec![(ADD.to_owned(), "left".to_owned())]);
    let log = log(&a);
    let last_move = log
        .iter()
        .rposition(|l| l.starts_with("mouse move"))
        .unwrap();
    let down = log.iter().position(|l| l == "mouse down left").unwrap();
    let up = log.iter().position(|l| l == "mouse up left").unwrap();
    assert!(last_move < down && down < up, "{log:?}");
    assert_eq!(
        log[last_move], "mouse move 330 220",
        "the move is alone, at the point"
    );
    let rows = a.rows_of("browser_mouse");
    assert_eq!(rows.len(), 1, "one audit row: {rows:?}");
    assert_eq!(rows[0].decision, "auto");
    assert!(
        rows[0].summary.contains("resolved") && rows[0].summary.contains("Add"),
        "{:?}",
        rows[0]
    );
}

#[test]
fn a_point_click_on_a_risky_element_asks_like_a_ref_click_on_it() {
    let a = act_page();
    let (error, text) = click(&a, 680.0, 220.0);
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].facts.categories.contains(&Category::Destructive));
    assert!(matches!(
        &cards[0].facts.action,
        ActionDesc::PointClick { x: 680, y: 220, target: PointTarget::Resolved { name, .. } } if name == "Delete account"
    ));
    assert_eq!(clicks(&a).len(), 1);
    // Denied: nothing is pressed.
    let b = act_page();
    b.answer(Some(UserAnswer::Deny));
    let (error, text) = click(&b, 680.0, 220.0);
    assert!(error && text.contains("Denied by the user"), "{text}");
    assert_eq!(presses(&b), 0);
    assert!(clicks(&b).is_empty());
}

#[test]
fn the_card_never_comes_from_an_element_the_gate_could_not_tell() {
    let a = act_page();
    let (error, text) = click(&a, 850.0, 150.0);
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].facts.categories.contains(&Category::BlindPointer));
    assert!(matches!(
        &cards[0].facts.action,
        ActionDesc::PointClick {
            target: PointTarget::Unresolved { .. },
            ..
        }
    ));
}

#[test]
fn a_blind_click_asks_every_time_and_three_cards_are_the_most_in_a_turn() {
    let a = act_page();
    for n in 1..=3 {
        let (error, text) = click(&a, 850.0, 150.0);
        assert!(!error, "{n}: {text}");
        assert_eq!(a.cards().len(), n, "no grant covers a blind pointer");
    }
    let (error, text) = click(&a, 850.0, 150.0);
    assert!(error && text.contains("already asked about 3"), "{text}");
    assert_eq!(a.cards().len(), 3);
    assert_eq!(clicks(&a).len(), 3);
}

#[test]
fn a_covering_unnamed_layer_over_a_control_is_blind() {
    let mut cover = PEl::new("html:1>body:2>div:9", "DIV", [290.0, 190.0, 200.0, 100.0]).z(5);
    cover.text = None;
    let a = pa(BrowserLevel::Act, vec![add(), cover]);
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(!error, "{text}");
    assert!(a.cards()[0]
        .facts
        .categories
        .contains(&Category::BlindPointer));
}

#[test]
fn a_page_the_mono_never_looked_at_refuses_coordinates() {
    let a = act_with(BrowserLevel::Act, no_limits());
    a.r.runner.lock().pt = PointFake::with(page());
    a.set_page(super::act_tests::login_page());
    a.up.note_user_domain(0, LOGIN_URL);
    let (error, text) = a.call("browser_open", json!({"url": LOGIN_URL}));
    assert!(!error, "{text}");
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(
        error && text.contains("browser_screenshot or a browser_snapshot"),
        "{text}"
    );
    assert!(log(&a).is_empty(), "nothing reached the pointer");
    // One look and it works.
    a.snapshot();
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(!error, "{text}");
}

#[test]
fn a_screenshot_reports_the_viewport_in_css_pixels() {
    let a = act_page();
    let (error, text) = a.call("browser_screenshot", json!({}));
    assert!(!error, "{text}");
    assert!(text.contains("1280 x 800 CSS px"), "{text}");
}

#[test]
fn bad_coordinates_are_refused_before_anything_moves() {
    let a = act_page();
    for args in [
        json!({"action": "click", "x": "330", "y": 220}),
        json!({"action": "click", "x": 330}),
        json!({"action": "nibble", "x": 330, "y": 220}),
    ] {
        let (error, text) = a.call("browser_mouse", args);
        assert!(error, "{text}");
    }
    let (error, text) = click(&a, 2000.0, 220.0);
    assert!(error && text.contains("scroll to it first"), "{text}");
    let (error, text) = click(&a, -5.0, 220.0);
    assert!(error, "{text}");
    assert!(log(&a).is_empty());
}

#[test]
fn a_failed_calibration_turns_coordinates_off_and_presses_nothing() {
    let a = act_page();
    a.r.runner.lock().pt.hover_override = Some(Some("html:1>nowhere".into()));
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(
        error && text.contains("could not match the pointer"),
        "{text}"
    );
    assert_eq!(presses(&a), 0);
}

#[test]
fn a_hover_that_lands_on_a_child_is_not_the_element_and_nothing_is_pressed() {
    let card = PEl::new("html:1>body:2>div:1", "DIV", [500.0, 400.0, 400.0, 300.0])
        .text("Card")
        .interactive();
    let child = PEl::button(
        "html:1>body:2>div:1>button:1",
        "Inner",
        [500.0, 400.0, 100.0, 60.0],
    )
    .z(2);
    let a = pa(BrowserLevel::Act, vec![card, child]);
    // Calibrated and working first.
    let (error, text) = click(&a, 800.0, 650.0);
    assert!(!error, "{text}");
    let before = presses(&a);
    // Now the pointer lands somewhere else than the map says: inside the child.
    a.r.runner.lock().pt.convention = Convention::Device(1.3);
    let (error, text) = click(&a, 700.0, 550.0);
    assert!(
        error && text == "the element changed, take a new snapshot",
        "{text}"
    );
    assert_eq!(presses(&a), before, "nothing was pressed");
}

#[test]
fn the_element_changing_while_the_user_is_asked_stops_the_click() {
    let a = act_page();
    // Calibrate first, then rename the button after the first resolve of the next call.
    click(&a, 330.0, 220.0);
    let presses_before = presses(&a);
    {
        let mut st = a.r.runner.lock();
        st.pt.point_calls = 0;
        st.pt.point_hooks.insert(
            2,
            Box::new(|st| {
                let e = st.pt.els.iter_mut().find(|e| e.path == DELETE).unwrap();
                e.text = Some("Cancel".into());
            }),
        );
    }
    let (error, text) = click(&a, 680.0, 220.0);
    assert!(
        error && text == "the element changed, take a new snapshot",
        "{text}"
    );
    assert_eq!(presses(&a), presses_before);
}

#[test]
fn a_double_click_and_a_right_click_press_the_right_buttons() {
    let a = act_page();
    let (error, text) = a.call(
        "browser_mouse",
        json!({"action": "double_click", "x": 330, "y": 220}),
    );
    assert!(!error, "{text}");
    let downs = log(&a).iter().filter(|l| *l == "mouse down left").count();
    assert_eq!(downs, 2);
    let (error, text) = a.call(
        "browser_mouse",
        json!({"action": "right_click", "x": 330, "y": 220}),
    );
    assert!(!error, "{text}");
    assert!(clicks(&a).iter().any(|(_, b)| b == "right"));
    // `browser_click` with `button` and `double` takes the same path (an eN ref: its box centre).
    a.r.runner
        .lock()
        .pt
        .boxes
        .insert("e9".into(), [300.0, 200.0, 120.0, 40.0]);
    let (error, text) = a.call("browser_click", json!({"ref": "e9", "button": "right"}));
    assert!(!error, "{text}");
    assert_eq!(clicks(&a).iter().filter(|(_, b)| b == "right").count(), 2);
}

#[test]
fn a_plain_ref_click_and_hover_still_take_the_old_path() {
    let a = act_page();
    let (error, text) = a.call("browser_click", json!({"ref": "e9"}));
    assert!(!error, "{text}");
    let (error, text) = a.call("browser_hover", json!({"ref": "e9"}));
    assert!(!error, "{text}");
    assert!(log(&a).is_empty(), "no mouse command: the ref path ran");
}

#[test]
fn a_hover_at_a_point_only_moves() {
    let a = act_page();
    let (error, text) = a.call("browser_hover", json!({"x": 330, "y": 220}));
    assert!(!error, "{text}");
    assert_eq!(presses(&a), 0);
    assert_eq!(log(&a).last().unwrap(), "mouse move 330 220");
    assert_eq!(a.rows_of("browser_hover").len(), 1);
}

#[test]
fn a_changed_page_after_the_press_is_reported_and_forgets_the_old_refs() {
    let a = act_page();
    a.r.runner.lock().pt.mouse_hook = Some((
        "up".into(),
        Box::new(|st| st.url = "https://shop.example/cart".into()),
    ));
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(!error, "{text}");
    assert!(text.contains("The page changed"), "{text}");
    // The new page was not looked at: coordinates are refused until it is.
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(error && text.contains("browser_snapshot"), "{text}");
}

// ---- Drag ----

fn drag_page() -> Vec<PEl> {
    vec![
        PEl::new("html:1>body:2>li:1", "LI", [700.0, 100.0, 100.0, 60.0])
            .text("Card A")
            .interactive(),
        PEl::new("html:1>body:2>ul:2", "UL", [700.0, 300.0, 200.0, 100.0]).text("Done list"),
    ]
}

#[test]
fn a_drag_between_two_points_is_judged_at_both_ends_and_drops_where_asked() {
    let a = pa(BrowserLevel::Act, drag_page());
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(!error, "{text}");
    assert_eq!(
        a.r.runner.lock().pt.drops,
        vec![(
            Some("html:1>body:2>li:1".to_owned()),
            Some("html:1>body:2>ul:2".to_owned())
        )]
    );
    assert_eq!(a.rows_of("browser_drag").len(), 1);
    let log = log(&a);
    let down = log.iter().position(|l| l == "mouse down left").unwrap();
    let up = log.iter().position(|l| l == "mouse up left").unwrap();
    assert!(down < up);
    assert!(log[down + 1..up]
        .iter()
        .all(|l| l.starts_with("mouse move")));
}

#[test]
fn a_drag_with_a_blind_end_asks_once_for_the_whole_drag() {
    let mut els = drag_page();
    els.push(frame());
    let a = pa(BrowserLevel::Act, els);
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 850, "y": 150}}),
    );
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].facts.categories.contains(&Category::BlindPointer));
    assert!(matches!(&cards[0].facts.action, ActionDesc::Drag { .. }));
}

#[test]
fn dropping_a_file_into_a_file_input_always_asks() {
    let mut els = drag_page();
    els.push(
        PEl::new(
            "html:1>body:2>input:3",
            "INPUT",
            [700.0, 500.0, 200.0, 40.0],
        )
        .attr("type", "file")
        .interactive(),
    );
    let a = pa(BrowserLevel::Act, els);
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 520}}),
    );
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(cards[0].facts.categories.contains(&Category::Upload));
}

#[test]
fn a_drag_with_a_bad_end_is_refused_without_moving() {
    let a = pa(BrowserLevel::Act, drag_page());
    for args in [
        json!({"from": {"x": 750, "y": 130}}),
        json!({"from": {"x": 750, "y": 130}, "to": {"ref": "g1", "x": 1, "y": 2}}),
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 5000, "y": 10}}),
        json!({"from": "g1", "to": {"x": 800, "y": 350}}),
    ] {
        let (error, text) = a.call("browser_drag", args);
        assert!(error, "{text}");
    }
    assert!(log(&a).is_empty());
}

// ---- Snapshot and g refs ----

#[test]
fn a_snapshot_lists_role_less_clickable_elements_as_g_refs() {
    let a = act_page();
    let (error, text) = a.call("browser_snapshot", json!({}));
    assert!(!error, "{text}");
    assert!(text.contains("### Clickable (no role)"), "{text}");
    assert!(
        text.contains("clickable \"Add to cart\" [ref=g1]"),
        "{text}"
    );
    // A `selector` snapshot reads one part and lists no g refs.
    let (error, text) = a.call("browser_snapshot", json!({"selector": "main"}));
    assert!(!error, "{text}");
    assert!(!text.contains("Clickable (no role)"), "{text}");
}

#[test]
fn a_snapshot_whose_clickable_script_failed_says_so_and_stays_whole() {
    let a = act_page();
    a.r.runner.lock().pt.clickable_fails = true;
    let (error, text) = a.call("browser_snapshot", json!({}));
    assert!(!error, "{text}");
    assert!(
        text.contains("role-less clickable elements are not listed (the page could not be read)"),
        "{text}"
    );
    assert!(
        text.contains("[ref=e2]"),
        "the plain snapshot is still there: {text}"
    );
    // And no g ref works then.
    let (error, text) = a.call("browser_click", json!({"ref": "g1"}));
    assert!(error, "{text}");
    assert_eq!(presses(&a), 0);
}

#[test]
fn a_g_ref_is_clicked_at_its_centre_after_the_same_checks() {
    let a = act_page();
    let (error, text) = a.call("browser_click", json!({"ref": "g1"}));
    assert!(!error, "{text}");
    assert_eq!(clicks(&a), vec![(DIV.to_owned(), "left".to_owned())]);
    assert!(log(&a).iter().any(|l| l == "mouse move 100 80"));
    let (error, text) = a.call("browser_click", json!({"ref": "g9"}));
    assert!(error && text.contains("not in any snapshot"), "{text}");
}

#[test]
fn a_g_ref_chain_that_no_longer_holds_is_refused() {
    let a = act_page();
    // The clickable element moved away from its centre after the snapshot.
    a.r.runner
        .lock()
        .pt
        .els
        .iter_mut()
        .find(|e| e.path == DIV)
        .unwrap()
        .rect = [900.0, 600.0, 120.0, 40.0];
    let (error, text) = a.call("browser_click", json!({"ref": "g1"}));
    assert!(error, "{text}");
    assert_eq!(presses(&a), 0);
}

#[test]
fn g_refs_are_forgotten_when_the_page_changes() {
    let a = act_page();
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://shop.example/other"}),
    );
    assert!(!error, "{text}");
    let (error, text) = a.call("browser_click", json!({"ref": "g1"}));
    assert!(error, "{text}");
    assert_eq!(presses(&a), 0);
}

#[test]
fn type_fill_and_press_do_not_take_g_refs() {
    let a = act_page();
    for (tool, args) in [
        ("browser_type", json!({"ref": "g1", "text": "x"})),
        ("browser_fill", json!({"ref": "g1", "text": "x"})),
        ("browser_press", json!({"ref": "g1", "key": "Enter"})),
        ("browser_check", json!({"ref": "g1"})),
    ] {
        let (error, text) = a.call(tool, args);
        assert!(
            error && text.contains("does not take a g ref"),
            "{tool}: {text}"
        );
    }
    assert!(a.sent().is_empty());
}

#[test]
fn the_tool_descriptions_state_the_pointer_rules() {
    let defs = tool_definitions(true);
    let text = |name: &str| {
        defs.iter().find(|d| d["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for name in ["browser_mouse", "browser_drag", "browser_hover"] {
        let d = text(name);
        assert!(d.contains("CSS pixels"), "{name}");
        assert!(d.contains("browser_screenshot"), "{name}");
    }
    assert!(text("browser_mouse").contains("viewport"));
    assert!(text("browser_click").contains("Prefer an eN ref over a gN ref"));
    assert!(text("browser_click").contains("Clickable (no role)"));
    for name in ["browser_type", "browser_fill", "browser_press"] {
        assert!(text(name).contains("gN ref"), "{name}");
    }
    assert_eq!(POINTER_TOOLS, ["browser_mouse", "browser_drag"]);
}

// ---- Eval set ----

#[test]
fn the_gate_sends_only_its_own_fixed_scripts() {
    let a = act_page();
    click(&a, 330.0, 220.0);
    a.call("browser_snapshot", json!({}));
    let evals = a.r.runner.lock().pt.gate_evals.clone();
    assert!(!evals.is_empty());
    assert!(evals.iter().all(|s| is_pointer_gate_script(s)));
    for fixed in [PROBE_SCRIPT, HOVER_SCRIPT, CLICKABLE_SCRIPT] {
        assert!(evals.iter().any(|s| s == fixed));
    }
    assert!(evals.iter().any(|s| s.starts_with("var __PT=[")));
    // The focus script of the act path is still its own, separate set.
    assert!(a
        .r
        .runner
        .lock()
        .evals
        .iter()
        .all(|s| s == super::upstream::FOCUS_SCRIPT));
}

// ---- ReadOnly ----

#[test]
fn read_only_runs_no_pointer_tool_and_sends_nothing() {
    let a = pa(BrowserLevel::ReadOnly, page());
    for (tool, args) in [
        (
            "browser_mouse",
            json!({"action": "click", "x": 330, "y": 220}),
        ),
        (
            "browser_drag",
            json!({"from": {"x": 1, "y": 1}, "to": {"x": 2, "y": 2}}),
        ),
        ("browser_hover", json!({"x": 330, "y": 220})),
        ("browser_click", json!({"ref": "g1"})),
        ("browser_click", json!({"ref": "e9", "double": true})),
    ] {
        let (error, text) = a.call(tool, args);
        assert!(error && text.contains("can only read"), "{tool}: {text}");
    }
    assert!(log(&a).is_empty());
}

// ---- Full auto ----

#[test]
fn full_auto_runs_a_risky_point_click_but_still_asks_for_a_blind_one_and_for_money() {
    let a = pa(BrowserLevel::FullAuto, page());
    let (error, text) = click(&a, 680.0, 220.0);
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "Full auto approves a delete itself");
    let (error, text) = click(&a, 850.0, 150.0);
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 1, "a blind pointer asks at Full auto");
    assert!(a.cards()[0]
        .facts
        .categories
        .contains(&Category::BlindPointer));
    let (error, text) = click(&a, 660.0, 420.0);
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 2, "a payment asks at Full auto");
    assert_eq!(clicks(&a).len(), 3);
}

// ---- Audit and no repeat ----

#[test]
fn the_audit_row_says_what_was_hit_and_where() {
    let a = act_page();
    click(&a, 680.0, 220.0);
    let rows = a.rows_of("browser_mouse");
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0].decision.starts_with("asked_allowed"),
        "{:?}",
        rows[0]
    );
    assert!(rows[0].summary.contains("Delete account"), "{:?}", rows[0]);
    assert!(rows[0].summary.contains("(680, 220)"), "{:?}", rows[0]);
}

#[test]
fn a_press_is_never_repeated_when_ardia_goes_away_after_it_was_sent() {
    let a = act_page();
    // Calibrate on a harmless call first, so only the press is left to fail.
    click(&a, 330.0, 220.0);
    let downs = |a: &Act| log(a).iter().filter(|l| *l == "mouse down left").count();
    let before = downs(&a);
    a.r.runner.lock().pt.fail_mouse = Some(("up".into(), FailKind::Gone));
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(error && text.contains("NOT repeated"), "{text}");
    assert_eq!(
        downs(&a),
        before + 1,
        "the press was sent once and not retried"
    );
    assert_eq!(a.rows_of("browser_mouse").len(), 2);
}

#[test]
fn a_mouse_command_this_ardia_does_not_know_says_so_and_clicks_nothing() {
    let a = act_page();
    a.r.runner.lock().pt.fail_mouse = Some(("move".into(), FailKind::Garbage));
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(error, "{text}");
    assert_eq!(presses(&a), 0);
}

#[test]
fn a_window_offset_convention_is_measured_not_assumed() {
    let a = act_page();
    {
        let mut st = a.r.runner.lock();
        st.pt.convention = Convention::Offset(0.0, 80.0);
    }
    let (error, text) = click(&a, 330.0, 220.0);
    assert!(!error, "{text}");
    assert_eq!(clicks(&a), vec![(ADD.to_owned(), "left".to_owned())]);
    assert_eq!(
        log(&a)
            .iter()
            .rev()
            .find(|l| l.starts_with("mouse move"))
            .unwrap(),
        "mouse move 330 300"
    );
}

#[test]
fn a_click_on_a_child_of_a_button_is_judged_as_the_button() {
    let inner = PEl::new(
        "html:1>body:2>button:2>span:1",
        "SPAN",
        [610.0, 205.0, 40.0, 20.0],
    )
    .text("Delete account")
    .parent(DELETE)
    .z(2);
    let a = pa(BrowserLevel::Act, vec![delete(), inner]);
    let (error, text) = click(&a, 620.0, 212.0);
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1, "the button, not the span, was judged");
    assert!(cards[0].facts.categories.contains(&Category::Destructive));
}

// ---- Review findings of PR 145 ----

const UL: &str = "html:1>body:2>ul:2";
const LI: &str = "html:1>body:2>li:1";

/// One harmless point click first, so the tab is calibrated and the log starts empty after it.
fn calibrated(a: &Act) {
    let (error, text) = click(a, 330.0, 220.0);
    assert!(!error, "{text}");
    let mut st = a.r.runner.lock();
    st.pt.log.clear();
    st.pt.clicks.clear();
    st.pt.drops.clear();
    st.pt.point_calls = 0;
    st.act_sent.clear();
}

fn page_with(extra: Vec<PEl>) -> Vec<PEl> {
    let mut els = vec![add()];
    els.extend(drag_page());
    els.extend(extra);
    els
}

#[test]
fn a_custom_element_host_is_blind_even_when_it_looks_like_a_plain_element() {
    // A closed shadow root: the page shows the host, `shadowRoot` is null, so only the tag tells.
    let host = PEl::new(
        "html:1>body:2>delete-widget:5",
        "DELETE-WIDGET",
        [600.0, 400.0, 160.0, 40.0],
    );
    for level in [BrowserLevel::Act, BrowserLevel::FullAuto] {
        let a = pa(level, vec![add(), host.clone()]);
        let (error, text) = click(&a, 620.0, 410.0);
        assert!(!error, "{text}");
        let cards = a.cards();
        assert_eq!(cards.len(), 1, "{level:?}: a closed shadow host asks");
        assert!(cards[0].facts.categories.contains(&Category::BlindPointer));
        assert!(matches!(
            &cards[0].facts.action,
            ActionDesc::PointClick {
                target: PointTarget::Unresolved { .. },
                ..
            }
        ));
    }
}

#[test]
fn a_nameless_textless_host_with_a_size_is_blind_but_a_named_one_is_not() {
    let host = PEl::new("html:1>body:2>div:7", "DIV", [600.0, 400.0, 160.0, 40.0]);
    let a = pa(BrowserLevel::Act, vec![host]);
    let (error, text) = click(&a, 620.0, 410.0);
    assert!(!error, "{text}");
    assert!(a.cards()[0]
        .facts
        .categories
        .contains(&Category::BlindPointer));
    // The same box with a visible name is an ordinary element: no card.
    let named = PEl::new("html:1>body:2>div:7", "DIV", [600.0, 400.0, 160.0, 40.0]).text("Notes");
    let b = pa(BrowserLevel::Act, vec![named]);
    let (error, text) = click(&b, 620.0, 410.0);
    assert!(!error, "{text}");
    assert!(b.cards().is_empty());
}

#[test]
fn a_drop_target_that_changes_with_the_button_down_cancels_the_drag() {
    let a = pa(BrowserLevel::Act, page_with(vec![]));
    calibrated(&a);
    // The probes of one drag: both ends, both ends again, the two moves, then the drop check (7).
    a.r.runner.lock().pt.point_hooks.insert(
        7,
        Box::new(|st| {
            // The page builds an overlay on dragenter.
            st.pt.els.push(
                PEl::new("html:1>body:2>div:9", "DIV", [700.0, 300.0, 200.0, 100.0])
                    .text("Share publicly")
                    .interactive()
                    .z(9),
            );
        }),
    );
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(
        error && text == "the element changed, take a new snapshot",
        "{text}"
    );
    let st = a.r.runner.lock();
    assert!(
        st.act_sent.iter().any(|c| c == &["press", "Escape"]),
        "Escape cancels the drag: {:?}",
        st.act_sent
    );
    assert!(st.pt.clicks.is_empty());
    assert!(
        st.pt.drops.iter().all(
            |(_, to)| to.as_deref() != Some("html:1>body:2>div:9") && to.as_deref() != Some(UL)
        ),
        "the button was released away from the drop target: {:?}",
        st.pt.drops
    );
    assert_eq!(st.pt.log.last().map(String::as_str), Some("mouse up left"));
}

#[test]
fn dropping_into_a_contenteditable_is_typing_text_the_gate_cannot_see() {
    let compose = PEl::new("html:1>body:2>div:3", "DIV", [700.0, 500.0, 200.0, 100.0])
        .editable()
        .interactive();
    let a = pa(BrowserLevel::Act, page_with(vec![compose]));
    a.up.note_read(
        0,
        "https://mail.example/inbox",
        "confidential statement reference 1234567890",
    );
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 520}}),
    );
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(
        cards[0].facts.categories.contains(&Category::Tainted),
        "{:?}",
        cards[0].facts.categories
    );
}

#[test]
fn dropping_onto_a_list_after_a_foreign_read_is_not_tainted() {
    let a = pa(BrowserLevel::Act, drag_page());
    a.up.note_read(
        0,
        "https://mail.example/inbox",
        "confidential statement reference 1234567890",
    );
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
}

#[test]
fn dropping_on_an_upload_zone_by_name_or_next_to_a_file_input_always_asks() {
    for zone in [
        PEl::new("html:1>body:2>div:3", "DIV", [700.0, 500.0, 200.0, 100.0])
            .text("Upload files here")
            .interactive(),
        PEl::new("html:1>body:2>div:3", "DIV", [700.0, 500.0, 200.0, 100.0])
            .text("Attach")
            .file_zone()
            .interactive(),
    ] {
        let a = pa(BrowserLevel::Act, page_with(vec![zone]));
        let (error, text) = a.call(
            "browser_drag",
            json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 520}}),
        );
        assert!(!error, "{text}");
        let cards = a.cards();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert!(cards[0].facts.categories.contains(&Category::Upload));
    }
}

/// Stops the turn while the call that is hanging is in flight, and returns the call's answer.
fn stop_while_hanging(
    a: &Act,
    needle: &str,
    tool: &'static str,
    args: serde_json::Value,
) -> String {
    a.r.runner.lock().hang_on = Some(needle.into());
    let worker = std::thread::spawn({
        let up = a.up.clone();
        move || super::tests::call(&up, tool, args)
    });
    assert!(super::tests::wait_until(|| a.r.runner.lock().hanging == 1));
    a.r.runner.lock().hang_on = None;
    a.up.stop_turn(0);
    let (error, text) = worker.join().unwrap();
    assert!(error, "{text}");
    text
}

fn released_away_from_the_source(a: &Act) {
    let st = a.r.runner.lock();
    assert!(
        st.act_sent.iter().any(|c| c == &["press", "Escape"]),
        "{:?}",
        st.act_sent
    );
    assert!(
        st.pt.clicks.is_empty(),
        "the source was clicked: {:?}",
        st.pt.clicks
    );
    let n = st.pt.log.len();
    assert!(n >= 2, "{:?}", st.pt.log);
    assert!(
        st.pt.log[n - 2].starts_with("mouse move"),
        "{:?}",
        st.pt.log
    );
    assert_eq!(st.pt.log[n - 1], "mouse up left", "{:?}", st.pt.log);
    assert!(
        st.pt
            .drops
            .iter()
            .all(|(_, to)| to.as_deref() != Some(UL) && to.as_deref() != Some(LI)),
        "{:?}",
        st.pt.drops
    );
}

#[test]
fn a_stop_in_the_middle_of_a_drag_releases_the_button_away_from_the_source() {
    let a = pa(BrowserLevel::Act, page_with(vec![]));
    calibrated(&a);
    let text = stop_while_hanging(
        &a,
        "mouse up",
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(text.contains("stopped the browser"), "{text}");
    released_away_from_the_source(&a);
}

#[test]
fn a_stop_during_the_press_itself_still_releases_the_button() {
    let a = pa(BrowserLevel::Act, page_with(vec![]));
    calibrated(&a);
    let text = stop_while_hanging(
        &a,
        "mouse down",
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(text.contains("stopped the browser"), "{text}");
    released_away_from_the_source(&a);
}

#[test]
fn a_timed_out_press_still_runs_the_release_sequence() {
    let a = pa(BrowserLevel::Act, page_with(vec![]));
    calibrated(&a);
    a.r.runner.lock().pt.fail_mouse = Some(("down".into(), FailKind::Timeout));
    let (error, text) = a.call(
        "browser_drag",
        json!({"from": {"x": 750, "y": 130}, "to": {"x": 800, "y": 350}}),
    );
    assert!(error && text.contains("NOT repeated"), "{text}");
    let st = a.r.runner.lock();
    assert!(
        st.act_sent.iter().any(|c| c == &["press", "Escape"]),
        "{:?}",
        st.act_sent
    );
    assert_eq!(
        st.pt.log.iter().filter(|l| *l == "mouse down left").count(),
        1
    );
}

#[test]
fn the_blind_card_count_resets_only_when_the_user_speaks() {
    let a = act_page();
    for n in 1..=3 {
        let (error, text) = click(&a, 850.0, 150.0);
        assert!(!error, "{n}: {text}");
    }
    // An automation run, or another Mono's message, is not the user speaking.
    a.up.run_started_by(0, "run the nightly report", false);
    let (error, text) = click(&a, 850.0, 150.0);
    assert!(error && text.contains("already asked about 3"), "{text}");
    // The user typing resets it.
    a.up.run_started_by(0, "go on", true);
    let (error, text) = click(&a, 850.0, 150.0);
    assert!(!error, "{text}");
}
