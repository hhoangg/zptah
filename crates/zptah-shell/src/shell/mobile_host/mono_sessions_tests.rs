//! `monoSessions` of `workspace.list` and `includeMonoSessions` of `sessions.list`: the sessions
//! a Mono started that the sidebar hides.
use super::*;
use monocode_core::mobile::{DeviceKind, Permission};

const PROJECT: &str = "/work/another-project";

struct Scene {
    window: gpui::WindowHandle<Shell>,
    /// A saved session of [`PROJECT`], open, among the launches of `mono`.
    session: i64,
    mono: String,
    other: String,
}

fn device(projects: Option<Vec<String>>, monos: Option<Vec<String>>) -> DeviceContext {
    DeviceContext {
        id: "web".into(),
        kind: DeviceKind::Web,
        permission: Permission::Control,
        projects,
        monos,
    }
}

fn launch(session: i64) -> monocode_core::mono::Launch {
    monocode_core::mono::Launch {
        session_id: session,
        cwd: PROJECT.into(),
        title: "Started".into(),
        harness: "codex".into(),
        model: None,
        origin_turn: 1,
        notify_on_complete: false,
        completed: false,
        dismissed: false,
        each: false,
        visible: false,
        origin: None,
    }
}

impl Scene {
    fn new(cx: &mut gpui::TestAppContext) -> Self {
        let (window, session, _) = super::super::tests::window(cx);
        let made = window
            .update(cx, |shell, window, cx| {
                let monos = shell.mono_manager();
                monos.update(cx, |m, cx| {
                    let mut ids = Vec::new();
                    for _ in 0..2 {
                        m.create(Vec::new(), window, cx);
                        ids.push(m.current().unwrap().id.clone());
                    }
                    let mono = m.roster.get_mut(&ids[0]).unwrap();
                    mono.launches.push(launch(session));
                    ids
                })
            })
            .unwrap();
        cx.run_until_parked();
        Self {
            window,
            session,
            mono: made[0].clone(),
            other: made[1].clone(),
        }
    }

    fn shell<R>(
        &self,
        cx: &mut gpui::TestAppContext,
        run: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        self.window.update(cx, run).unwrap()
    }

    fn busy(&self, busy: bool, cx: &mut gpui::TestAppContext) {
        self.shell(cx, |shell, _, cx| {
            shell.sessions[&self.session].update(cx, |chat, _| chat.busy = busy)
        });
    }

    fn catalog(&self, cx: &mut gpui::TestAppContext) -> Value {
        let task = self.shell(cx, |shell, _, cx| shell.mobile_catalog_for_test(cx));
        cx.foreground_executor().block_test(task)
    }

    fn wire(&self, cx: &mut gpui::TestAppContext) -> String {
        self.shell(cx, |shell, _, _| shell.mobile_session_id(self.session))
    }

    fn ask(
        &self,
        cx: &mut gpui::TestAppContext,
        device: &DeviceContext,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        let (request, mut answer) = Request::with_receiver("c1", method, params, device.clone());
        self.shell(cx, |shell, window, cx| {
            shell.handle_mobile_request(request, window, cx)
        });
        cx.run_until_parked();
        answer.try_recv().expect("the app answered")
    }
}

fn ids(catalog: &Value, list: &str) -> Vec<String> {
    catalog[list]
        .as_array()
        .unwrap_or_else(|| panic!("no {list}"))
        .iter()
        .map(|card| card["id"].as_str().unwrap().to_owned())
        .collect()
}

fn show_in_sidebar(s: &Scene, show: bool, cx: &mut gpui::TestAppContext) {
    s.shell(cx, |shell, _, cx| {
        shell.monos.clone().unwrap().update(cx, |m, _| {
            let mono = m.roster.get_mut(&s.mono).unwrap();
            mono.show_started_sessions_in_sidebar = show;
        })
    });
}

#[gpui::test]
fn a_hidden_started_session_is_listed_apart_with_its_mono(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    let id = s.wire(cx);
    let idle = s.catalog(cx);
    assert_eq!(ids(&idle, "monoSessions"), std::slice::from_ref(&id));
    assert!(!ids(&idle, "sessions").contains(&id));
    assert_eq!(idle["monoSessions"][0]["busy"], false);

    s.busy(true, cx);
    let working = s.catalog(cx);
    let card = working["monoSessions"][0].clone();
    assert_eq!(card["monoId"], s.mono.as_str());
    assert_eq!(card["projectId"], project_id(PROJECT));
    assert_eq!(card["busy"], true);
    assert!(card.get("waiting").is_none());

    // Shown in the sidebar, it is in the normal list and not repeated: the same card without
    // `monoId`.
    show_in_sidebar(&s, true, cx);
    let shown = s.catalog(cx);
    assert!(ids(&shown, "monoSessions").is_empty());
    let normal = shown["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["id"] == id.as_str())
        .unwrap();
    let mut plain = card;
    plain.as_object_mut().unwrap().remove("monoId");
    assert_eq!(&plain, normal);
    show_in_sidebar(&s, false, cx);

    let _controls = s.shell(cx, |shell, _, cx| {
        shell.sessions[&s.session].update(cx, |chat, _| {
            chat.mobile_test_wait_on(&[("a1", "Run", "ls")], AccessMode::Supervised)
        })
    });
    assert_eq!(s.catalog(cx)["monoSessions"][0]["waiting"], "approval");
}

#[gpui::test]
fn a_session_known_only_by_its_remote_mark_is_busy_while_marked(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    for (mark, busy) in [((true, false), true), ((false, false), false)] {
        s.shell(cx, |shell, _, _| {
            shell.sessions.remove(&s.session);
            shell.remote_marks.insert(s.session, mark);
        });
        assert_eq!(s.catalog(cx)["monoSessions"][0]["busy"], busy);
    }
}

#[gpui::test]
fn what_is_hidden_for_another_reason_stays_out(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    s.busy(true, cx);
    assert_eq!(ids(&s.catalog(cx), "monoSessions").len(), 1);
    type Change = fn(&mut Shell, i64, &str, bool, &mut Context<Shell>);
    let cases: [(&str, Change); 7] = [
        ("the Chief", |shell, id, _, on, cx| {
            shell.monos.clone().unwrap().update(cx, |m, _| {
                let chief = m.roster.chief.get_or_insert_default();
                chief.session_id = on.then_some(id);
            })
        }),
        ("a Mono chat", |shell, id, mono, on, cx| {
            shell.monos.clone().unwrap().update(cx, |m, _| {
                let own = m.roster.get_mut(mono).unwrap();
                own.session_id = on.then_some(id);
            })
        }),
        ("a workflow question", |shell, id, _, on, cx| {
            shell.monos.clone().unwrap().update(cx, |m, _| {
                m.roster.hidden_sessions.retain(|hidden| *hidden != id);
                if on {
                    m.roster.hidden_sessions.push(id);
                }
            })
        }),
        ("a habit run", |shell, id, mono, on, cx| {
            shell.monos.clone().unwrap().update(cx, |m, _| {
                let habits = &mut m.roster.get_mut(mono).unwrap().habit_sessions;
                habits.retain(|run| *run != id);
                if on {
                    habits.push(id);
                }
            })
        }),
        ("a worker", |shell, id, _, on, _| {
            shell.orchestration_summaries.clear();
            if on {
                let task = monocode_core::orchestration::SummaryTask {
                    session: Some(id),
                    ..Default::default()
                };
                shell.orchestration_summaries.insert(
                    -1,
                    monocode_core::orchestration::Summary {
                        tasks: vec![task],
                        live: true,
                    },
                );
            }
        }),
        ("an archived session", |shell, id, _, on, cx| {
            shell.sessions[&id].update(cx, |chat, _| chat.summary.archived = on)
        }),
        ("a workflow step", |shell, id, _, on, cx| {
            if on {
                shell.workflow_step_started(
                    id,
                    &id.to_string(),
                    monocode_core::store::WorkflowStepMark {
                        workflow_id: "wf-aaaaaaaa".into(),
                        run_id: "run-1".into(),
                        node_id: "dev".into(),
                    },
                    cx,
                );
            } else {
                shell.workflow_steps.remove(&id);
            }
        }),
    ];
    for (what, change) in cases {
        // Read from the source of the list: a Mono's chat also changes the Mono's own card.
        let count = |cx: &mut gpui::TestAppContext| {
            s.shell(cx, |shell, _, cx| {
                let paths = shell.mobile_projects(cx);
                shell
                    .mono_started_sessions(&paths, &HashSet::new(), None, cx)
                    .len()
            })
        };
        s.shell(cx, |shell, _, cx| {
            change(shell, s.session, &s.other, true, cx)
        });
        assert_eq!(count(cx), 0, "{what}");
        s.shell(cx, |shell, _, cx| {
            change(shell, s.session, &s.other, false, cx)
        });
        assert_eq!(count(cx), 1, "after {what}");
    }
}

#[gpui::test]
fn a_limited_device_sees_a_mono_session_only_with_its_project_and_mono_and_can_use_it(
    cx: &mut gpui::TestAppContext,
) {
    let s = Scene::new(cx);
    let id = s.wire(cx);
    s.busy(true, cx);
    let catalog = s.catalog(cx);
    let project = project_id(PROJECT);
    let elsewhere = project_id("/work/monocode");
    let sees = |device: &DeviceContext| {
        let mut reply = catalog.clone();
        policy::filter_reply(device, "workspace.list", &mut reply);
        ids(&reply, "monoSessions").contains(&id)
    };
    for hidden in [
        device(Some(vec![elsewhere.clone()]), None),
        device(Some(vec![]), None),
        device(None, Some(vec![s.other.clone()])),
        device(None, Some(vec![])),
        device(Some(vec![project.clone()]), Some(vec![s.other.clone()])),
        device(Some(vec![elsewhere]), Some(vec![s.mono.clone()])),
    ] {
        assert!(!sees(&hidden), "{hidden:?}");
    }
    let mut phone = device(None, None);
    phone.kind = DeviceKind::Phone;
    for shown in [
        device(None, None),
        device(Some(vec![project.clone()]), Some(vec![s.mono.clone()])),
        phone,
    ] {
        assert!(sees(&shown), "{shown:?}");
        let read = s.ask(
            cx,
            &shown,
            "conversation.read",
            json!({"conversationId": id}),
        );
        assert!(read.is_ok(), "{read:?}");
        s.shell(cx, |shell, window, cx| {
            assert_eq!(
                shell.mobile_approval_session(&id, &shown, cx),
                Ok(s.session)
            );
            assert!(
                shell
                    .mobile_session_command(
                        &shown,
                        "session.cancel",
                        &json!({"conversationId": id}),
                        window,
                        cx
                    )
                    .is_ok()
            );
        });
        s.busy(true, cx);
    }
}

#[gpui::test]
fn the_catalog_builds_only_the_recent_ones_and_a_page_request_reads_them_all(
    cx: &mut gpui::TestAppContext,
) {
    let s = Scene::new(cx);
    const OLD: i64 = 1_600;
    s.shell(cx, |shell, _, cx| {
        let summary = shell.session_summaries[&s.session].clone();
        let monos = shell.monos.clone().unwrap();
        for id in 10_000..10_000 + OLD {
            let mut old = summary.clone();
            old.id = id;
            old.updated_at = id as u64;
            shell.session_summaries.insert(id, old);
            monos.update(cx, |m, _| {
                let mono = m.roster.get_mut(&s.mono).unwrap();
                mono.launches.push(launch(id));
            });
        }
        // The oldest one runs.
        shell.remote_marks.insert(10_000, (true, false));
    });
    let read = |limit: Option<usize>, cx: &mut gpui::TestAppContext| {
        s.shell(cx, |shell, _, cx| {
            let paths = shell.mobile_projects(cx);
            let before = shell.catalog_rebuilds.get();
            let started = shell.mono_started_sessions(&paths, &HashSet::new(), limit, cx);
            let ids: Vec<i64> = started.iter().map(|s| s.entry.id).collect();
            (ids, shell.catalog_rebuilds.get() - before)
        })
    };
    let (poll, built) = read(Some(IDLE_MONO_SESSIONS), cx);
    assert!(poll.contains(&10_000), "the one at work, however old");
    assert_eq!(poll.len(), IDLE_MONO_SESSIONS + 1);
    assert_eq!(built, IDLE_MONO_SESSIONS + 1);
    let (_, again) = read(Some(IDLE_MONO_SESSIONS), cx);
    assert!(
        again <= 1,
        "only an open conversation is built again: {again}"
    );
    let (all, _) = read(None, cx);
    assert_eq!(all.len() as i64, OLD + 1);
}

#[gpui::test]
fn a_page_request_answers_the_hidden_sessions_of_its_project(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    let id = s.wire(cx);
    let page = |project: &str, cx: &mut gpui::TestAppContext| {
        let params = json!({"projectId": project_id(project), "includeMonoSessions": true});
        s.ask(cx, &device(None, None), "sessions.list", params)
            .unwrap()
    };
    let own = page(PROJECT, cx);
    assert_eq!(ids(&own, "monoSessions"), [id]);
    assert_eq!(own["monoSessions"][0]["monoId"], s.mono.as_str());
    assert!(ids(&page("/work/monocode", cx), "monoSessions").is_empty());
    show_in_sidebar(&s, true, cx);
    assert!(ids(&page(PROJECT, cx), "monoSessions").is_empty());
}

#[gpui::test]
fn a_session_two_monos_list_reaches_a_device_with_either(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    s.shell(cx, |shell, _, cx| {
        shell.monos.clone().unwrap().update(cx, |m, _| {
            let other = m.roster.get_mut(&s.other).unwrap();
            other.launches.push(launch(s.session));
        })
    });
    let catalog = s.catalog(cx);
    for mono in [&s.mono, &s.other] {
        let mut reply = catalog.clone();
        let limited = device(None, Some(vec![mono.clone()]));
        policy::filter_reply(&limited, "workspace.list", &mut reply);
        assert_eq!(reply["monoSessions"][0]["monoId"], mono.as_str());
        assert!(reply["monoSessions"][0].get("monoIds").is_none());
    }
}

#[gpui::test]
fn a_folder_no_project_holds_is_looked_up_once(cx: &mut gpui::TestAppContext) {
    let s = Scene::new(cx);
    s.shell(cx, |shell, _, cx| {
        let summary = shell.session_summaries[&s.session].clone();
        let monos = shell.monos.clone().unwrap();
        for id in 10_000..10_300 {
            let mut old = summary.clone();
            old.id = id;
            old.cwd = "/work/removed".into();
            shell.session_summaries.insert(id, old);
            monos.update(cx, |m, _| {
                let mono = m.roster.get_mut(&s.mono).unwrap();
                mono.launches.push(launch(id));
            });
        }
        let paths = shell.mobile_projects(cx);
        let before = shell.catalog_rebuilds.get();
        let limit = Some(IDLE_MONO_SESSIONS);
        let started = shell.mono_started_sessions(&paths, &HashSet::new(), limit, cx);
        assert_eq!(started.len(), 1);
        assert_eq!(shell.catalog_rebuilds.get() - before, 2);
    });
}
