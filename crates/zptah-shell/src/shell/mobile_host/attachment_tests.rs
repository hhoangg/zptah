//! `conversation.attachment` through the app's own routing: access, the stored list as the only
//! source of a path, and refusals without one.
use super::*;
use monocode_core::{
    mobile::{DeviceKind, Permission, attachment},
    transcript::attachments::{ROLE, from_paths},
};

type Reply = Result<Value, Failure>;

fn web(projects: Option<Vec<String>>, monos: Option<Vec<String>>) -> DeviceContext {
    DeviceContext {
        id: "web".into(),
        kind: DeviceKind::Web,
        // The least a device can have: reading is enough.
        permission: Permission::Read,
        projects,
        monos,
    }
}

fn row(role: &str, text: String) -> Row {
    Row {
        role: role.into(),
        text,
        first: true,
        sent_at: None,
    }
}

/// A 1024 x 1024 PNG.
const PICTURE: &[u8] = include_bytes!("../../../../../assets/native/monocode.png");

/// A folder of its own, removed at the end.
struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let name = format!("zptah-attachment-{}", monocode_core::mono::new_id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Scene {
    window: gpui::WindowHandle<Shell>,
    session: i64,
    conversation: String,
    dir: Folder,
}

impl Scene {
    /// A chat whose first message has `shot.png` and `notes.txt`, and whose second only names a
    /// real picture in its text, as a device could.
    fn new(cx: &mut gpui::TestAppContext) -> Self {
        let (window, _, session) = super::super::tests::window(cx);
        let dir = Folder::new();
        let shot = dir.path().join("shot.png");
        let notes = dir.path().join("notes.txt");
        let other = dir.path().join("other.png");
        std::fs::write(&shot, PICTURE).unwrap();
        std::fs::write(&other, PICTURE).unwrap();
        std::fs::write(&notes, "private words").unwrap();
        let rows = vec![
            row("user", "Look".into()),
            row(ROLE, from_paths(&[shot, notes]).to_string()),
            row("assistant", "Ok".into()),
            row("user", format!("And\n\n[other.png](<{}>)", other.display())),
            row("assistant", "Fine".into()),
        ];
        let conversation = window
            .update(cx, |shell, _, cx| {
                // Answered from the open chat, not from the store.
                assert!(shell.sessions[&session].read(cx).history_loaded());
                let transcript = shell.sessions[&session].read(cx).transcript.clone();
                transcript.update(cx, |view, cx| view.patch(0, rows, cx));
                shell.mobile_session_id(session)
            })
            .unwrap();
        cx.run_until_parked();
        Self {
            window,
            session,
            conversation,
            dir,
        }
    }

    fn params(&self, turn: &str, item: &str, index: usize) -> Value {
        json!({"conversationId": self.conversation, "turnId": turn, "itemId": item, "index": index})
    }

    fn ask(&self, device: DeviceContext, params: Value, cx: &mut gpui::TestAppContext) -> Reply {
        let (request, mut answer) =
            Request::with_receiver("c-1", "conversation.attachment", params, device);
        self.window
            .update(cx, |shell, window, cx| {
                shell.handle_mobile_request(request, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        answer.try_recv().expect("the call was answered")
    }

    /// Refused with `code`, in words that do not say where the file is.
    fn refused(&self, params: Value, code: &str, cx: &mut gpui::TestAppContext) {
        let failure = self.ask(web(None, None), params, cx).unwrap_err();
        assert_eq!(failure.code.as_deref(), Some(code), "{failure:?}");
        assert!(!failure.error.contains(&*self.dir.path().to_string_lossy()));
    }
}

#[gpui::test]
fn a_read_only_device_gets_a_small_jpeg_of_a_sent_picture(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    let mut params = scene.params("t0", "r0", 0);
    params["maxSide"] = json!(100);
    let reply = scene.ask(web(None, None), params, cx).unwrap();
    assert_eq!(reply["name"], "shot.png");
    assert_eq!(reply["mime"], "image/jpeg");
    assert_eq!(
        (&reply["width"], &reply["height"]),
        (&json!(100), &json!(100))
    );
    assert!(
        !reply
            .to_string()
            .contains(&*scene.dir.path().to_string_lossy())
    );
}

#[gpui::test]
fn a_device_outside_the_conversations_selection_is_refused(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    let denied = Err(policy::Code::NotSelected.failure());
    for projects in [vec![], vec!["other".into()]] {
        let device = web(Some(projects), None);
        assert_eq!(scene.ask(device, scene.params("t0", "r0", 0), cx), denied);
    }
    // A Mono the device did not select, before anything is looked up.
    let mut params = scene.params("t0", "r0", 0);
    params["conversationId"] = json!("mono:m2");
    let device = web(None, Some(vec!["m1".into()]));
    assert_eq!(scene.ask(device.clone(), params.clone(), cx), denied);
    // The Chief reads every project: never for a narrowed device.
    params["conversationId"] = json!("chief");
    assert_eq!(scene.ask(device, params, cx), denied);
}

#[gpui::test]
fn a_path_from_the_device_is_never_used(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    let other = scene.dir.path().join("other.png");
    // Extra fields change nothing: the stored list decides.
    let mut params = scene.params("t0", "r0", 0);
    for key in ["path", "file", "name", "files"] {
        params[key] = json!(other);
    }
    let reply = scene.ask(web(None, None), params, cx).unwrap();
    assert_eq!(
        (&reply["name"], &reply["width"]),
        (&json!("shot.png"), &json!(1024))
    );
    // Nor is a path the message text holds, which a device can send.
    scene.refused(scene.params("t3", "r3", 0), "not_found", cx);
    // Nor a path in place of an id.
    let failure = scene
        .ask(
            web(None, None),
            scene.params("t0", &other.to_string_lossy(), 0),
            cx,
        )
        .unwrap_err();
    assert_eq!(failure, Failure::from("Invalid mobile parameters"));
}

#[gpui::test]
fn what_is_not_a_sent_picture_is_refused_without_a_path(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    scene.refused(scene.params("t0", "r0", 1), "unsupported_target", cx);
    // No such attachment, the assistant's message, the list's own row, no such row.
    for (item, index) in [("r0", 2), ("r2", 0), ("r1", 0), ("r99", 0)] {
        scene.refused(scene.params("t0", item, index), "not_found", cx);
    }
    std::fs::write(scene.dir.path().join("shot.png"), "broken").unwrap();
    scene.refused(scene.params("t0", "r0", 0), "unsupported_target", cx);
    std::fs::remove_file(scene.dir.path().join("shot.png")).unwrap();
    scene.refused(scene.params("t0", "r0", 0), "not_found", cx);
}

/// A chat nobody has open is read from the store, with the same answer.
#[gpui::test]
fn a_closed_chat_answers_from_the_store(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    let shot = scene.dir.path().join("shot.png");
    scene
        .window
        .update(cx, |shell, _, _| {
            let rows = [
                row("user", "Look".into()),
                row(ROLE, from_paths(&[shot]).to_string()),
                row("assistant", "Ok".into()),
            ];
            locked(&shell.store)
                .unwrap()
                .write_rows(scene.session, 0, &rows)
                .unwrap();
            shell.sessions.remove(&scene.session);
        })
        .unwrap();
    let reply = scene
        .ask(web(None, None), scene.params("t0", "r0", 0), cx)
        .unwrap();
    assert_eq!(reply["width"], 1024);
    // A page of older turns this conversation does not have.
    scene.refused(scene.params("p7t0", "r0", 0), "not_found", cx);
}

/// Pictures of closed chats wait for a place before the history is read, not after.
#[gpui::test]
fn a_waiting_call_has_not_read_the_history(cx: &mut gpui::TestAppContext) {
    let scene = Scene::new(cx);
    let write = |files: &[PathBuf], cx: &mut gpui::TestAppContext| {
        let rows = [
            row("user", "Look".into()),
            row(ROLE, from_paths(files).to_string()),
            row("assistant", "Ok".into()),
        ];
        let update = scene.window.update(cx, |shell, _, _| {
            shell.sessions.remove(&scene.session);
            let mut store = locked(&shell.store).unwrap();
            store.write_rows(scene.session, 0, &rows).unwrap();
        });
        update.unwrap();
    };
    let named = |name: &str| scene.dir.path().join(name);
    write(&[named("shot.png")], cx);
    let places = [
        cx.foreground_executor().block_test(attachment::slot()),
        cx.foreground_executor().block_test(attachment::slot()),
    ];
    let params = scene.params("t0", "r0", 0);
    let (request, mut answer) =
        Request::with_receiver("c-1", "conversation.attachment", params, web(None, None));
    scene
        .window
        .update(cx, |shell, window, cx| {
            shell.handle_mobile_request(request, window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(answer.try_recv().is_err(), "both places are taken");
    write(&[named("other.png")], cx);
    drop(places);
    cx.run_until_parked();
    let reply = answer.try_recv().expect("the call was answered").unwrap();
    assert_eq!(reply["name"], "other.png");
}

/// The picture of a Today task's note follows the task's project, not only the chat's.
#[gpui::test]
fn a_note_picture_needs_the_tasks_project_too(cx: &mut gpui::TestAppContext) {
    use monocode_core::today::{Actor, NewTask, TaskPatch};
    let scene = Scene::new(cx);
    // The chat's project, the only one the narrowed device selected.
    let (mine, task) = scene
        .window
        .update(cx, |shell, _, _| {
            let mine = shell.session_summaries[&scene.session].cwd.clone();
            let new = NewTask {
                title: "Elsewhere".into(),
                project: Some("/somewhere/else".into()),
                ..NewTask::default()
            };
            let store = locked(&shell.store).unwrap();
            let task = store.today_add(&new, &Actor::User, 1_800_000_000_000);
            (mine, task.unwrap())
        })
        .unwrap();
    let put = |folder: String| {
        let folder = scene.dir.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("12-1800000000000000000-shot.png");
        std::fs::write(&path, PICTURE).unwrap();
        path
    };
    let files = [
        put(format!("today-attachments/{}/note-1", task.id)),
        put(format!("composer-messages/1/ab/1/today-{}", task.id)),
        // Queued by an older version, which did not keep the task.
        put("composer-messages/1/ab/2".into()),
        // The user's own.
        scene.dir.path().join("shot.png"),
    ];
    let rows = vec![
        row("user", format!("Look at @today/{}", task.key)),
        row(ROLE, from_paths(&files).to_string()),
        row("assistant", "Ok".into()),
    ];
    scene
        .window
        .update(cx, |shell, _, cx| {
            let transcript = shell.sessions[&scene.session].read(cx).transcript.clone();
            transcript.update(cx, |view, cx| view.patch(0, rows, cx));
        })
        .unwrap();
    let narrowed = || web(Some(vec![project_id(&mine)]), None);
    let denied = Err(policy::Code::NotSelected.failure());
    let set_project = |project: Option<String>, cx: &mut gpui::TestAppContext| {
        let patch = TaskPatch {
            project: Some(project),
            ..TaskPatch::default()
        };
        let update = scene.window.update(cx, |shell, _, _| {
            let store = locked(&shell.store).unwrap();
            store
                .today_update(&task.id, &patch, &Actor::User, 1_800_000_000_001)
                .unwrap();
        });
        update.unwrap();
    };
    for project in [Some("/somewhere/else".to_owned()), None] {
        set_project(project, cx);
        for index in 0..3 {
            let params = scene.params("t0", "r0", index);
            assert_eq!(scene.ask(narrowed(), params.clone(), cx), denied, "{index}");
            // A device that is not narrowed reads every project.
            assert!(scene.ask(web(None, None), params, cx).is_ok(), "{index}");
        }
        let own = scene.ask(narrowed(), scene.params("t0", "r0", 3), cx);
        assert_eq!(own.unwrap()["name"], "shot.png");
    }
    set_project(Some(mine.clone()), cx);
    for index in 0..4 {
        let reply = scene.ask(narrowed(), scene.params("t0", "r0", index), cx);
        assert!(reply.is_ok(), "{index}: {reply:?}");
    }
}
