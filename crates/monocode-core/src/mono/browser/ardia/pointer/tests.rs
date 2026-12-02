//! Tests of the pointer core. Pure and table driven: no process, no page, no clock.
//!
//! NOTE ON THE FIXTURES (JSON cannot carry a comment, so the note lives here). Every
//! `ardia/fixtures/real_*.json` and `browse_snapshot_clickable_real.json` is a REAL recording from
//! Ardia 0.7.0 on 2026-12-02 (a local test page at `http://127.0.0.1:8765/`): the probe set, the
//! `:hover` probe, the point replies (background image div, closed shadow host, same-origin iframe,
//! transparent overlay, contenteditable), the clickable candidates, the mouse acknowledgements, the
//! `dblclick` reply, `get box` and its `unknown_ref` failure, the `input_not_delivered` failures of
//! a move, a release and `Escape` during an HTML5 drag, the page's own drag log, and a snapshot
//! with `clickable [..]` suffixes. The other fixtures, `point_resolve_*.json`, `hover_probe.json`,
//! `probe_set.json` and `clickable_candidates.json`, are still HAND-WRITTEN from the shapes of the
//! fixed scripts (they cover cases the recordings do not, such as a link, a form button and a
//! canvas).
use serde_json::{json, Value};

use super::adapter::*;
use super::calibrate::*;
use super::coord::*;
use super::resolve::*;
use super::scripts::*;

const POINT_LINK: &str = include_str!("../fixtures/point_resolve_link.json");
const POINT_BUTTON: &str = include_str!("../fixtures/point_resolve_button.json");
const POINT_COVERED: &str = include_str!("../fixtures/point_resolve_covered.json");
const POINT_IFRAME: &str = include_str!("../fixtures/point_resolve_iframe.json");
const POINT_CANVAS: &str = include_str!("../fixtures/point_resolve_canvas.json");
const HOVER_PROBE: &str = include_str!("../fixtures/hover_probe.json");
const PROBE_SET: &str = include_str!("../fixtures/probe_set.json");
const CLICKABLE: &str = include_str!("../fixtures/clickable_candidates.json");
const REAL_PROBE_SET: &str = include_str!("../fixtures/real_probe_set.json");
const REAL_HOVER: &str = include_str!("../fixtures/real_hover_probe.json");
const REAL_BGDIV: &str = include_str!("../fixtures/real_point_bgdiv.json");
const REAL_SHADOW: &str = include_str!("../fixtures/real_point_shadow_host.json");
const REAL_IFRAME: &str = include_str!("../fixtures/real_point_iframe.json");
const REAL_OVERLAY: &str = include_str!("../fixtures/real_point_overlay.json");
const REAL_EDITABLE: &str = include_str!("../fixtures/real_point_contenteditable.json");
const REAL_CLICKABLE: &str = include_str!("../fixtures/real_clickable_candidates.json");
const REAL_BOX: &str = include_str!("../fixtures/real_get_box.json");
const REAL_BOX_UNKNOWN: &str = include_str!("../fixtures/real_get_box_unknown_ref.json");
const REAL_MOVE: &str = include_str!("../fixtures/real_mouse_move.json");
const REAL_DOWN: &str = include_str!("../fixtures/real_mouse_down.json");
const REAL_UP: &str = include_str!("../fixtures/real_mouse_up.json");
const REAL_DBLCLICK: &str = include_str!("../fixtures/real_mouse_dblclick.json");
const REAL_BAD_BUTTON: &str = include_str!("../fixtures/real_mouse_bad_button.json");
const REAL_MOVE_NOT_DELIVERED: &str =
    include_str!("../fixtures/real_mouse_move_not_delivered.json");
const REAL_UP_NOT_DELIVERED: &str = include_str!("../fixtures/real_drag_up.json");
const REAL_ESCAPE_NOT_DELIVERED: &str = include_str!("../fixtures/real_press_escape_in_drag.json");
const REAL_DRAG_LOG: &str = include_str!("../fixtures/real_drag_log.json");
const REAL_DRAG_HOVER: &str = include_str!("../fixtures/real_drag_hover_at_drop.json");

/// The `data` of a fixture envelope.
fn data(fixture: &str) -> Value {
    serde_json::from_str::<Value>(fixture).expect("fixture is JSON")["data"].clone()
}

/// An `eval` reply carrying `result` as the script's string.
fn eval_reply(result: &str) -> Value {
    json!({"origin": "https://x.example", "result": result})
}

fn point(fixture: &str) -> PointInfo {
    parse_point(&data(fixture)).expect("fixture parses")
}

/// The fixture's script result as a mutable JSON value, and back into an eval reply.
fn result_of(fixture: &str) -> Value {
    serde_json::from_str(data(fixture)["result"].as_str().unwrap()).unwrap()
}
fn reply_of(v: &Value) -> Value {
    eval_reply(&v.to_string())
}

// ---- parsing the fixtures ----

#[test]
fn the_link_fixture_resolves_to_the_anchor() {
    let r = classify_resolution(&point(POINT_LINK), Some((1280.0, 800.0))).unwrap();
    assert_eq!(r.top.tag, "SPAN");
    let a = r.effective();
    assert_eq!(a.tag, "A");
    assert_eq!(
        a.href.as_deref(),
        Some("https://www.iana.org/domains/example")
    );
    assert_eq!(a.shown_name(), "Read more");
}

#[test]
fn the_button_fixture_keeps_the_form_signals() {
    let r = classify_resolution(&point(POINT_BUTTON), None).unwrap();
    let b = r.effective();
    assert_eq!(b.tag, "BUTTON");
    assert_eq!(b.input_type.as_deref(), Some("submit"));
    assert_eq!(b.form, Some(0));
    assert_eq!(
        b.form_action.as_deref(),
        Some("https://shop.example/cart/add")
    );
    assert_eq!(b.submit_text.as_deref(), Some("Add to cart"));
    assert!(!b.disabled && !r.covered);
}

#[test]
fn covered_iframe_and_canvas_fixtures_are_unresolved() {
    assert_eq!(
        classify_resolution(&point(POINT_COVERED), None).unwrap_err(),
        Unresolved::CoveredByOverlay
    );
    assert_eq!(
        classify_resolution(&point(POINT_IFRAME), None).unwrap_err(),
        Unresolved::Frame
    );
    assert_eq!(
        classify_resolution(&point(POINT_CANVAS), None).unwrap_err(),
        Unresolved::Canvas
    );
}

#[test]
fn a_covering_layer_with_a_name_is_the_element_that_gets_the_click() {
    let mut v = result_of(POINT_COVERED);
    v["top"]["text"] = json!("Accept cookies");
    let info = parse_point(&reply_of(&v)).unwrap();
    let r = classify_resolution(&info, None).unwrap();
    assert!(r.covered);
    assert_eq!(r.top.shown_name(), "Accept cookies");
    assert_eq!(r.interactive.as_ref().unwrap().shown_name(), "Pay now");
}

#[test]
#[allow(clippy::type_complexity)]
fn the_view_and_flag_rules_make_a_point_unresolved() {
    let base = result_of(POINT_BUTTON);
    let mut cases: Vec<(&str, Value, Option<(f64, f64)>, Unresolved)> = Vec::new();
    let mut with = |label, edit: &dyn Fn(&mut Value), size, want| {
        let mut v = base.clone();
        edit(&mut v);
        cases.push((label, v, size, want));
    };
    with(
        "pinch",
        &|v| v["view"]["scale"] = json!(2),
        None,
        Unresolved::PinchZoom,
    );
    with(
        "offset left",
        &|v| v["view"]["ol"] = json!(12),
        None,
        Unresolved::ViewportOffset,
    );
    with(
        "offset top",
        &|v| v["view"]["ot"] = json!(3),
        None,
        Unresolved::ViewportOffset,
    );
    with(
        "size",
        &|_| {},
        Some((1000.0, 800.0)),
        Unresolved::SizeChanged,
    );
    with(
        "height",
        &|_| {},
        Some((1280.0, 700.0)),
        Unresolved::SizeChanged,
    );
    with(
        "outside",
        &|v| v["pt"] = json!([1300, 10]),
        None,
        Unresolved::OutsideViewport,
    );
    with(
        "shadow",
        &|v| v["flags"]["shadow"] = json!(true),
        None,
        Unresolved::Shadow,
    );
    with(
        "transform",
        &|v| v["flags"]["transform"] = json!(true),
        None,
        Unresolved::Transform,
    );
    with(
        "iframe flag",
        &|v| v["flags"]["iframe"] = json!(true),
        None,
        Unresolved::Frame,
    );
    with(
        "canvas flag",
        &|v| v["flags"]["canvas"] = json!(true),
        None,
        Unresolved::Canvas,
    );
    with(
        "frame tag",
        &|v| v["top"]["tag"] = json!("object"),
        None,
        Unresolved::Frame,
    );
    with(
        "nothing",
        &|v| v["top"] = Value::Null,
        None,
        Unresolved::NothingThere,
    );
    for (label, v, size, want) in cases {
        let info = match parse_point(&reply_of(&v)) {
            Ok(i) => i,
            Err(e) => {
                assert_eq!(e, want, "{label}");
                continue;
            }
        };
        assert_eq!(
            classify_resolution(&info, size).unwrap_err(),
            want,
            "{label}"
        );
    }
}

#[test]
fn a_reply_that_does_not_parse_is_unresolved() {
    let good = result_of(POINT_BUTTON);
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut v = good.clone();
        f(&mut v);
        reply_of(&v)
    };
    let bad: Vec<(&str, Value, Unresolved)> = vec![
        ("no result", json!({}), Unresolved::NoReply),
        ("number result", json!({"result": 5}), Unresolved::NoReply),
        ("not json", eval_reply("not json"), Unresolved::NoReply),
        ("array", eval_reply("[1]"), Unresolved::NoReply),
        ("string", eval_reply("\"x\""), Unresolved::NoReply),
        ("null", eval_reply("null"), Unresolved::NothingThere),
        (
            "no flags",
            edit(&|v| {
                v.as_object_mut().unwrap().remove("flags");
            }),
            Unresolved::NoReply,
        ),
        (
            "flag not bool",
            edit(&|v| v["flags"]["canvas"] = json!("no")),
            Unresolved::NoReply,
        ),
        (
            "no view",
            edit(&|v| v["view"] = Value::Null),
            Unresolved::NoReply,
        ),
        (
            "tag not text",
            edit(&|v| v["top"]["tag"] = json!(7)),
            Unresolved::NoReply,
        ),
        (
            "no path",
            edit(&|v| v["top"]["path"] = Value::Null),
            Unresolved::NoReply,
        ),
        (
            "short rect",
            edit(&|v| v["top"]["rect"] = json!([1, 2, 3])),
            Unresolved::NoReply,
        ),
        (
            "nan like rect",
            edit(&|v| v["top"]["rect"] = json!([1, 2, "x", 4])),
            Unresolved::NoReply,
        ),
        (
            "bad interactive",
            edit(&|v| v["interactive"] = json!(3)),
            Unresolved::NoReply,
        ),
        (
            "chain not first",
            edit(&|v| v["chain"][0] = json!("other")),
            Unresolved::NoReply,
        ),
        (
            "empty chain",
            edit(&|v| v["chain"] = json!([])),
            Unresolved::NoReply,
        ),
        (
            "long chain",
            edit(&|v| v["chain"] = json!(vec!["a"; 13])),
            Unresolved::NoReply,
        ),
        (
            "no point",
            edit(&|v| v["pt"] = json!([1])),
            Unresolved::NoReply,
        ),
    ];
    for (label, reply, want) in bad {
        assert_eq!(parse_point(&reply).unwrap_err(), want, "{label}");
    }
}

#[test]
fn page_text_is_clipped_and_stripped() {
    let mut v = result_of(POINT_BUTTON);
    v["top"]["text"] = json!(format!("Pay\u{7}\n now{}", "x".repeat(500)));
    v["interactive"] = Value::Null;
    let info = parse_point(&reply_of(&v)).unwrap();
    let text = info.top.unwrap().text.unwrap();
    assert_eq!(text.chars().count(), 80);
    assert!(text.starts_with("Pay now") && !text.chars().any(char::is_control));
}

#[test]
fn reasons_are_sentences() {
    for u in [
        Unresolved::NoReply,
        Unresolved::Frame,
        Unresolved::Shadow,
        Unresolved::Canvas,
        Unresolved::Transform,
        Unresolved::PinchZoom,
        Unresolved::ViewportOffset,
        Unresolved::SizeChanged,
        Unresolved::OutsideViewport,
        Unresolved::CoveredByOverlay,
        Unresolved::NothingThere,
    ] {
        assert!(u.reason().len() > 10 && !u.reason().ends_with('.'), "{u:?}");
    }
}

// ---- identity and hover ----

#[test]
fn same_identity_compares_what_a_click_would_reach() {
    let a = point(POINT_BUTTON);
    assert!(same_identity(&a, &a.clone()));
    let mut cases: Vec<(&str, PointInfo)> = Vec::new();
    let mut with = |label, edit: &dyn Fn(&mut PointInfo)| {
        let mut b = a.clone();
        edit(&mut b);
        cases.push((label, b));
    };
    with("tag", &|b| b.top.as_mut().unwrap().tag = "A".into());
    with("role", &|b| {
        b.top.as_mut().unwrap().role = Some("link".into())
    });
    with("text", &|b| {
        b.top.as_mut().unwrap().text = Some("Delete".into())
    });
    with("href", &|b| {
        b.interactive.as_mut().unwrap().href = Some("https://evil.example".into())
    });
    with("form action", &|b| {
        b.interactive.as_mut().unwrap().form_action = Some("https://evil.example".into())
    });
    with("rect", &|b| b.top.as_mut().unwrap().rect.x += 5.0);
    with("interactive gone", &|b| b.interactive = None);
    with("chain order", &|b| b.chain.swap(1, 2));
    with("view dpr", &|b| b.view.dpr = 2.0);
    with("view width", &|b| b.view.inner_w = 1000.0);
    with("flag", &|b| b.flags.covered = true);
    with("path", &|b| b.top.as_mut().unwrap().path.push('x'));
    with("input type", &|b| {
        b.top.as_mut().unwrap().input_type = Some("password".into())
    });
    with("disabled", &|b| b.top.as_mut().unwrap().disabled = true);
    with("target", &|b| {
        b.interactive.as_mut().unwrap().target = Some("_blank".into())
    });
    with("autocomplete", &|b| {
        b.interactive.as_mut().unwrap().autocomplete = Some("cc-number".into())
    });
    with("editable", &|b| b.top.as_mut().unwrap().editable = true);
    with("file zone", &|b| b.top.as_mut().unwrap().file_zone = true);
    for (label, b) in cases {
        assert!(!same_identity(&a, &b), "{label}");
    }
    let mut sub_pixel = a.clone();
    sub_pixel.top.as_mut().unwrap().rect.x += 0.3;
    assert!(same_identity(&a, &sub_pixel), "a rounded rect is the same");
}

#[test]
fn hover_matches_is_exact() {
    let card = "html:1>body:2>div:1#card";
    assert!(hover_matches(card, Some(card)));
    assert!(
        !hover_matches(card, Some("html:1>body:2>div:1#card>button:1")),
        "child"
    );
    assert!(!hover_matches(card, Some("html:1>body:2")), "parent");
    assert!(
        !hover_matches(card, Some("html:1>body:2>div:1#car")),
        "prefix"
    );
    assert!(!hover_matches(card, None));
    assert!(!hover_matches("", Some("")));
}

#[test]
fn the_hover_fixture_is_read() {
    assert_eq!(
        parse_hover(&data(HOVER_PROBE)).as_deref(),
        Some("html:1>body:2>div:1#probe-a")
    );
    assert_eq!(parse_hover(&eval_reply("null")), None);
    assert_eq!(parse_hover(&eval_reply("[1]")), None);
    assert_eq!(parse_hover(&eval_reply("\"\"")), None);
    assert_eq!(parse_hover(&json!({})), None);
}

// ---- clickable candidates and g refs ----

#[test]
fn the_clickable_fixture_is_read_and_rendered() {
    let cands = parse_clickable(&data(CLICKABLE)).unwrap();
    assert_eq!(cands.len(), 3);
    let (text, refs) = render_clickable_lines(&cands, &|s| s.to_uppercase());
    assert_eq!(
        text,
        "- clickable \"ADD TO CART\" [ref=g1] (div, 120x40)\n\
         - clickable [ref=g2] (span, 24x24)\n\
         - clickable \"MENU\" [ref=g3] (li, 60x30)\n"
    );
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[2].name, "g3");
    assert_eq!(refs[2].path, "html:1>body:2>ul:6>li:1");
    assert_eq!(refs[0].centre, CssPoint { x: 100.0, y: 80.0 });
    assert_eq!(refs[0].label, "ADD TO CART");
}

#[test]
fn a_label_cannot_break_out_of_its_quotes() {
    let c = Candidate {
        label: "a\"b\nc".into(),
        tag: "div".into(),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 10.4,
            h: 9.6,
        },
        centre: CssPoint { x: 5.0, y: 5.0 },
        path: "p".into(),
    };
    let (text, _) = render_clickable_lines(&[c], &|s| s.to_string());
    assert_eq!(text, "- clickable \"a'b'c\" [ref=g1] (div, 10x10)\n");
}

#[test]
fn clickable_replies_that_do_not_fit_give_none() {
    assert!(parse_clickable(&eval_reply("null")).is_none());
    assert!(parse_clickable(&eval_reply("{}")).is_none());
    assert!(parse_clickable(&eval_reply("not json")).is_none());
    assert!(parse_clickable(&eval_reply(r#"[{"tag":"div"}]"#)).is_none());
    assert_eq!(parse_clickable(&eval_reply("[]")).unwrap().len(), 0);
    let one = json!({"tag":"div","label":"x","rect":[0,0,5,5],"c":[2,2],"path":"p"});
    let many = Value::Array(vec![one; 100]).to_string();
    assert_eq!(parse_clickable(&eval_reply(&many)).unwrap().len(), 80);
}

#[test]
fn parse_gref_table() {
    for (input, want) in [
        ("g3", "g3"),
        ("@g3", "g3"),
        ("[ref=g3]", "g3"),
        (" g80 ", "g80"),
        ("g1", "g1"),
    ] {
        assert_eq!(parse_gref(input).unwrap(), want, "{input}");
    }
    for bad in [
        "", "g", "g0", "g81", "g100", "g1000", "g03", "e3", "G3", "g-1", "g1x", "@@g1", "[ref=g1",
        "ref=g1", "g 1", "g+1", "@e1",
    ] {
        assert!(parse_gref(bad).is_err(), "{bad}");
    }
}

// ---- coordinates ----

fn view(dpr: f64, w: f64, h: f64) -> ViewState {
    ViewState {
        dpr,
        vv_scale: 1.0,
        vv_offset_left: 0.0,
        vv_offset_top: 0.0,
        inner_w: w,
        inner_h: h,
    }
}

#[test]
fn css_points_are_validated() {
    let v = view(1.0, 1280.0, 800.0);
    assert_eq!(
        css_point(0.0, 0.0, &v).unwrap(),
        CssPoint { x: 0.0, y: 0.0 }
    );
    assert!(css_point(1279.5, 799.0, &v).is_ok());
    for (x, y) in [(1280.0, 10.0), (10.0, 800.0), (-1.0, 5.0), (5.0, -0.5)] {
        assert_eq!(
            css_point(x, y, &v).unwrap_err(),
            PointerError::OutsideViewport
        );
    }
    for (x, y) in [(f64::NAN, 1.0), (1.0, f64::INFINITY)] {
        assert!(matches!(
            css_point(x, y, &v),
            Err(PointerError::BadNumber(_))
        ));
    }
    assert!(PointerError::OutsideViewport
        .to_string()
        .contains("scroll to it first"));
}

#[test]
fn maps_apply_and_invert() {
    let p = CssPoint { x: 10.0, y: 20.0 };
    assert_eq!(
        CoordMap::identity().apply(p),
        DevicePoint { x: 10.0, y: 20.0 }
    );
    let d = CoordMap::device_pixels(2.0);
    assert_eq!(d.apply(p), DevicePoint { x: 20.0, y: 40.0 });
    assert_eq!(d.invert(d.apply(p)), p);
    let w = CoordMap::window_offset(1300.0, 880.0, 1280.0, 800.0);
    assert_eq!(w.apply(p), DevicePoint { x: 20.0, y: 100.0 });
    let neg = CoordMap::window_offset(100.0, 100.0, 200.0, 200.0);
    assert_eq!((neg.offset_x, neg.offset_y), (0.0, 0.0));
}

#[test]
fn candidate_maps_come_in_order_and_skip_degenerate_ones() {
    let kinds = |v: &ViewState, outer| {
        candidates(v, outer)
            .into_iter()
            .map(|(k, _)| k)
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&view(1.0, 1280.0, 800.0), None), [MapKind::Identity]);
    assert_eq!(
        kinds(&view(2.0, 1280.0, 800.0), Some((1280.0, 880.0))),
        [
            MapKind::Identity,
            MapKind::DevicePixels,
            MapKind::WindowOffset
        ]
    );
    assert_eq!(
        kinds(&view(1.0, 1280.0, 800.0), Some((1280.0, 800.0))),
        [MapKind::Identity]
    );
}

// ---- adapter ----

fn dp(x: f64, y: f64) -> DevicePoint {
    DevicePoint { x, y }
}

#[test]
fn numbers_are_printed_in_a_fixed_form() {
    for (v, want) in [
        (0.0, "0"),
        (-0.0, "0"),
        (12.0, "12"),
        (12.3, "12.3"),
        (12.5, "12.5"),
        (0.004, "0"),
        (100.0, "100"),
        (1279.75, "1279.75"),
    ] {
        assert_eq!(format_number(v).unwrap(), want, "{v}");
    }
    for bad in [
        -1.0,
        -0.01,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e12,
    ] {
        assert!(
            matches!(format_number(bad), Err(PointerError::BadNumber(_))),
            "{bad}"
        );
    }
}

#[test]
fn commands_have_the_verified_words_and_values() {
    let m = move_cmd(dp(12.5, 40.0)).unwrap();
    assert_eq!(
        (m.words.as_slice(), m.values.as_slice()),
        (
            &["mouse", "move"][..],
            &["12.5".to_string(), "40".to_string()][..]
        )
    );
    assert_eq!(m.value_refs(), ["12.5", "40"]);
    assert_eq!(down_cmd(Button::Left).words, ["mouse", "down", "left"]);
    assert_eq!(down_cmd(Button::Right).words, ["mouse", "down", "right"]);
    assert_eq!(up_cmd(Button::Left).words, ["mouse", "up", "left"]);
    assert!(down_cmd(Button::Left).values.is_empty());
    let click = click_cmds(Button::Right);
    assert_eq!(click, [down_cmd(Button::Right), up_cmd(Button::Right)]);
}

#[test]
fn a_double_click_is_one_dblclick_command() {
    // Measured: two down/up pairs are two plain clicks (detail 1, no `dblclick` event).
    assert_eq!(DOUBLE_CLICK_SYNTAX, DoubleClickSyntax::Dblclick);
    let cmds = double_click_cmds(dp(70.0, 60.0)).unwrap();
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].words, ["mouse", "dblclick"]);
    assert_eq!(cmds[0].values, ["70", "60", "left"]);
    assert_eq!(cmds[0].ack, Ack::Dblclick);
    assert!(double_click_cmds(dp(-1.0, 60.0)).is_err());
}

#[test]
fn a_drag_moves_presses_moves_and_releases() {
    let cmds = drag_cmds(dp(10.0, 20.0), dp(110.0, 220.0)).unwrap();
    let shown: Vec<_> = cmds
        .iter()
        .map(|c| format!("{} | {}", c.words.join(" "), c.values.join(",")))
        .collect();
    assert_eq!(
        shown,
        [
            "mouse move | 10,20",
            "mouse down left | ",
            "mouse move | 60,120",
            "mouse move | 110,220",
            "mouse up left | ",
        ]
    );
}

#[test]
fn stopping_a_pointer_drag_tries_escape_then_releases_at_the_neutral_point() {
    let cmds = cancel_drag_cmds(dp(300.0, 400.0)).unwrap();
    assert_eq!(cmds[0].words, ["press"]);
    assert_eq!(cmds[0].values, ["Escape"]);
    assert_eq!(cmds[1], move_cmd(dp(300.0, 400.0)).unwrap());
    assert_eq!(cmds[2], up_cmd(Button::Left));
    assert_eq!(cmds.len(), 3);
}

#[test]
fn stopping_an_html5_drag_moves_to_the_source_twice_and_releases_there_without_escape() {
    let cmds = release_at_source_cmds(dp(10.0, 20.0)).unwrap();
    assert_eq!(cmds.len(), 3);
    assert_eq!(cmds[0], move_cmd(dp(10.0, 20.0)).unwrap());
    assert_eq!(cmds[1], cmds[0]);
    assert_eq!(cmds[2], up_cmd(Button::Left));
    assert!(cmds.iter().all(|c| c.words != ["press"]));
    assert!(release_at_source_cmds(dp(-1.0, 5.0)).is_err());
}

#[test]
fn a_dragstart_outside_the_rolling_buffer_is_merged_in_order_once() {
    let start = json!({"n": 1, "t": "dragstart", "p": "src", "x": 1, "y": 2});
    let rest: Vec<Value> = (2..=31)
        .map(|n| json!({"n": n, "t": "dragover", "p": ZONE, "x": 3, "y": 4}))
        .take(30)
        .collect();
    let data = reply_of(&json!({"seq": 31, "ev": rest, "start": start}));
    let events = parse_drag_events(&data).unwrap();
    assert_eq!(events.len(), 31);
    assert_eq!(events[0].kind, "dragstart");
    assert!(drag_started(&events, 0));
    // The same event inside the buffer too is not doubled.
    let both = reply_of(&json!({"seq": 2, "ev": [start.clone()], "start": start}));
    assert_eq!(parse_drag_events(&both).unwrap().len(), 1);
    // A `start` that is not a `dragstart`, or is malformed, rejects the reply.
    for bad in [
        json!({"n": 1, "t": "drop", "p": "a", "x": 1, "y": 1}),
        json!({"n": 1, "t": "dragstart", "p": 1, "x": 1, "y": 1}),
    ] {
        assert!(parse_drag_events(&reply_of(&json!({"seq": 1, "ev": [], "start": bad}))).is_none());
    }
}

#[test]
fn a_release_back_on_the_source_is_told_by_the_newest_drop_like_event() {
    let at = CssPoint { x: 90.0, y: 300.0 };
    let ev = |list: &[(u64, &str, &str, f64, f64)]| parse_drag_events(&drag_reply(list)).unwrap();
    let on_source = ev(&[
        (1, "dragstart", "src", 90.0, 300.0),
        (2, "dragenter", ZONE, 400.0, 380.0),
        (3, "dragover", "src", 90.0, 300.0),
        (4, "drop", "src", 90.0, 300.0),
        (5, "dragend", "src", 90.0, 300.0),
    ]);
    assert!(released_on_source(&on_source, 0, "src", at));
    let elsewhere = ev(&[
        (1, "dragstart", "src", 90.0, 300.0),
        (2, "drop", ZONE, 90.0, 300.0),
        (3, "dragend", "src", 90.0, 300.0),
    ]);
    assert!(!released_on_source(&elsewhere, 0, "src", at));
    let moved = ev(&[(1, "drop", "src", 91.0, 300.0)]);
    assert!(!released_on_source(&moved, 0, "src", at));
    assert!(!released_on_source(
        &ev(&[(1, "dragend", "src", 90.0, 300.0)]),
        0,
        "src",
        at
    ));
    assert!(!released_on_source(&on_source, 5, "src", at));
}

#[test]
fn bad_numbers_never_reach_a_command() {
    assert!(move_cmd(dp(-1.0, 5.0)).is_err());
    assert!(move_cmd(dp(f64::NAN, 5.0)).is_err());
    assert!(drag_cmds(dp(1.0, 1.0), dp(f64::INFINITY, 5.0)).is_err());
    assert!(drag_cmds(dp(-1.0, 1.0), dp(5.0, 5.0)).is_err());
    assert!(cancel_drag_cmds(dp(5.0, -5.0)).is_err());
}

/// A command with this ack kind and these values (the words do not matter to `parse_ack`).
fn ack_cmd(ack: Ack, values: &[&str]) -> Cmd {
    Cmd {
        words: vec!["mouse"],
        values: values.iter().map(|v| v.to_string()).collect(),
        ack,
    }
}

#[test]
fn the_real_acknowledgements_are_read_per_command() {
    let mv = move_cmd(dp(70.0, 60.0)).unwrap();
    let down = down_cmd(Button::Left);
    let up = up_cmd(Button::Right);
    let dbl = double_click_cmds(dp(70.0, 60.0)).unwrap().remove(0);
    assert!(parse_ack(&mv, &data(REAL_MOVE)).is_ok());
    assert!(parse_ack(&down, &data(REAL_DOWN)).is_ok());
    assert!(parse_ack(&up, &data(REAL_UP)).is_ok());
    assert!(parse_ack(&dbl, &data(REAL_DBLCLICK)).is_ok());
    assert_eq!(data(REAL_DBLCLICK)["count"], 2);
    // A reply to another command is not this command's acknowledgement.
    assert!(parse_ack(&mv, &data(REAL_DOWN)).is_err());
    assert!(parse_ack(&down, &data(REAL_UP)).is_err());
    assert!(parse_ack(&up, &data(REAL_MOVE)).is_err());
    assert!(parse_ack(&dbl, &data(REAL_MOVE)).is_err());
    assert_eq!((mv.ack, down.ack, up.ack), (Ack::Moved, Ack::Down, Ack::Up));
}

#[test]
fn a_strict_acknowledgement_rejects_what_does_not_confirm() {
    for (ack, key) in [(Ack::Moved, "moved"), (Ack::Down, "down"), (Ack::Up, "up")] {
        let cmd = ack_cmd(ack, &[]);
        assert!(parse_ack(&cmd, &json!({ key: true })).is_ok());
        for bad in [
            json!({ key: false }),
            json!({ key: "true" }),
            json!({ key: 1 }),
            json!({ key: null }),
            json!({}),
            json!({"ok": true}),
            json!({"success": true}),
            json!({"moved": {"x": 1, "y": 2}}),
            json!({"error": "no such command"}),
            // A reply that says it failed is never an acknowledgement, whatever else it holds.
            json!({ key: true, "ok": false }),
            json!({ key: true, "success": false }),
            json!({ key: true, "error": "boom" }),
        ] {
            assert!(parse_ack(&cmd, &bad).is_err(), "{ack:?} {bad}");
        }
        assert!(parse_ack(&cmd, &json!({ key: true, "error": null })).is_ok());
    }
    // Every kind, `Object` included, rejects a reply that says it failed.
    for ack in [Ack::Moved, Ack::Down, Ack::Up, Ack::Dblclick, Ack::Object] {
        let cmd = ack_cmd(ack, &["1", "2"]);
        for failed in [
            json!({"ok": false}),
            json!({"success": false}),
            json!({"error": "no such command"}),
            json!({"ok": true, "error": "boom"}),
            json!({"moved": true, "error": "boom"}),
            json!({"clicked": [1, 2], "button": "left", "count": 2, "error": "boom"}),
        ] {
            assert!(parse_ack(&cmd, &failed).is_err(), "{ack:?} {failed}");
        }
    }
    assert!(parse_ack(&ack_cmd(Ack::Object, &[]), &json!({})).is_ok());
    assert!(parse_ack(&ack_cmd(Ack::Object, &[]), &json!({"error": null})).is_ok());
    assert!(parse_ack(
        &ack_cmd(Ack::Object, &[]),
        &json!({"ok": true, "pressed": "Escape"})
    )
    .is_ok());
    // A double click needs count 2, the left button and the point that was sent.
    let dbl = ack_cmd(Ack::Dblclick, &["70", "60", "left"]);
    assert!(parse_ack(
        &dbl,
        &json!({"clicked": [70, 60], "button": "left", "count": 2})
    )
    .is_ok());
    assert!(parse_ack(
        &dbl,
        &json!({"clicked": [70.0, 60.004], "button": "left", "count": 2})
    )
    .is_ok());
    for bad in [
        json!({"clicked": [70, 60], "button": "left", "count": 1}),
        json!({"clicked": [70, 60], "button": "right", "count": 2}),
        json!({"clicked": [70, 60], "button": "left"}),
        json!({"count": 2, "button": "left"}),
        json!({"clicked": [71, 60], "button": "left", "count": 2}),
        json!({"clicked": [70, 61], "button": "left", "count": 2}),
        json!({"clicked": [70], "button": "left", "count": 2}),
        json!({"clicked": ["70", "60"], "button": "left", "count": 2}),
        json!({"clicked": 70, "button": "left", "count": 2}),
        json!({"count": "2", "button": "left"}),
        json!({}),
    ] {
        assert!(parse_ack(&dbl, &bad).is_err(), "{bad}");
    }
    for bad in [json!("ok"), json!([1]), Value::Null, json!(true), json!(3)] {
        for ack in [Ack::Moved, Ack::Down, Ack::Up, Ack::Dblclick, Ack::Object] {
            let err = parse_ack(&ack_cmd(ack, &["1", "2"]), &bad).unwrap_err();
            assert!(err.to_string().starts_with(
                "this Ardia answered in a form zptah does not know, so nothing was clicked:"
            ));
        }
    }
    assert!(SNAPSHOT_CLICKABLE_FLAG.is_none());
}

#[test]
fn input_not_delivered_is_read_with_its_missing_list() {
    let reply = |fixture: &str| -> (Option<String>, Value) {
        let v: Value = serde_json::from_str(fixture).unwrap();
        (v["code"].as_str().map(str::to_owned), v["data"].clone())
    };
    let (code, d) = reply(REAL_MOVE_NOT_DELIVERED);
    let nd = parse_not_delivered(code.as_deref(), &d).unwrap();
    assert!(nd.is_mouse_move() && !nd.is_mouse_up());
    let (code, d) = reply(REAL_UP_NOT_DELIVERED);
    let nd = parse_not_delivered(code.as_deref(), &d).unwrap();
    assert!(nd.is_mouse_up() && !nd.is_mouse_move());
    // Escape is not delivered either, but it is neither a move nor a release.
    let (code, d) = reply(REAL_ESCAPE_NOT_DELIVERED);
    let nd = parse_not_delivered(code.as_deref(), &d).unwrap();
    assert_eq!(nd.missing, ["keydown"]);
    assert!(!nd.is_mouse_move() && !nd.is_mouse_up());
    // Another code, or a `missing` that is not a list of strings, is a plain failure.
    assert!(parse_not_delivered(Some("command_failed"), &d).is_none());
    assert!(parse_not_delivered(None, &d).is_none());
    for bad in [
        json!(null),
        json!({}),
        json!({"missing": "mousemove"}),
        json!({"missing": [1]}),
    ] {
        assert!(
            parse_not_delivered(Some("input_not_delivered"), &bad).is_none(),
            "{bad}"
        );
    }
    // More than the move is not "exactly the move".
    let more = parse_not_delivered(
        Some("input_not_delivered"),
        &json!({"missing": ["mousemove", "mouseup|pointerup"]}),
    )
    .unwrap();
    assert!(!more.is_mouse_move() && !more.is_mouse_up());
    // Other real failures are not this code.
    let (code, d) = reply(REAL_BAD_BUTTON);
    assert_eq!(code.as_deref(), Some("command_failed"));
    assert!(parse_not_delivered(code.as_deref(), &d).is_none());
}

// ---- scripts ----

#[test]
fn the_point_script_carries_only_its_two_numbers() {
    let s = point_script(130.5, 20.0).unwrap();
    assert!(s.starts_with("var __PT=[130.5,20];\n"));
    assert_eq!(parse_point_script(&s), Some((130.5, 20.0)));
    assert_eq!(s.matches('\n').count(), 1);
    for (x, y) in [
        (-1.0, 0.0),
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
        (100_001.0, 0.0),
    ] {
        assert!(point_script(x, y).is_err(), "{x},{y}");
    }
}

#[test]
fn only_a_legal_point_script_is_a_gate_script() {
    let s = point_script(10.0, 20.0).unwrap();
    assert!(is_pointer_gate_script(&s));
    let modified = [
        s.replace("elementsFromPoint", "elementFromPoint"),
        format!("{s};fetch('x')"),
        s.replace("[10,20]", "[10,20,30]"),
        s.replace("[10,20]", "[1e1,20]"),
        s.replace("[10,20]", "[10,20];var a=1"),
        s.replacen("var __PT", "let __PT", 1),
        "document.title".to_string(),
        String::new(),
        "var __PT=[10,20];\n".to_string(),
    ];
    for m in &modified {
        assert!(!is_pointer_gate_script(m), "{m}");
    }
    for fixed in FIXED_GATE_SCRIPTS {
        assert!(is_pointer_gate_script(fixed));
    }
    assert_eq!(FIXED_GATE_SCRIPTS.len(), 5);
    assert!(FIXED_GATE_SCRIPTS.contains(&DRAG_RECORDER_SCRIPT));
    assert!(FIXED_GATE_SCRIPTS.contains(&DRAG_EVENTS_SCRIPT));
}

#[test]
fn every_script_is_clean_and_balanced() {
    let point = point_script(1.0, 2.0).unwrap();
    let forbidden = [
        "fetch",
        "XMLHttpRequest",
        ".value",
        "innerHTML",
        "eval(",
        "location",
        "submit(",
        "click(",
        "WebSocket",
        "sendBeacon",
        "document.write",
        "localStorage",
        "cookie",
        "`",
    ];
    for script in FIXED_GATE_SCRIPTS.iter().copied().chain([point.as_str()]) {
        for word in forbidden {
            assert!(!script.contains(word), "script contains {word}");
        }
        assert!(script.contains("JSON.stringify") && script.contains("catch"));
        assert!(
            !script.contains("//"),
            "a line comment would swallow the rest"
        );
        assert!(script.len() < 6000);
        for (open, close) in [('(', ')'), ('{', '}'), ('[', ']')] {
            let (o, c) = (script.matches(open).count(), script.matches(close).count());
            assert_eq!(o, c, "unbalanced {open}{close}");
        }
        assert!(script.matches('"').count() % 2 == 0, "odd quotes");
    }
    for fixed in FIXED_GATE_SCRIPTS {
        assert!(!fixed.contains('\n'), "a fixed script is one line");
    }
}

// ---- calibration ----

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

fn probe(path: &str, r: Rect) -> Probe {
    Probe {
        path: path.into(),
        rect: r,
        centre: r.centre(),
    }
}

/// How the fake's `mouse` reads its numbers.
#[derive(Clone, Copy)]
enum Conv {
    Css,
    Device(f64),
    Window(f64, f64),
    /// The pointer never lands on the page.
    Nowhere,
}

struct FakeIo {
    set: ProbeSet,
    /// `(path, rect)` of every element of the page, parents included.
    els: Vec<(String, Rect)>,
    conv: Conv,
    pointer: Option<CssPoint>,
    moves: Vec<DevicePoint>,
    hover_forced: Option<Option<String>>,
}

const BODY: &str = "html:1>body:2";

impl FakeIo {
    fn new(conv: Conv, set: ProbeSet) -> Self {
        let mut els = vec![(
            BODY.to_string(),
            rect(0.0, 0.0, set.view.inner_w, set.view.inner_h),
        )];
        els.extend(set.probes.iter().map(|p| (p.path.clone(), p.rect)));
        Self {
            set,
            els,
            conv,
            pointer: None,
            moves: Vec::new(),
            hover_forced: None,
        }
    }
    fn deepest(&self, p: CssPoint) -> Option<&(String, Rect)> {
        self.els
            .iter()
            .filter(|(_, r)| r.contains(p))
            .min_by(|a, b| (a.1.w * a.1.h).total_cmp(&(b.1.w * b.1.h)))
    }
}

fn plain(path: &str, r: Rect) -> ElementInfo {
    ElementInfo {
        tag: "DIV".into(),
        role: None,
        label: None,
        text: None,
        input_type: None,
        autocomplete: None,
        name: None,
        href: None,
        target: None,
        form: None,
        form_action: None,
        submit_text: None,
        disabled: false,
        editable: false,
        file_zone: false,
        pointer_events: None,
        cursor: None,
        rect: r,
        path: path.into(),
    }
}

fn info_at(top: Option<ElementInfo>, view: &ViewState, p: CssPoint) -> PointInfo {
    PointInfo {
        point: p,
        view: view.clone(),
        chain: top.iter().map(|t| t.path.clone()).collect(),
        top,
        interactive: None,
        flags: PointFlags::default(),
    }
}

impl PointerIo for FakeIo {
    fn probes(&mut self) -> Result<ProbeSet, PointerError> {
        Ok(self.set.clone())
    }
    fn resolve(&mut self, p: CssPoint) -> Result<PointInfo, PointerError> {
        let top = self.deepest(p).map(|(path, r)| plain(path, *r));
        Ok(info_at(top, &self.set.view, p))
    }
    fn move_to(&mut self, p: DevicePoint) -> Result<(), PointerError> {
        self.moves.push(p);
        self.pointer = match self.conv {
            Conv::Css => Some(CssPoint { x: p.x, y: p.y }),
            Conv::Device(d) => Some(CssPoint {
                x: p.x / d,
                y: p.y / d,
            }),
            Conv::Window(ox, oy) => Some(CssPoint {
                x: p.x - ox,
                y: p.y - oy,
            }),
            Conv::Nowhere => None,
        };
        Ok(())
    }
    fn hover_path(&mut self) -> Result<Option<String>, PointerError> {
        if let Some(forced) = &self.hover_forced {
            return Ok(forced.clone());
        }
        Ok(self
            .pointer
            .and_then(|p| self.deepest(p))
            .map(|(path, _)| path.clone()))
    }
}

fn set_of(view: ViewState, outer: Option<(f64, f64)>, probes: Vec<Probe>) -> ProbeSet {
    ProbeSet {
        probes,
        view,
        screen: Some((0.0, 0.0)),
        outer,
    }
}

fn three_probes() -> Vec<Probe> {
    vec![
        probe("html:1>body:2>p:1", rect(100.0, 100.0, 60.0, 20.0)),
        probe("html:1>body:2>p:2", rect(400.0, 300.0, 60.0, 20.0)),
        probe("html:1>body:2>p:3", rect(800.0, 500.0, 60.0, 20.0)),
    ]
}

fn run(
    conv: Conv,
    dpr: f64,
    outer: Option<(f64, f64)>,
) -> (Result<Calibration, CalibrationError>, FakeIo) {
    let mut io = FakeIo::new(
        conv,
        set_of(view(dpr, 1280.0, 800.0), outer, three_probes()),
    );
    let result = calibrate(&mut io);
    (result, io)
}

#[test]
fn calibration_finds_the_css_convention_first() {
    let (r, io) = run(Conv::Css, 1.0, None);
    let c = r.unwrap();
    assert_eq!(c.kind, MapKind::Identity);
    assert_eq!(c.map, CoordMap::identity());
    assert_eq!(io.moves[0], dp(130.0, 110.0), "the first guess is identity");
    assert_eq!(c.neutral, dp(130.0, 110.0));
    assert_eq!(c.view, view(1.0, 1280.0, 800.0));
}

#[test]
fn calibration_finds_device_pixels() {
    let (r, io) = run(Conv::Device(2.0), 2.0, None);
    let c = r.unwrap();
    assert_eq!(c.kind, MapKind::DevicePixels);
    assert_eq!(c.map.scale, 2.0);
    assert_eq!(c.neutral, dp(260.0, 220.0));
    assert_eq!(
        io.moves[0],
        dp(130.0, 110.0),
        "identity was tried and rejected first"
    );
}

#[test]
fn calibration_finds_a_window_offset() {
    let (r, _) = run(Conv::Window(0.0, 80.0), 1.0, Some((1280.0, 880.0)));
    let c = r.unwrap();
    assert_eq!(c.kind, MapKind::WindowOffset);
    assert_eq!(c.neutral, dp(130.0, 190.0));
}

#[test]
fn calibration_with_no_matching_map_is_refused() {
    for (conv, dpr, outer) in [
        (Conv::Nowhere, 2.0, Some((1280.0, 880.0))),
        (Conv::Device(3.0), 2.0, None),
        (Conv::Window(0.0, 200.0), 1.0, Some((1280.0, 880.0))),
    ] {
        let (r, _) = run(conv, dpr, outer);
        assert_eq!(r.unwrap_err(), CalibrationError::NoMapMatches);
    }
    assert!(CalibrationError::NoMapMatches
        .to_string()
        .contains("off for this tab"));
}

#[test]
fn a_wrong_mapping_that_lands_on_a_child_is_not_accepted() {
    // The real convention is device pixels but the page reports dpr 1, so only identity is tried.
    // Identity lands on a child `button` of the first probe: an exact match must fail.
    let mut io = FakeIo::new(
        Conv::Device(2.0),
        set_of(view(1.0, 1280.0, 800.0), None, three_probes()),
    );
    io.els
        .push(("html:1>body:2>p:1>b:1".into(), rect(60.0, 50.0, 10.0, 10.0)));
    io.els.push((
        "html:1>body:2>p:2>b:1".into(),
        rect(200.0, 150.0, 10.0, 10.0),
    ));
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NoMapMatches
    );
    assert_eq!(io.moves.len(), 1, "stopped at the first probe");
}

#[test]
fn a_hover_on_the_parent_only_fails() {
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 1280.0, 800.0), None, three_probes()),
    );
    io.hover_forced = Some(Some(BODY.into()));
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NoMapMatches
    );
    io.hover_forced = Some(Some("html:1>body:2>p:1>span:1".into()));
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NoMapMatches
    );
    io.hover_forced = Some(None);
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NoMapMatches
    );
}

#[test]
fn a_probe_must_resolve_to_itself() {
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 1280.0, 800.0), None, three_probes()),
    );
    io.els.push((
        "html:1>body:2>overlay".into(),
        rect(125.0, 105.0, 10.0, 10.0),
    ));
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NoMapMatches
    );
}

#[test]
fn oversize_probes_are_dropped() {
    let wide = probe("html:1>body:2>w", rect(100.0, 100.0, 121.0, 20.0));
    let tall = probe("html:1>body:2>t", rect(300.0, 100.0, 20.0, 121.0));
    let good = three_probes();
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(
            view(1.0, 1280.0, 800.0),
            None,
            vec![wide.clone(), tall, good[0].clone(), good[1].clone()],
        ),
    );
    assert!(calibrate(&mut io).is_ok());
    assert_eq!(io.moves.len(), 2, "only the two good probes were used");
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 1280.0, 800.0), None, vec![wide, good[0].clone()]),
    );
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NothingToCalibrateOn
    );
    assert!(io.moves.is_empty());
}

#[test]
fn a_probe_over_two_percent_of_the_viewport_is_dropped() {
    // 600x400 viewport: 2% is 4800 px2, and 100x60 is 6000.
    let big = probe("html:1>body:2>big", rect(100.0, 100.0, 100.0, 60.0));
    let ok = probe("html:1>body:2>ok", rect(300.0, 300.0, 60.0, 20.0));
    let ok2 = probe("html:1>body:2>ok2", rect(450.0, 100.0, 60.0, 20.0));
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(
            view(1.0, 600.0, 400.0),
            None,
            vec![big.clone(), ok.clone(), ok2],
        ),
    );
    assert!(calibrate(&mut io).is_ok());
    assert_eq!(io.moves.len(), 2);
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 600.0, 400.0), None, vec![big, ok]),
    );
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NothingToCalibrateOn
    );
}

#[test]
fn a_probe_a_wrong_mapping_would_also_hit_is_dropped() {
    // dpr 2: the centre (100,100) of this probe divided by 2 is (50,50), inside its own rect, so
    // identity could not be told from device pixels with it.
    let selfhit = probe("html:1>body:2>s", rect(40.0, 40.0, 120.0, 120.0));
    let good = three_probes();
    let mut io = FakeIo::new(
        Conv::Device(2.0),
        set_of(
            view(2.0, 1280.0, 800.0),
            None,
            vec![selfhit.clone(), good[0].clone(), good[1].clone()],
        ),
    );
    let c = calibrate(&mut io).unwrap();
    assert_eq!(c.kind, MapKind::DevicePixels);
    let selfhit_centre = selfhit.centre;
    assert!(
        io.moves
            .iter()
            .all(|m| *m != dp(selfhit_centre.x, selfhit_centre.y)
                && *m != dp(selfhit_centre.x * 2.0, selfhit_centre.y * 2.0)),
        "the self-hitting probe was never used"
    );
    let mut io = FakeIo::new(
        Conv::Device(2.0),
        set_of(
            view(2.0, 1280.0, 800.0),
            None,
            vec![selfhit, good[0].clone()],
        ),
    );
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NothingToCalibrateOn
    );
}

#[test]
fn probes_too_close_together_count_once() {
    let a = probe("html:1>body:2>a", rect(100.0, 100.0, 60.0, 20.0));
    let near = probe("html:1>body:2>n", rect(180.0, 110.0, 60.0, 20.0));
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 1280.0, 800.0), None, vec![a.clone(), near]),
    );
    assert_eq!(
        calibrate(&mut io).unwrap_err(),
        CalibrationError::NothingToCalibrateOn
    );
    let far = probe("html:1>body:2>f", rect(200.0, 100.0, 60.0, 20.0));
    let mut io = FakeIo::new(
        Conv::Css,
        set_of(view(1.0, 1280.0, 800.0), None, vec![a, far]),
    );
    assert!(calibrate(&mut io).is_ok(), "a gap of exactly 40 is enough");
}

#[test]
fn fewer_than_two_probes_is_refused() {
    for n in [0, 1] {
        let probes = three_probes().into_iter().take(n).collect();
        let mut io = FakeIo::new(Conv::Css, set_of(view(1.0, 1280.0, 800.0), None, probes));
        let err = calibrate(&mut io).unwrap_err();
        assert_eq!(err, CalibrationError::NothingToCalibrateOn);
        assert_eq!(err.to_string(), "this page has nothing to calibrate on");
    }
}

#[test]
fn the_probe_fixture_feeds_calibration() {
    let set = parse_probes(&data(PROBE_SET)).unwrap();
    assert_eq!(set.probes.len(), 2);
    assert_eq!(set.outer, Some((1280.0, 880.0)));
    assert_eq!(set.view, view(1.0, 1280.0, 800.0));
    let mut io = FakeIo::new(Conv::Window(0.0, 80.0), set);
    let c = calibrate(&mut io).unwrap();
    assert_eq!(c.kind, MapKind::WindowOffset);
    assert!(parse_probes(&eval_reply("null")).is_err());
    assert!(parse_probes(&eval_reply(r#"{"probes":[1],"view":{}}"#)).is_err());
    assert!(parse_probes(&eval_reply(r#"{"probes":[1,2,3,4]}"#)).is_err());
}

struct FailingIo;
impl PointerIo for FailingIo {
    fn probes(&mut self) -> Result<ProbeSet, PointerError> {
        Err(PointerError::Failed("eval is unavailable".into()))
    }
    fn resolve(&mut self, _: CssPoint) -> Result<PointInfo, PointerError> {
        unreachable!()
    }
    fn move_to(&mut self, _: DevicePoint) -> Result<(), PointerError> {
        unreachable!()
    }
    fn hover_path(&mut self) -> Result<Option<String>, PointerError> {
        unreachable!()
    }
}

#[test]
fn a_failing_step_fails_calibration() {
    let err = calibrate(&mut FailingIo).unwrap_err();
    assert_eq!(
        err,
        CalibrationError::Io(PointerError::Failed("eval is unavailable".into()))
    );
    assert!(err.to_string().contains("eval is unavailable"));
}

#[test]
fn the_cache_follows_dpr_and_size() {
    let (r, _) = run(Conv::Css, 1.0, None);
    let c = r.unwrap();
    let mut cache = CalibrationCache::default();
    cache.insert("tab1", c.clone());
    assert_eq!(cache.valid_for("tab1", &view(1.0, 1280.0, 800.0)), Some(&c));
    assert!(cache.valid_for("tab2", &view(1.0, 1280.0, 800.0)).is_none());
    assert!(
        cache.valid_for("tab1", &view(2.0, 1280.0, 800.0)).is_none(),
        "dpr"
    );
    assert!(
        cache.valid_for("tab1", &view(1.0, 1200.0, 800.0)).is_none(),
        "width"
    );
    assert!(
        cache.valid_for("tab1", &view(1.0, 1280.0, 700.0)).is_none(),
        "height"
    );
    let mut pinched = view(1.0, 1280.0, 800.0);
    pinched.vv_offset_top = 5.0;
    assert!(
        cache.valid_for("tab1", &pinched).is_some(),
        "the offsets are checked per resolve"
    );
    cache.forget("tab1");
    assert!(cache.valid_for("tab1", &view(1.0, 1280.0, 800.0)).is_none());
}

// ---- verify after the move ----

#[test]
fn verify_after_move_needs_the_same_element_and_an_exact_hover() {
    let before = point(POINT_BUTTON);
    let top = before.top.as_ref().unwrap().path.clone();
    assert_eq!(
        verify_after_move(&before, &before.clone(), Some(&top)),
        Ok(())
    );
    for hover in [
        Some(format!("{top}>span:1")),
        Some(format!("{BODY}>form:1")),
        Some(BODY.to_string()),
        None,
    ] {
        assert_eq!(
            verify_after_move(&before, &before.clone(), hover.as_deref()),
            Err(VerifyFailure::HoverMismatch),
            "{hover:?}"
        );
    }
    let mut moved = before.clone();
    moved.chain.swap(1, 2);
    assert_eq!(
        verify_after_move(&before, &moved, Some(&top)),
        Err(VerifyFailure::Changed)
    );
    let mut gone = before.clone();
    gone.top = None;
    assert_eq!(
        verify_after_move(&before, &gone, Some(&top)),
        Err(VerifyFailure::Changed)
    );
    assert_eq!(
        VerifyFailure::Changed.to_string(),
        "the element changed, take a new snapshot"
    );
}

#[test]
fn the_point_script_looks_for_closed_shadow_hosts_editable_regions_and_file_zones() {
    let s = point_script(10.0, 20.0).unwrap();
    // A closed root hides itself: the script flags custom element tags and nameless leaves.
    assert!(s.contains(r#"indexOf("-")>0"#), "custom element tag");
    assert!(s.contains("customElements"), "registered custom element");
    assert!(
        s.contains("H(T)||(I&&H(I))||((!I||cov)&&N(T))"),
        "shadow flag"
    );
    assert!(
        s.contains(r#"ce:g(e,"isContentEditable")===true"#),
        "editable"
    );
    assert!(s.contains("fl:W(e)"), "file zone");
    assert!(s.contains("input[type=file]"));
}

#[test]
fn a_point_reply_without_the_editable_and_file_fields_is_not_read() {
    let mut v: Value = serde_json::from_str(POINT_BUTTON).unwrap();
    let result = v["data"]["result"]
        .as_str()
        .unwrap()
        .replace("\"ce\":false,", "");
    v["data"]["result"] = json!(result);
    assert_eq!(parse_point(&v).unwrap_err(), Unresolved::NoReply);
}

// ---- the real recordings ----

fn real_point(fixture: &str) -> PointInfo {
    point(fixture)
}

#[test]
fn the_real_probe_set_calibrates_to_identity_even_at_dpr_two() {
    let set = parse_probes(&data(REAL_PROBE_SET)).unwrap();
    assert_eq!(set.probes.len(), 3);
    assert_eq!(set.view.dpr, 2.0);
    assert_eq!(set.outer, Some((1747.0, 1130.0)));
    let mut io = FakeIo::new(Conv::Css, set);
    let c = calibrate(&mut io).unwrap();
    assert_eq!(c.kind, MapKind::Identity);
    assert_eq!(io.moves[0], dp(330.0, 30.0));
}

#[test]
fn the_real_hover_matches_the_first_real_probe_exactly() {
    let set = parse_probes(&data(REAL_PROBE_SET)).unwrap();
    let hover = parse_hover(&data(REAL_HOVER)).unwrap();
    assert_eq!(hover, set.probes[0].path);
    assert!(hover_matches(&set.probes[0].path, Some(&hover)));
    assert!(!hover_matches(&set.probes[1].path, Some(&hover)));
}

#[test]
fn a_real_background_image_div_is_an_interactive_div_with_no_flags() {
    let info = real_point(REAL_BGDIV);
    let r = classify_resolution(&info, None).unwrap();
    assert_eq!(r.top.tag, "DIV");
    assert_eq!(r.top.cursor.as_deref(), Some("pointer"));
    assert_eq!(r.effective().path, r.top.path);
    assert_eq!(info.flags, PointFlags::default());
}

#[test]
fn a_real_closed_shadow_host_is_blind() {
    let info = real_point(REAL_SHADOW);
    assert_eq!(info.top.as_ref().unwrap().tag, "DELETE-WIDGET");
    assert!(info.flags.shadow);
    assert_eq!(
        classify_resolution(&info, None).unwrap_err(),
        Unresolved::Shadow
    );
}

#[test]
fn a_real_same_origin_iframe_is_blind() {
    let info = real_point(REAL_IFRAME);
    assert!(info.flags.iframe);
    assert_eq!(
        classify_resolution(&info, None).unwrap_err(),
        Unresolved::Frame
    );
}

#[test]
fn a_real_transparent_overlay_over_a_button_is_covered_and_blind() {
    let info = real_point(REAL_OVERLAY);
    assert!(info.flags.covered);
    assert_eq!(info.top.as_ref().unwrap().tag, "DIV");
    assert_eq!(info.interactive.as_ref().unwrap().tag, "BUTTON");
    assert!(classify_resolution(&info, None).is_err());
}

#[test]
fn a_real_contenteditable_is_editable() {
    let info = real_point(REAL_EDITABLE);
    assert!(info.top.as_ref().unwrap().editable);
    assert!(classify_resolution(&info, None).unwrap().top.editable);
}

#[test]
fn the_real_clickable_candidates_are_read() {
    let cands = parse_clickable(&data(REAL_CLICKABLE)).unwrap();
    assert_eq!(cands.len(), 4);
    assert_eq!(cands[0].centre, CssPoint { x: 70.0, y: 60.0 });
    assert_eq!(cands[0].path, "html:1>body:2>div:1#t1");
}

#[test]
fn the_real_box_reply_is_read_and_the_unknown_ref_failure_is_not_a_box() {
    let rect = parse_box(&data(REAL_BOX)).unwrap();
    assert_eq!(
        rect,
        Rect {
            x: 20.0,
            y: 20.0,
            w: 100.0,
            h: 80.0
        }
    );
    assert_eq!(rect.centre(), CssPoint { x: 70.0, y: 60.0 });
    let failure: Value = serde_json::from_str(REAL_BOX_UNKNOWN).unwrap();
    assert_eq!(failure["success"], false);
    assert_eq!(failure["code"], "unknown_ref");
    assert!(parse_box(&failure["data"]).is_err());
    // A box under another key is not read any more (the real reply has none).
    assert!(parse_box(&json!({"box": {"x": 1, "y": 1, "width": 5, "height": 5}})).is_err());
    assert!(parse_box(&json!({"x": 1, "y": 1, "width": 0, "height": 5})).is_err());
    assert!(parse_box(&json!({"x": "1", "y": 1, "width": 5, "height": 5})).is_err());
}

#[test]
fn during_a_real_native_drag_hover_stays_on_html() {
    // So the `:hover` check can never confirm an HTML5 drop; the drag events do.
    assert_eq!(
        parse_hover(&data(REAL_DRAG_HOVER)).as_deref(),
        Some("html:1")
    );
}

// ---- the drag recorder ----

fn drag_reply(events: &[(u64, &str, &str, f64, f64)]) -> Value {
    let ev: Vec<Value> = events
        .iter()
        .map(|(n, t, p, x, y)| json!({"n": n, "t": t, "p": p, "x": x, "y": y}))
        .collect();
    reply_of(&json!({"seq": events.last().map_or(0, |e| e.0), "ev": ev}))
}

const ZONE: &str = "html:1>body:2>div:3#zone";

#[test]
fn the_recorder_baseline_and_events_are_read_strictly() {
    assert_eq!(parse_drag_baseline(&reply_of(&json!({"seq": 7}))), Some(7));
    for bad in [
        eval_reply("null"),
        eval_reply("{}"),
        eval_reply("{\"seq\":-1}"),
        eval_reply("{\"seq\":\"1\"}"),
        json!({}),
    ] {
        assert_eq!(parse_drag_baseline(&bad), None, "{bad}");
    }
    let ok = drag_reply(&[
        (1, "dragstart", "a", 1.0, 2.0),
        (2, "dragenter", ZONE, 3.0, 4.0),
    ]);
    let events = parse_drag_events(&ok).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, "dragenter");
    assert_eq!(events[1].path, ZONE);
    assert!(parse_drag_events(&drag_reply(&[])).unwrap().is_empty());
    for bad in [
        eval_reply("null"),
        eval_reply("{\"seq\":1}"),
        eval_reply("{\"seq\":1,\"ev\":[{\"n\":1,\"t\":\"click\",\"p\":\"a\",\"x\":1,\"y\":1}]}"),
        eval_reply("{\"seq\":1,\"ev\":[{\"n\":1,\"t\":\"drop\",\"p\":1,\"x\":1,\"y\":1}]}"),
        eval_reply("{\"seq\":1,\"ev\":[{\"n\":1,\"t\":\"drop\",\"p\":\"a\",\"x\":\"1\",\"y\":1}]}"),
        // Sequence numbers must increase.
        drag_reply(&[(2, "drop", "a", 1.0, 1.0), (2, "dragend", "a", 1.0, 1.0)]),
        json!({}),
    ] {
        assert!(parse_drag_events(&bad).is_none(), "{bad}");
    }
}

#[test]
fn a_drop_is_confirmed_only_by_the_newest_event_at_exactly_the_point_on_exactly_the_element() {
    let at = CssPoint { x: 400.0, y: 380.0 };
    let ev = |list: &[(u64, &str, &str, f64, f64)]| parse_drag_events(&drag_reply(list)).unwrap();
    let good = ev(&[
        (1, "dragstart", "src", 90.0, 300.0),
        (2, "dragenter", ZONE, 400.0, 380.0),
        (3, "dragover", ZONE, 400.0, 380.0),
    ]);
    assert!(drop_confirmed(&good, 0, ZONE, at));
    assert!(drag_started(&good, 0));
    assert!(
        !drag_started(&good, 1),
        "a dragstart before the press does not count"
    );
    // dragenter alone is accepted too (the page's dragover can lag).
    let enter = ev(&[
        (1, "dragstart", "src", 1.0, 1.0),
        (2, "dragenter", ZONE, 400.0, 380.0),
    ]);
    assert!(drop_confirmed(&enter, 0, ZONE, at));
    // Rounded to whole pixels.
    assert!(drop_confirmed(
        &good,
        0,
        ZONE,
        CssPoint { x: 400.4, y: 379.6 }
    ));
    for (why, list) in [
        (
            "child",
            ev(&[(1, "dragover", "html:1>body:2>div:3#zone>p:1", 400.0, 380.0)]),
        ),
        (
            "parent",
            ev(&[(1, "dragover", "html:1>body:2", 400.0, 380.0)]),
        ),
        (
            "other element",
            ev(&[(1, "dragover", "html:1>body:2>div:4", 400.0, 380.0)]),
        ),
        ("x differs", ev(&[(1, "dragover", ZONE, 401.0, 380.0)])),
        ("y differs", ev(&[(1, "dragover", ZONE, 400.0, 379.0)])),
        (
            "newest is a drop",
            ev(&[
                (1, "dragover", ZONE, 400.0, 380.0),
                (2, "drop", ZONE, 400.0, 380.0),
            ]),
        ),
        (
            "newest is dragstart",
            ev(&[(1, "dragstart", ZONE, 400.0, 380.0)]),
        ),
        (
            "newest is elsewhere",
            ev(&[
                (1, "dragover", ZONE, 400.0, 380.0),
                (2, "dragenter", "x", 5.0, 5.0),
            ]),
        ),
        ("empty", ev(&[])),
    ] {
        assert!(!drop_confirmed(&list, 0, ZONE, at), "{why}");
    }
    // Events from before the press are not the newest event of this drag.
    assert!(!drop_confirmed(&good, 3, ZONE, at));
    assert!(!drop_confirmed(&good, 0, "", at));
}

#[test]
fn the_drag_end_and_the_drop_are_told_apart() {
    let ev = |list: &[(u64, &str, &str, f64, f64)]| parse_drag_events(&drag_reply(list)).unwrap();
    let dropped = ev(&[(1, "drop", ZONE, 1.0, 1.0), (2, "dragend", "src", 1.0, 1.0)]);
    assert!(drag_ended(&dropped, 0) && drag_dropped(&dropped, 0));
    let ended = ev(&[(1, "dragend", "src", 1.0, 1.0)]);
    assert!(drag_ended(&ended, 0) && !drag_dropped(&ended, 0));
    assert!(!drag_ended(&dropped, 2) && !drag_dropped(&dropped, 2));
    assert!(!drag_ended(&ev(&[(1, "dragover", ZONE, 1.0, 1.0)]), 0));
}

#[test]
fn the_real_page_log_shows_a_drop_that_ardia_reported_as_not_delivered() {
    // The release of the second drag answered `input_not_delivered` (see REAL_UP_NOT_DELIVERED),
    // yet the page logged `drop` and `dragend`: why the drag recorder, not the reply, decides.
    let log = data(REAL_DRAG_LOG)["result"].as_str().unwrap().to_owned();
    assert!(log.contains("drop on HTML data=Item B\ndragend dropEffect=copy"));
    assert!(log.contains("dragstart i1") && log.contains("dragstart i2"));
}
