//! `queue` in a conversation's state and the `conversation.waiting*` changes, through the
//! app's own request routing.
use super::*;
use monocode_core::mobile::{DeviceKind, Permission};

fn web(permission: Permission, projects: Option<Vec<String>>) -> DeviceContext {
    DeviceContext {
        id: "web".into(),
        kind: DeviceKind::Web,
        permission,
        projects,
        monos: None,
    }
}

fn run(
    cx: &mut gpui::TestAppContext,
    window: gpui::WindowHandle<Shell>,
    command: &str,
    method: &str,
    params: Value,
    device: DeviceContext,
) -> Result<Value, Failure> {
    let (request, mut answer) = Request::with_receiver(command, method, params, device);
    window
        .update(cx, |shell, window, cx| {
            shell.handle_mobile_request(request, window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    answer.try_recv().expect("the request is answered")
}

#[gpui::test]
fn a_device_reads_and_changes_a_sessions_queue_without_repeating_or_misapplying(
    cx: &mut gpui::TestAppContext,
) {
    let (window, id, _) = super::super::tests::window(cx);
    let control = || web(Permission::Control, None);
    let conversation = window
        .update(cx, |shell, _, cx| {
            let view = shell.sessions[&id].clone();
            view.update(cx, |view, cx| view.load(cx));
            shell.mobile_session_id(id)
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&id].update(cx, |view, cx| {
                view.test_pause_queue();
                view.chief_queue("first".into(), cx).unwrap();
                view.chief_queue("second".into(), cx).unwrap();
            })
        })
        .unwrap();
    cx.run_until_parked();
    let read = |cx: &mut gpui::TestAppContext, command: &str| {
        run(
            cx,
            window,
            command,
            "conversation.read",
            json!({"conversationId": conversation}),
            web(Permission::Read, None),
        )
        .unwrap()["queue"]
            .clone()
    };
    let queue = read(cx, "read-1");
    assert_eq!(queue["paused"], true);
    assert_eq!(queue["items"][0]["text"], "first");
    assert_eq!(queue["items"][1]["text"], "second");
    assert_eq!(queue["items"][0]["canEdit"], true);
    let item = |at: usize, queue: &Value| {
        (
            queue["items"][at]["id"].as_str().unwrap().to_owned(),
            queue["items"][at]["version"].as_str().unwrap().to_owned(),
        )
    };
    let (first, version) = item(0, &queue);
    let (second, second_version) = item(1, &queue);
    let edit = json!({"conversationId": conversation, "messageId": first, "version": version, "text": "first, better"});

    // Read permission changes nothing, and neither does a device without the project.
    for (command, device, refusal) in [
        (
            "no-1",
            web(Permission::Read, None),
            policy::Code::ReadOnly.failure(),
        ),
        (
            "no-2",
            web(Permission::Control, Some(vec!["other".into()])),
            policy::Code::NotSelected.failure(),
        ),
    ] {
        let answer = run(
            cx,
            window,
            command,
            "conversation.waitingEdit",
            edit.clone(),
            device,
        );
        assert_eq!(answer, Err(refusal));
    }

    let done = Ok(json!({"sessionId": conversation, "outcome": "done"}));
    let outcome = |name: &str| Ok(json!({"sessionId": conversation, "outcome": name}));
    let answer = run(
        cx,
        window,
        "e1",
        "conversation.waitingEdit",
        edit.clone(),
        control(),
    );
    assert_eq!(answer, done);
    assert_eq!(read(cx, "read-2")["items"][0]["text"], "first, better");
    // The same command again answers the same and does nothing.
    let again = run(
        cx,
        window,
        "e1",
        "conversation.waitingEdit",
        edit.clone(),
        control(),
    );
    assert_eq!(again, done);
    // Words the device has not seen are never written over.
    let stale = run(
        cx,
        window,
        "e2",
        "conversation.waitingEdit",
        edit,
        control(),
    );
    assert_eq!(stale, outcome("changed"));

    let remove =
        json!({"conversationId": conversation, "messageId": second, "version": second_version});
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&id].update(cx, |view, _| view.test_mark_sending(&second))
        })
        .unwrap();
    for method in ["conversation.waitingRemove", "conversation.waitingSend"] {
        let answer = run(cx, window, method, method, remove.clone(), control());
        assert_eq!(answer, outcome("alreadySent"), "{method}");
    }
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&id].update(cx, |view, cx| view.test_follow_up_delivered(&second, cx))
        })
        .unwrap();
    let answer = run(
        cx,
        window,
        "r1",
        "conversation.waitingRemove",
        remove,
        control(),
    );
    assert_eq!(answer, outcome("alreadySent"));

    let version = item(0, &read(cx, "read-3")).1;
    let remove = json!({"conversationId": conversation, "messageId": first, "version": version});
    let answer = run(
        cx,
        window,
        "r2",
        "conversation.waitingRemove",
        remove.clone(),
        control(),
    );
    assert_eq!(answer, done);
    let answer = run(
        cx,
        window,
        "r3",
        "conversation.waitingRemove",
        remove,
        control(),
    );
    assert_eq!(answer, outcome("gone"));
    // An empty queue is left out of the state.
    assert!(read(cx, "read-4").is_null());
}
