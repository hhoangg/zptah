//! The sessions a Mono keeps for itself stay out of the native All list and the web and phone
//! list after a restart, also when a build without Threads rewrote the roster in between (it drops
//! `chatType`, so the Threads Mono reads as Single and its channel sessions look like plain chats).
use super::*;
use crate::monos::tests::setup_prepared;
use monocode_core::mono::threads::{self as core_threads, MonoThread, ThreadSource, ThreadStatus};
use monocode_core::store::Store;
use monocode_core::transcript::Row;

const MONO: &str = "cafe0001";

#[derive(Clone, Copy)]
struct Seeded {
    main: i64,
    thread: i64,
    stray: i64,
    run: i64,
    plain: i64,
}

fn user_row(text: &str) -> Row {
    Row {
        role: "user".into(),
        text: text.into(),
        first: true,
        sent_at: None,
    }
}

/// What the data folder holds when the app starts after an older build ran on it.
fn seed(dir: &std::path::Path) -> Seeded {
    let project = dir.to_string_lossy().to_string();
    let mut store = Store::open(&dir.join("native.sqlite")).unwrap();
    let mut session = |title: &str, text: &str| {
        let id = store.create("claude", &project).unwrap().id;
        store.title(id, title).unwrap();
        store.write_rows(id, 0, &[user_row(text)]).unwrap();
        id
    };
    let main = session("copy channel", "hello");
    let thread = session("a thread", "work");
    let stray = session("New Claude Code session", "hello");
    let run = session(
        &format!("Cat \u{b7} {}", monocode_core::mono::heartbeat::RUN_NAME),
        &monocode_core::mono::heartbeat::message(None, &Default::default(), &[], "", 0, 1),
    );
    let plain = session("plain chat", "hi");
    let conn = core_threads::open(&store).unwrap();
    let mut main_row = MonoThread::new(MONO, ThreadSource::Main, "You", "", ThreadStatus::Done, 1);
    main_row.session_id = Some(main);
    core_threads::insert(&conn, &main_row).unwrap();
    let mut thread_row = MonoThread::new(
        MONO,
        ThreadSource::You,
        "You",
        "work",
        ThreadStatus::Done,
        2,
    );
    thread_row.session_id = Some(thread);
    core_threads::insert(&conn, &thread_row).unwrap();
    // The roster as the older build saved it: no `chatType`, and the Single chat it made.
    store
        .save_setting(
            "mono-roster",
            &serde_json::json!({"monos": [{
                "id": MONO, "name": "Copy", "sessionId": stray, "projects": [project],
            }]})
            .to_string(),
        )
        .unwrap();
    Seeded {
        main,
        thread,
        stray,
        run,
        plain,
    }
}

fn started(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Shell>, Seeded, String) {
    let seeded = std::cell::Cell::new(None);
    let s = setup_prepared(cx, false, |dir| seeded.set(Some(seed(dir))));
    (s.window, seeded.get().unwrap(), s.project)
}

/// The shell lists what the store holds, as a start does.
fn load_all(shell: &mut Shell, cx: &mut Context<Shell>) {
    let summaries = locked(&shell.store).unwrap().sessions().unwrap();
    for summary in summaries {
        shell.add_loaded(summary, cx);
    }
}

#[gpui::test]
fn the_all_list_and_a_project_filter_skip_a_threads_monos_sessions_after_a_restart(
    cx: &mut gpui::TestAppContext,
) {
    let (window, seeded, project) = started(cx);
    window
        .update(cx, |shell, _, cx| {
            load_all(shell, cx);
            let hidden = [seeded.main, seeded.thread, seeded.stray, seeded.run];
            for filter in ["project:".to_owned(), format!("project:{project}")] {
                shell.change_session_filter(&filter, cx);
                assert!(shell.sidebar_listable(seeded.plain, cx), "{filter}");
                for id in hidden {
                    assert!(!shell.sidebar_listable(id, cx), "{filter}: session {id}");
                }
            }
        })
        .unwrap();
}

#[gpui::test]
fn the_web_and_phone_list_skip_the_same_sessions(cx: &mut gpui::TestAppContext) {
    let (window, seeded, _) = started(cx);
    window
        .update(cx, |shell, _, cx| {
            load_all(shell, cx);
            let paths = shell.mobile_projects(cx);
            let listed: Vec<i64> = shell
                .mobile_catalog_sessions(&paths, cx)
                .into_iter()
                .map(|entry| entry.id)
                .collect();
            assert!(listed.contains(&seeded.plain), "{listed:?}");
            for id in [seeded.main, seeded.thread, seeded.stray, seeded.run] {
                assert!(!listed.contains(&id), "session {id} is listed: {listed:?}");
            }
        })
        .unwrap();
}
