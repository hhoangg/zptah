//! Where an event lands (spec 7): a pure function of the chat type, the permanent thread and the
//! event. No I/O, so both chat types share one test body.
use super::ThreadSource;
use crate::mono::ChatType;

/// What happened that needs a thread. A `thread` of `None` means the event carries no thread
/// (an old launch, a thread that is gone), which falls back to a new root thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteEvent {
    /// A message from the main composer.
    UserMain,
    /// A message from a thread composer.
    UserThread(String),
    /// A delegated session completed.
    Completion {
        thread: Option<String>,
    },
    /// A delegated session needs input.
    NeedsInput {
        thread: Option<String>,
    },
    /// A choice or approval card was answered.
    Card {
        thread: Option<String>,
    },
    Habit {
        name: String,
    },
    Heartbeat,
    Workflow {
        name: String,
    },
    /// A message from another Mono.
    Peer {
        sender_name: String,
    },
    /// The reply to a message this Mono sent.
    PeerReply {
        reply_thread: Option<String>,
    },
    /// A remote update result.
    Remote {
        thread: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Post into this thread.
    Existing(String),
    /// Create a root thread with this origin and author.
    NewRoot {
        source: ThreadSource,
        author: String,
    },
    /// A Single Mono with no permanent thread yet: ensure it first.
    NeedsSingle,
    /// Post into the main channel session of a Threads Mono (ensure its hidden `main` row with
    /// `ensure_main`), recording the message as a `chat` row built by `MonoThread::new_chat`. The
    /// agent answers in place or opens a thread itself (`threads.open`).
    Main,
}

/// Resolves `event` for a Mono of `chat_type`. A Single Mono always gets its permanent thread
/// (`single`); a Threads Mono follows the table of spec section 7.
pub fn resolve_target(chat_type: ChatType, single: Option<&str>, event: &RouteEvent) -> Target {
    if chat_type == ChatType::Single {
        return match single {
            Some(id) => Target::Existing(id.to_owned()),
            None => Target::NeedsSingle,
        };
    }
    let given = |thread: &Option<String>, source: ThreadSource, author: &str| match thread {
        Some(id) => Target::Existing(id.clone()),
        None => root(source, author),
    };
    match event {
        RouteEvent::UserMain => Target::Main,
        RouteEvent::UserThread(id) => Target::Existing(id.clone()),
        RouteEvent::Completion { thread }
        | RouteEvent::NeedsInput { thread }
        | RouteEvent::Card { thread }
        | RouteEvent::Remote { thread } => given(thread, ThreadSource::You, "You"),
        RouteEvent::Habit { name } => root(ThreadSource::Habit, &format!("Habit \u{b7} {name}")),
        RouteEvent::Heartbeat => root(ThreadSource::Heartbeat, "Heartbeat"),
        RouteEvent::Workflow { name } => {
            root(ThreadSource::Workflow, &format!("Workflow \u{b7} {name}"))
        }
        RouteEvent::Peer { sender_name } => root(ThreadSource::Mono, sender_name),
        RouteEvent::PeerReply { reply_thread } => given(reply_thread, ThreadSource::Mono, "Mono"),
    }
}

fn root(source: ThreadSource, author: &str) -> Target {
    Target::NewRoot {
        source,
        author: author.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing(id: &str) -> Target {
        Target::Existing(id.into())
    }

    #[test]
    fn single_always_resolves_to_its_permanent_thread_or_asks_for_one() {
        for event in all_events() {
            assert_eq!(
                resolve_target(ChatType::Single, Some("perm"), &event),
                existing("perm"),
                "{event:?}"
            );
            assert_eq!(
                resolve_target(ChatType::Single, None, &event),
                Target::NeedsSingle,
                "{event:?}"
            );
        }
    }

    fn all_events() -> Vec<RouteEvent> {
        let some = || Some("t1".to_string());
        vec![
            RouteEvent::UserMain,
            RouteEvent::UserThread("t1".into()),
            RouteEvent::Completion { thread: some() },
            RouteEvent::NeedsInput { thread: None },
            RouteEvent::Card { thread: some() },
            RouteEvent::Habit { name: "h".into() },
            RouteEvent::Heartbeat,
            RouteEvent::Workflow { name: "w".into() },
            RouteEvent::Peer {
                sender_name: "Ada".into(),
            },
            RouteEvent::PeerReply { reply_thread: None },
            RouteEvent::Remote { thread: some() },
        ]
    }

    #[test]
    fn both_chat_types_agree_on_what_a_given_thread_means() {
        // One body for both types: Single always lands in "perm", Threads in the given thread.
        for chat_type in [ChatType::Single, ChatType::Threads] {
            let want = |threads: &str| match chat_type {
                ChatType::Single => existing("perm"),
                ChatType::Threads => existing(threads),
            };
            let resolve = |e: RouteEvent| resolve_target(chat_type, Some("perm"), &e);
            assert_eq!(resolve(RouteEvent::UserThread("t9".into())), want("t9"));
            for thread in [
                |t| RouteEvent::Completion { thread: t },
                |t| RouteEvent::NeedsInput { thread: t },
                |t| RouteEvent::Card { thread: t },
                |t| RouteEvent::Remote { thread: t },
                |t| RouteEvent::PeerReply { reply_thread: t },
            ] {
                assert_eq!(resolve(thread(Some("t9".into()))), want("t9"));
            }
        }
    }

    #[test]
    fn only_user_main_of_a_threads_mono_reaches_the_main_channel() {
        for event in all_events() {
            let target = resolve_target(ChatType::Threads, Some("perm"), &event);
            assert_eq!(
                target == Target::Main,
                event == RouteEvent::UserMain,
                "{event:?}"
            );
        }
    }

    #[test]
    fn threads_follows_the_routing_table() {
        let resolve = |e: RouteEvent| resolve_target(ChatType::Threads, Some("ignored"), &e);
        let new_root = |source, author: &str| Target::NewRoot {
            source,
            author: author.into(),
        };
        // A message in the main composer goes to the main channel session, not a new thread.
        assert_eq!(resolve(RouteEvent::UserMain), Target::Main);
        assert_eq!(
            resolve(RouteEvent::Habit {
                name: "Review".into()
            }),
            new_root(ThreadSource::Habit, "Habit \u{b7} Review")
        );
        assert_eq!(
            resolve(RouteEvent::Heartbeat),
            new_root(ThreadSource::Heartbeat, "Heartbeat")
        );
        assert_eq!(
            resolve(RouteEvent::Workflow {
                name: "Ship".into()
            }),
            new_root(ThreadSource::Workflow, "Workflow \u{b7} Ship")
        );
        assert_eq!(
            resolve(RouteEvent::Peer {
                sender_name: "Ada".into()
            }),
            new_root(ThreadSource::Mono, "Ada")
        );
        // A missing thread falls back to a new root thread.
        assert_eq!(
            resolve(RouteEvent::Completion { thread: None }),
            new_root(ThreadSource::You, "You")
        );
        assert_eq!(
            resolve(RouteEvent::PeerReply { reply_thread: None }),
            new_root(ThreadSource::Mono, "Mono")
        );
    }
}
