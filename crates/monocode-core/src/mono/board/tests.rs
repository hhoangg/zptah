use super::*;
use serde_json::json;

fn store() -> Store {
    Store::open(std::path::Path::new(":memory:")).unwrap()
}

fn mono(id: &str) -> Caller {
    Caller {
        mono_id: id.into(),
        in_run: false,
    }
}

fn run(id: &str) -> Caller {
    Caller {
        mono_id: id.into(),
        in_run: true,
    }
}

/// 2026-07-10 12:00 UTC, away from any DST change.
const NOW: u64 = 1_783_684_800_000;

fn add(store: &Store, caller: &Caller, input: Value) -> String {
    handle(store, caller, "board.add", &input, NOW).unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn list(store: &Store, caller: &Caller, input: Value) -> Value {
    handle(store, caller, "board.list", &input, NOW).unwrap()
}

fn titles(value: &Value) -> Vec<String> {
    value["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_mono_adds_updates_and_closes_its_items() {
    let store = store();
    let me = mono("m1");
    let id = add(
        &store,
        &me,
        json!({"title": "PR #12 waiting for CI", "waitingOn": "CI", "checkAt": "2026-07-20", "links": ["https://github.com/o/r/pull/12"]}),
    );
    let listed = list(&store, &me, json!({}));
    let item = &listed["items"][0];
    // waitingOn without a state makes it waiting.
    assert_eq!(item["state"], "waiting");
    assert_eq!(item["waitingOn"], "CI");
    assert_eq!(item["checkAt"], "2026-07-20");
    assert_eq!(item["checkDue"], false);
    assert_eq!(item["links"][0], "https://github.com/o/r/pull/12");
    assert_eq!(item["createdBy"], "mono");

    let updated = handle(
        &store,
        &me,
        "board.update",
        &json!({"id": id, "state": "doing", "waitingOn": null, "note": "CI green, fixing review"}),
        NOW + 1,
    )
    .unwrap();
    assert_eq!(updated["item"]["state"], "doing");
    assert!(updated["item"]["waitingOn"].is_null());
    assert_eq!(
        updated["item"]["notes"][0]["body"],
        "CI green, fixing review"
    );
    assert_eq!(updated["item"]["notes"][0]["by"], "mono");

    let done = handle(&store, &me, "board.done", &json!({"id": id}), NOW + 2).unwrap();
    assert_eq!(done["item"]["state"], "done");
    assert_eq!(done["item"]["closedAt"], NOW + 2);
    // Closed items leave the default list and come back with all.
    assert!(titles(&list(&store, &me, json!({}))).is_empty());
    assert_eq!(titles(&list(&store, &me, json!({"all": true}))).len(), 1);
    assert_eq!(
        titles(&list(&store, &me, json!({"state": "done"}))).len(),
        1
    );
}

#[test]
fn check_due_compares_dates_and_times_with_the_local_clock() {
    let store = store();
    let me = mono("m1");
    add(
        &store,
        &me,
        json!({"title": "old", "checkAt": "2020-01-01"}),
    );
    add(
        &store,
        &me,
        json!({"title": "later", "checkAt": "2999-01-01 08:30"}),
    );
    let listed = list(&store, &me, json!({}));
    let due: Vec<(String, bool)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["title"].as_str().unwrap().to_owned(),
                i["checkDue"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(due.contains(&("old".into(), true)));
    assert!(due.contains(&("later".into(), false)));
    // A space form is stored in the T form, so text comparison stays in order.
    assert!(listed.to_string().contains("2999-01-01T08:30"));
}

#[test]
fn another_mono_cannot_see_or_change_an_item() {
    let store = store();
    let id = add(&store, &mono("m1"), json!({"title": "mine"}));
    assert!(titles(&list(&store, &mono("m2"), json!({"all": true}))).is_empty());
    for action in ["board.update", "board.done"] {
        let error = handle(&store, &mono("m2"), action, &json!({"id": id}), NOW).unwrap_err();
        assert_eq!(error, NOT_FOUND, "{action}");
    }
    assert_eq!(
        user_action(&store, "m2", &id, UserAction::Done, NOW).unwrap_err(),
        NOT_FOUND
    );
}

#[test]
fn a_habit_run_may_add_update_and_close_but_never_drop() {
    let store = store();
    let id = add(&store, &run("m1"), json!({"title": "from a habit"}));
    assert_eq!(
        list(&store, &mono("m1"), json!({}))["items"][0]["createdBy"],
        "habit"
    );
    assert!(handle(
        &store,
        &run("m1"),
        "board.update",
        &json!({"id": id, "state": "doing"}),
        NOW
    )
    .is_ok());
    let error = handle(
        &store,
        &run("m1"),
        "board.update",
        &json!({"id": id, "state": "dropped"}),
        NOW,
    )
    .unwrap_err();
    assert!(error.contains("cannot drop"), "{error}");
    // The Mono's own chat may drop it.
    assert!(handle(
        &store,
        &mono("m1"),
        "board.update",
        &json!({"id": id, "state": "dropped"}),
        NOW
    )
    .is_ok());
}

#[test]
fn inputs_are_checked_strictly() {
    let store = store();
    let me = mono("m1");
    for (action, input) in [
        ("board.add", json!({})),
        ("board.add", json!({"title": ""})),
        ("board.add", json!({"title": "x", "state": "done"})),
        ("board.add", json!({"title": "x", "state": "blocked"})),
        ("board.add", json!({"title": "x", "priority": "urgent"})),
        ("board.add", json!({"title": "x", "checkAt": "tomorrow"})),
        ("board.add", json!({"title": "x", "links": "https://a"})),
        ("board.add", json!({"title": "x", "links": vec!["l"; 11]})),
        ("board.add", json!({"title": "x".repeat(MAX_TITLE + 1)})),
        ("board.add", json!({"title": "x", "mono": "m2"})),
        ("board.list", json!({"limit": 0})),
        ("board.list", json!({"all": "yes"})),
        ("board.update", json!({"title": "no id"})),
        ("board.done", json!({"id": "t1", "state": "todo"})),
    ] {
        assert!(
            handle(&store, &me, action, &input, NOW).is_err(),
            "{action} {input}"
        );
    }
}

#[test]
fn text_is_cleaned_and_secrets_are_masked() {
    let store = store();
    let me = mono("m1");
    let token = concat!("gh", "p_", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    add(
        &store,
        &me,
        json!({"title": format!("  deploy\u{200b} with   {token} "), "note": "line one\nline two"}),
    );
    let item = &list(&store, &me, json!({}))["items"][0];
    let title = item["title"].as_str().unwrap();
    assert!(!title.contains(token), "{title}");
    assert!(title.starts_with("deploy with «redacted"), "{title}");
    assert_eq!(item["notes"][0]["body"], "line one\nline two");
}

#[test]
fn the_board_caps_open_items() {
    let store = store();
    let me = mono("m1");
    for n in 0..MAX_OPEN {
        add(&store, &me, json!({"title": format!("item {n}")}));
    }
    let error = handle(&store, &me, "board.add", &json!({"title": "one more"}), NOW).unwrap_err();
    assert!(error.contains("200 open items"), "{error}");
    // Another Mono has its own room.
    add(&store, &mono("m2"), json!({"title": "elsewhere"}));
}

#[test]
fn the_user_marks_done_reopens_reprioritizes_notes_and_deletes() {
    let store = store();
    let me = mono("m1");
    let id = add(&store, &me, json!({"title": "review PR #7"}));
    let item = user_action(&store, "m1", &id, UserAction::Priority(Priority::High), NOW).unwrap();
    assert_eq!(item.priority, Priority::High);
    let item = user_action(
        &store,
        "m1",
        &id,
        UserAction::Note("skip the docs part".into()),
        NOW,
    )
    .unwrap();
    assert_eq!(item.notes.last().unwrap().by, By::User);
    // The Mono reads the user's note as theirs.
    let listed = list(&store, &me, json!({}));
    assert_eq!(listed["items"][0]["notes"][0]["by"], "user");
    assert!(user_action(&store, "m1", &id, UserAction::Note("  ".into()), NOW).is_err());

    let item = user_action(&store, "m1", &id, UserAction::Done, NOW + 5).unwrap();
    assert_eq!((item.state, item.closed_at), (State::Done, Some(NOW + 5)));
    let item = user_action(&store, "m1", &id, UserAction::Reopen, NOW + 6).unwrap();
    assert_eq!((item.state, item.closed_at), (State::Todo, None));

    user_action(&store, "m1", &id, UserAction::Delete, NOW + 7).unwrap();
    assert!(titles(&list(&store, &me, json!({"all": true}))).is_empty());
    // Deleted is gone for the Mono and the user alike, but its events stay.
    assert_eq!(
        handle(&store, &me, "board.done", &json!({"id": id}), NOW).unwrap_err(),
        NOT_FOUND
    );
    assert!(user_action(&store, "m1", &id, UserAction::Done, NOW).is_err());
    assert_eq!(store.mono_board_events(&id).unwrap().len(), 6);
}

#[test]
fn user_actions_parse_from_pwa_input() {
    let parse = |v: Value| UserAction::from_input(v.as_object().unwrap());
    assert_eq!(parse(json!({"action": "done"})), Ok(UserAction::Done));
    assert_eq!(
        parse(json!({"action": "priority", "priority": "low"})),
        Ok(UserAction::Priority(Priority::Low))
    );
    assert_eq!(
        parse(json!({"action": "note", "body": "hi"})),
        Ok(UserAction::Note("hi".into()))
    );
    assert!(parse(json!({"action": "priority"})).is_err());
    assert!(parse(json!({"action": "archive"})).is_err());
    assert!(parse(json!({})).is_err());
}

#[test]
fn the_board_lists_what_waits_for_the_user_first() {
    let store = store();
    let me = mono("m1");
    add(&store, &me, json!({"title": "todo low", "priority": "low"}));
    add(
        &store,
        &me,
        json!({"title": "todo high", "priority": "high"}),
    );
    add(
        &store,
        &me,
        json!({"title": "waiting CI", "waitingOn": "CI"}),
    );
    add(&store, &me, json!({"title": "doing", "state": "doing"}));
    add(&store, &me, json!({"title": "decide", "waitingOn": "user"}));
    assert_eq!(
        titles(&list(&store, &me, json!({}))),
        ["decide", "doing", "waiting CI", "todo high", "todo low"]
    );
    let view = user_view(&store, "m1", NOW).unwrap();
    assert_eq!(view["open"], 5);
    assert_eq!(view["items"][0]["needsUser"], true);
}

#[test]
fn the_cache_always_equals_a_rebuild_from_the_events() {
    let store = store();
    let monos = [mono("a"), mono("b"), run("a")];
    let mut ids: Vec<(String, String)> = Vec::new();
    // A fixed pseudo-random walk over every kind of change.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for step in 0..400u64 {
        let at = NOW + step;
        let caller = &monos[next(3) as usize];
        if ids.is_empty() || next(4) == 0 {
            let id = add(&store, caller, json!({"title": format!("item {step}")}));
            ids.push((caller.mono_id.clone(), id));
            continue;
        }
        let (owner, id) = ids[next(ids.len() as u64) as usize].clone();
        let _ = match next(6) {
            0 => user_action(&store, &owner, &id, UserAction::Done, at).map(|_| ()),
            1 => user_action(&store, &owner, &id, UserAction::Reopen, at).map(|_| ()),
            2 => user_action(
                &store,
                &owner,
                &id,
                UserAction::Note(format!("n{step}")),
                at,
            )
            .map(|_| ()),
            3 if next(5) == 0 => {
                user_action(&store, &owner, &id, UserAction::Delete, at).map(|_| ())
            }
            _ => {
                let state = ["todo", "doing", "waiting", "done", "dropped"][next(5) as usize];
                let priority = ["high", "low"][next(2) as usize];
                let waiting_on = if next(2) == 0 {
                    json!("user")
                } else {
                    json!(null)
                };
                handle(
                    &store,
                    caller,
                    "board.update",
                    &json!({"id": id, "state": state, "priority": priority, "waitingOn": waiting_on}),
                    at,
                )
                .map(|_| ())
            }
        };
    }
    let snapshot = |store: &Store| {
        let mut all: Vec<Item> = ["a", "b"]
            .iter()
            .flat_map(|m| store.mono_board_items(m, true).unwrap())
            .collect();
        all.sort_by(|x, y| x.id.cmp(&y.id));
        all
    };
    let cached = snapshot(&store);
    assert!(cached.len() > 10, "the walk made items");
    store.mono_board_rebuild().unwrap();
    assert_eq!(snapshot(&store), cached);
    // And each item equals the fold of its own events.
    for item in &cached {
        let events = store.mono_board_events(&item.id).unwrap();
        assert_eq!(fold(&events).as_ref(), Some(item));
    }
}

#[test]
fn an_event_is_stored_as_written_and_never_changed() {
    let store = store();
    let me = mono("m1");
    let id = add(&store, &me, json!({"title": "first"}));
    let before = store.mono_board_events(&id).unwrap();
    handle(
        &store,
        &me,
        "board.update",
        &json!({"id": id, "title": "second"}),
        NOW + 1,
    )
    .unwrap();
    let after = store.mono_board_events(&id).unwrap();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], before[0]);
    assert!(matches!(after[1].change, Change::Edited { .. }));
    // An update that changes nothing appends nothing.
    handle(&store, &me, "board.update", &json!({"id": id}), NOW + 2).unwrap();
    assert_eq!(store.mono_board_events(&id).unwrap().len(), 2);
    // Events round-trip through their JSON form.
    let text = serde_json::to_string(&after[1]).unwrap();
    assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), after[1]);
}

#[test]
fn the_context_section_is_capped_stable_and_shows_the_users_notes() {
    assert_eq!(section(&[]), "");
    let store = store();
    let me = mono("m1");
    let id = add(&store, &me, json!({"title": "closed one"}));
    handle(&store, &me, "board.done", &json!({"id": id}), NOW).unwrap();
    // Only closed items: nothing to say.
    assert_eq!(section(&store.mono_board_items("m1", true).unwrap()), "");

    let decide = add(
        &store,
        &me,
        json!({"title": "pick a DB", "waitingOn": "user"}),
    );
    user_action(
        &store,
        "m1",
        &decide,
        UserAction::Note("Postgres please".into()),
        NOW,
    )
    .unwrap();
    add(
        &store,
        &me,
        json!({"title": "PR #9", "waitingOn": "review", "checkAt": "2026-07-12"}),
    );
    for n in 0..40 {
        add(
            &store,
            &me,
            json!({"title": format!("todo number {n} with a fairly long title to fill the block")}),
        );
    }
    let items = store.mono_board_items("m1", false).unwrap();
    let text = section(&items);
    assert!(text.len() <= SECTION_MAX_BYTES, "{} bytes", text.len());
    assert!(text.starts_with("\n\n<board>\n") && text.ends_with("</board>"));
    let first = text.lines().find(|l| l.starts_with("- ")).unwrap();
    assert!(
        first.contains("waiting for the user") && first.contains("pick a DB"),
        "{first}"
    );
    assert!(first.contains("note (user): Postgres please"), "{first}");
    assert!(
        text.contains("[waiting on review · check 2026-07-12] PR #9"),
        "{text}"
    );
    assert!(!text.contains("closed one"));
    assert!(text.contains("more: board.list)"), "{text}");
    let todos = text.lines().filter(|l| l.contains("[todo]")).count();
    assert!(todos <= SECTION_MAX_TODO, "{todos}");
    // The same board gives the same block, in any order it was read.
    let mut reversed = items.clone();
    reversed.reverse();
    assert_eq!(section(&reversed), text);
}

#[test]
fn a_bad_note_on_add_leaves_no_item_behind() {
    let store = store();
    let me = mono("m1");
    let long = "x".repeat(2001);
    let err = handle(
        &store,
        &me,
        "board.add",
        &json!({"title": "t", "note": long}),
        NOW,
    );
    assert!(err.is_err());
    assert!(titles(&list(&store, &me, json!({"all": true}))).is_empty());
}

#[test]
fn the_user_view_caps_closed_items_but_counts_all_of_them() {
    let store = store();
    let me = mono("m1");
    let open = add(&store, &me, json!({"title": "open"}));
    let total = SHOWN_CLOSED + 5;
    for n in 0..total {
        let id = add(&store, &me, json!({"title": format!("done {n}")}));
        handle(
            &store,
            &me,
            "board.done",
            &json!({"id": id}),
            NOW + n as u64,
        )
        .unwrap();
    }
    // A deleted item is neither shown nor counted.
    let gone = add(&store, &me, json!({"title": "gone"}));
    user_action(&store, "m1", &gone, UserAction::Delete, NOW + 9_000).unwrap();
    let view = user_view(&store, "m1", NOW).unwrap();
    assert_eq!(view["open"], 1);
    assert_eq!(view["closed"], total);
    let items = view["items"].as_array().unwrap();
    assert_eq!(items.len(), 1 + SHOWN_CLOSED);
    assert_eq!(items[0]["id"], open);
    // The newest closed items are the ones kept.
    assert!(items
        .iter()
        .any(|i| i["title"] == format!("done {}", total - 1)));
    assert!(!items.iter().any(|i| i["title"] == "done 0"));
}
