//! The driver on an in-memory host: no UI toolkit, no store, no clock.
use super::*;
use crate::mono::channel_main::NUDGE_TEXT;

const MONO: &str = "m";
const MAIN: &str = "main-row";
const SESSION: i64 = 7;

#[derive(Default)]
struct FakeHost {
    now: u64,
    next_id: u32,
    busy: bool,
    running: Option<String>,
    view: Option<(Vec<Row>, bool, bool)>,
    turns: HashMap<i64, MainTurn>,
    rows: HashMap<String, MonoThread>,
    aliases: HashMap<String, String>,
    /// Rows that left the unsettled ones (what the store holds).
    stored: HashMap<String, MonoThread>,
    counts: HashMap<String, i64>,
    writes: Vec<ChatWrite>,
    flushed: u32,
    outbox: Vec<Message>,
    released: Vec<String>,
    discarded: Vec<String>,
    sent_again: Vec<(String, String, String, Vec<String>)>,
    seeded: Vec<(String, String)>,
    pointed: Vec<(String, String)>,
}

impl ChannelState for FakeHost {
    fn now_ms(&self) -> u64 {
        self.now
    }
    fn turns(&self) -> &HashMap<i64, MainTurn> {
        &self.turns
    }
    fn turns_mut(&mut self) -> &mut HashMap<i64, MainTurn> {
        &mut self.turns
    }
    fn chat_rows(&self) -> &HashMap<String, MonoThread> {
        &self.rows
    }
    fn aliases(&self) -> &HashMap<String, String> {
        &self.aliases
    }
    fn aliases_mut(&mut self) -> &mut HashMap<String, String> {
        &mut self.aliases
    }
    fn find_row(&self, _mono: &str, id: &str) -> Option<MonoThread> {
        self.rows.get(id).or_else(|| self.stored.get(id)).cloned()
    }
    fn point_chat_at(&mut self, _mono: &str, chat: &str, message: &str) {
        self.pointed.push((chat.to_owned(), message.to_owned()));
        if let Some(row) = self.rows.get_mut(chat) {
            row.source_ref = Some(message.to_owned());
        }
    }
    fn write(&mut self, write: ChatWrite) {
        self.writes.push(write);
    }
}

impl ChannelHost for FakeHost {
    fn new_message_id(&mut self) -> String {
        self.next_id += 1;
        format!("fresh{}", self.next_id)
    }
    fn mono_of_session(&self, session: i64) -> Option<String> {
        (session == SESSION).then(|| MONO.to_owned())
    }
    fn main_thread(&self, mono: &str) -> Option<String> {
        (mono == MONO).then(|| MAIN.to_owned())
    }
    fn main_busy(&self, _thread: &str) -> bool {
        self.busy
    }
    fn running_message(&self, _mono: &str) -> Option<String> {
        self.running.clone()
    }
    fn with_view<R>(&self, session: i64, read: impl FnOnce(&[Row], bool, bool) -> R) -> Option<R> {
        let (rows, limited, approval) = self.view.as_ref().filter(|_| session == SESSION)?;
        Some(read(rows, *limited, *approval))
    }
    fn shift_count(&mut self, _mono: &str, status: ThreadStatus, _unread: bool, add: bool) {
        *self.counts.entry(format!("{status:?}")).or_default() += if add { 1 } else { -1 };
    }
    fn row_stored(&mut self, row: &MonoThread) {
        self.rows.insert(row.id.clone(), row.clone());
    }
    fn row_changed(&mut self, row: &MonoThread, settled: bool) {
        if settled {
            self.rows.remove(&row.id);
            self.stored.insert(row.id.clone(), row.clone());
        } else {
            self.rows.insert(row.id.clone(), row.clone());
        }
    }
    fn flush_writes(&mut self) {
        self.flushed += 1;
    }
    fn outbox(&self, _mono: &str) -> &[Message] {
        &self.outbox
    }
    fn release_outbox(&mut self, _mono: &str, message: &str) {
        self.released.push(message.to_owned());
        for queued in self.outbox.iter_mut().filter(|q| q.id == message) {
            queued.error = None;
        }
    }
    fn discard_outbox(&mut self, _mono: &str, message: &str) {
        self.discarded.push(message.to_owned());
        self.outbox.retain(|q| q.id != message);
    }
    fn send_again(
        &mut self,
        _mono: &str,
        thread: &str,
        message: String,
        text: String,
        attachments: Vec<String>,
    ) {
        self.sent_again
            .push((thread.to_owned(), message, text, attachments));
    }
    fn open_seeded_thread(&mut self, _mono: &str, title: &str, seed: String) -> String {
        self.seeded.push((title.to_owned(), seed));
        format!("thread{}", self.seeded.len())
    }
}

fn message(id: &str, text: &str, internal: bool) -> Message {
    Message {
        id: id.to_owned(),
        text: text.to_owned(),
        sent_at: None,
        internal,
        error: None,
        attachments: Vec::new(),
        thread: Some(MAIN.to_owned()),
    }
}

fn row(role: &str, text: &str, first: bool) -> Row {
    Row {
        role: role.to_owned(),
        text: text.to_owned(),
        first,
        sent_at: None,
    }
}

/// Sends a user message the way the app does: the row is made, the message joins the outbox.
fn send(host: &mut FakeHost, id: &str, text: &str) -> Message {
    chat_enqueued(host, MONO, MAIN, id, text, &[]);
    let sent = message(id, text, false);
    host.outbox.push(sent.clone());
    sent
}

/// Starts the turn of `sent`: it leaves the outbox and runs.
fn start(host: &mut FakeHost, sent: &Message, rows_before: usize) {
    host.outbox.retain(|q| q.id != sent.id);
    host.running = Some(sent.id.clone());
    main_turn_started(host, SESSION, sent, rows_before);
}

fn status_of(host: &FakeHost, chat: &str) -> ThreadStatus {
    host.find_row(MONO, chat).unwrap().status
}

fn body_of(host: &FakeHost, chat: &str) -> RootBody {
    RootBody::parse(
        host.find_row(MONO, chat)
            .unwrap()
            .root_body
            .as_deref()
            .unwrap(),
    )
}

fn finishes(host: &FakeHost) -> Vec<&ChatWrite> {
    host.writes
        .iter()
        .filter(|write| matches!(write, ChatWrite::Finish { .. }))
        .collect()
}

#[test]
fn a_message_while_the_session_is_busy_is_queued_and_an_idle_one_runs() {
    let mut host = FakeHost::default();
    send(&mut host, "a", "first");
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Running);
    assert!(!body_of(&host, "chat-a").queued);

    host.busy = true;
    send(&mut host, "b", "second");
    assert_eq!(status_of(&host, "chat-b"), ThreadStatus::Quiet);
    assert!(body_of(&host, "chat-b").queued);
    assert_eq!(host.counts["Running"], 1);
    assert!(matches!(host.writes[0], ChatWrite::Insert(_)));
    assert_eq!(host.writes.len(), 2);
}

#[test]
fn a_message_behind_a_waiting_one_is_queued_but_a_failed_one_holds_nothing_back() {
    let mut host = FakeHost::default();
    send(&mut host, "a", "first");
    send(&mut host, "b", "second");
    assert_eq!(status_of(&host, "chat-b"), ThreadStatus::Quiet);

    let mut host = FakeHost::default();
    send(&mut host, "a", "first");
    host.outbox[0].error = Some("boom".into());
    send(&mut host, "b", "second");
    assert_eq!(status_of(&host, "chat-b"), ThreadStatus::Running);
}

#[test]
fn enqueueing_the_same_message_twice_keeps_one_row() {
    let mut host = FakeHost::default();
    send(&mut host, "a", "first");
    chat_enqueued(&mut host, MONO, MAIN, "a", "first", &[]);
    assert_eq!(host.rows.len(), 1);
    assert_eq!(host.writes.len(), 1);
}

#[test]
fn starting_a_turn_unqueues_the_row_and_watches_the_turn() {
    let mut host = FakeHost {
        busy: true,
        ..FakeHost::default()
    };
    let sent = send(&mut host, "a", "hi");
    host.busy = false;
    start(&mut host, &sent, 3);
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Running);
    assert!(!body_of(&host, "chat-a").queued);
    assert!(host.writes.contains(&ChatWrite::Start {
        chat: "chat-a".into()
    }));
    let turn = &host.turns[&SESSION];
    assert_eq!(turn.chat.as_deref(), Some("chat-a"));
    assert_eq!(turn.start_rows, 3);
    assert_eq!(turn.text, "hi");
}

#[test]
fn a_finished_turn_writes_its_reply_once() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 1);
    host.view = Some((
        vec![
            row("user", "hi", true),
            row("assistant", "Hello there", true),
        ],
        false,
        false,
    ));
    main_turn_finished(&mut host, SESSION, true, false);
    assert_eq!(
        finishes(&host),
        vec![&ChatWrite::Finish {
            chat: "chat-a".into(),
            reply: "Hello there".into(),
            status: ThreadStatus::Done
        }]
    );
    assert!(host.rows.is_empty(), "a done row settles");
    assert_eq!(
        body_of(&host, "chat-a").reply.as_deref(),
        Some("Hello there")
    );
    // A second end of the same turn finds no turn and writes nothing.
    main_turn_finished(&mut host, SESSION, true, false);
    assert_eq!(finishes(&host).len(), 1);
    assert_eq!(host.counts["Running"], 0);
}

#[test]
fn internal_messages_make_no_chat_row_and_write_nothing() {
    let mut host = FakeHost::default();
    let internal = message("i", "brief", true);
    chat_enqueued(&mut host, MONO, MAIN, "i", "brief", &[]);
    // The app never calls chat_enqueued for an internal message; a turn for one still runs.
    host.rows.clear();
    host.writes.clear();
    start(&mut host, &internal, 0);
    assert!(host.turns[&SESSION].chat.is_none());
    assert!(host.rows.is_empty() && host.writes.is_empty());
    host.view = Some((vec![row("assistant", "ok", true)], false, false));
    main_turn_finished(&mut host, SESSION, true, false);
    assert!(host.rows.is_empty() && host.writes.is_empty());
    assert!(host.turns.is_empty());
    let mut host = FakeHost::default();
    main_limited(&mut host, MONO, &internal);
    assert!(host.rows.is_empty() && host.writes.is_empty());
}

#[test]
fn a_failed_turn_keeps_its_row_and_retry_releases_the_same_message() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    host.view = Some((vec![row("assistant", "partial", true)], false, false));
    main_turn_finished(&mut host, SESSION, false, false);
    host.running = None;
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Failed);
    assert!(
        host.rows.contains_key("chat-a"),
        "a failed row stays for Retry"
    );
    // The failed message is back in the outbox with its error.
    let mut back = sent.clone();
    back.error = Some("failed".into());
    host.outbox.push(back);

    chat_retry(&mut host, MONO, "chat-a");
    assert_eq!(host.released, vec!["a".to_owned()]);
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Quiet);
    let body = body_of(&host, "chat-a");
    assert!(body.queued && body.reply.is_none());
    assert!(host.writes.contains(&ChatWrite::Requeue {
        chat: "chat-a".into(),
        message: "a".into()
    }));
    assert!(host.sent_again.is_empty());
    assert_eq!(host.flushed, 1);
    assert_eq!(host.counts["Failed"], 0);
}

#[test]
fn retry_of_a_row_whose_message_left_the_outbox_sends_the_text_again_under_a_new_id() {
    let mut host = FakeHost::default();
    let mut sent = message("a", "hi", false);
    sent.attachments = vec!["/tmp/f".into()];
    chat_enqueued(&mut host, MONO, MAIN, "a", "hi", &sent.attachments);
    start(&mut host, &sent, 0);
    main_turn_finished(&mut host, SESSION, false, false);
    host.running = None;
    chat_retry(&mut host, MONO, "chat-a");
    assert_eq!(
        host.sent_again,
        vec![(
            MAIN.to_owned(),
            "fresh1".to_owned(),
            "hi".to_owned(),
            vec!["/tmp/f".to_owned()]
        )]
    );
    assert_eq!(host.aliases["fresh1"], "chat-a");
    assert_eq!(chat_of_message(&host, "fresh1"), "chat-a");
}

#[test]
fn a_row_whose_turn_is_running_cannot_be_retried_or_dismissed() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    host.rows.get_mut("chat-a").unwrap().status = ThreadStatus::Failed;
    chat_retry(&mut host, MONO, "chat-a");
    chat_dismiss(&mut host, MONO, "chat-a");
    assert!(host.released.is_empty() && host.discarded.is_empty());
    assert_eq!(host.flushed, 0);
}

#[test]
fn dismiss_settles_the_row_without_an_answer_and_drops_the_message() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    main_turn_finished(&mut host, SESSION, false, false);
    host.running = None;
    let mut back = sent.clone();
    back.error = Some("failed".into());
    host.outbox.push(back);
    host.aliases.insert("a".into(), "chat-a".into());

    chat_dismiss(&mut host, MONO, "chat-a");
    assert_eq!(host.discarded, vec!["a".to_owned()]);
    assert!(host.outbox.is_empty());
    assert!(!host.aliases.contains_key("a"));
    assert!(host.rows.is_empty());
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Done);
    assert_eq!(body_of(&host, "chat-a").reply.as_deref(), Some(""));
    assert_eq!(
        finishes(&host).last(),
        Some(&&ChatWrite::Finish {
            chat: "chat-a".into(),
            reply: String::new(),
            status: ThreadStatus::Done
        })
    );
    assert_eq!(host.flushed, 1);
    assert_eq!(host.counts["Failed"], 0);
}

#[test]
fn a_requeued_message_keeps_the_row_of_the_first_try() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    main_turn_finished(&mut host, SESSION, false, false);

    main_requeued(&mut host, MONO, "a", "b");
    assert_eq!(chat_of_message(&host, "b"), "chat-a");
    assert_eq!(chat_of_message(&host, "a"), "chat-a");
    assert!(!host.aliases.contains_key("a"));
    assert_eq!(host.pointed, vec![("chat-a".to_owned(), "b".to_owned())]);
    assert_eq!(
        host.writes.last(),
        Some(&ChatWrite::Message {
            chat: "chat-a".into(),
            message: "b".into()
        })
    );
    // Delivering the carrier makes no new row, and its turn answers the first row.
    chat_enqueued(&mut host, MONO, MAIN, "b", "hi", &[]);
    assert_eq!(host.rows.len(), 1);
    host.outbox.clear();
    let carrier = message("b", "hi", false);
    start(&mut host, &carrier, 0);
    assert_eq!(host.turns[&SESSION].chat.as_deref(), Some("chat-a"));
    host.view = Some((vec![row("assistant", "second try", true)], false, false));
    main_turn_finished(&mut host, SESSION, true, false);
    assert_eq!(
        body_of(&host, "chat-a").reply.as_deref(),
        Some("second try")
    );
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Done);
}

#[test]
fn a_turn_whose_row_is_missing_makes_it_from_the_message_text() {
    let mut host = FakeHost::default();
    let carrier = message("c", "lost text", false);
    host.aliases.insert("c".into(), "chat-gone".into());
    start(&mut host, &carrier, 0);
    let row = host
        .rows
        .get("chat-gone")
        .expect("the row is made at the turn start");
    assert_eq!(row.status, ThreadStatus::Running);
    assert_eq!(row.root_excerpt, "lost text");
    assert_eq!(host.counts["Running"], 1);
    assert!(matches!(host.writes[0], ChatWrite::Insert(_)));

    // The row vanished before the answer: the answer still lands in a row made again.
    host.rows.clear();
    host.view = Some((vec![row_text("late answer")], false, false));
    main_turn_finished(&mut host, SESSION, true, false);
    assert_eq!(
        body_of(&host, "chat-gone").reply.as_deref(),
        Some("late answer")
    );
    assert_eq!(finishes(&host).len(), 1);
}

fn row_text(text: &str) -> Row {
    row("assistant", text, true)
}

#[test]
fn a_usage_limit_and_a_question_show_on_the_row() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    host.view = Some((Vec::new(), false, true));
    assert!(main_observe(&mut host, SESSION));
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::NeedsInput);
    // Nothing changed: no update.
    assert!(!main_observe(&mut host, SESSION));
    host.view = Some((Vec::new(), false, false));
    assert!(main_observe(&mut host, SESSION));
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Running);

    let mut other = FakeHost::default();
    let queued = send(&mut other, "b", "hi");
    other.busy = true;
    main_limited(&mut other, MONO, &queued);
    assert_eq!(status_of(&other, "chat-b"), ThreadStatus::Limit);
    assert!(!body_of(&other, "chat-b").queued);
}

#[test]
fn a_stopped_turn_is_not_a_failure_and_a_limited_one_stays_for_retry() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    main_turn_finished(&mut host, SESSION, false, true);
    assert_eq!(status_of(&host, "chat-a"), ThreadStatus::Done);

    let sent = send(&mut host, "b", "again");
    start(&mut host, &sent, 0);
    host.view = Some((Vec::new(), true, false));
    main_turn_finished(&mut host, SESSION, false, false);
    assert_eq!(status_of(&host, "chat-b"), ThreadStatus::Limit);
    assert!(host.rows.contains_key("chat-b"));
}

#[test]
fn the_nudge_comes_once_after_enough_tool_rows_and_never_after_a_thread_opened() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 1);
    let mut rows = vec![row("user", "hi", true)];
    rows.extend((0..5).map(|n| row("tool", &format!("call {n}"), true)));
    host.view = Some((rows.clone(), false, false));
    main_observe(&mut host, SESSION);
    assert_eq!(
        main_nudge(&mut host, SESSION),
        None,
        "five tool rows are not enough"
    );
    rows.push(row("tool", "call 5", true));
    host.view = Some((rows, false, false));
    main_observe(&mut host, SESSION);
    assert_eq!(main_nudge(&mut host, SESSION), Some(NUDGE_TEXT));
    assert_eq!(main_nudge(&mut host, SESSION), None, "the nudge comes once");
    assert_eq!(main_nudge(&mut host, 99), None, "no turn, no nudge");

    let mut quiet = FakeHost::default();
    let sent = send(&mut quiet, "a", "hi");
    start(&mut quiet, &sent, 0);
    thread_opened(&mut quiet, SESSION, "t1");
    quiet.now += 600_000;
    assert_eq!(main_nudge(&mut quiet, SESSION), None);
    assert_eq!(main_turn_thread(&quiet, SESSION).as_deref(), Some("t1"));
}

#[test]
fn a_slow_turn_is_nudged_by_the_clock() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "hi");
    start(&mut host, &sent, 0);
    host.now += 60_000;
    assert_eq!(main_nudge(&mut host, SESSION), Some(NUDGE_TEXT));
}

#[test]
fn work_started_by_the_main_session_reports_to_one_seeded_thread() {
    let mut host = FakeHost::default();
    let sent = send(&mut host, "a", "please deploy");
    start(&mut host, &sent, 0);
    assert_eq!(
        main_launch_thread(&mut host, MONO, SESSION, "Deploy", "run it", false),
        None
    );
    let thread = main_launch_thread(&mut host, MONO, SESSION, "Deploy", "run it", true);
    assert_eq!(thread.as_deref(), Some("thread1"));
    assert_eq!(host.seeded.len(), 1);
    assert!(host.seeded[0].1.contains("please deploy"));
    assert!(host.seeded[0].1.contains("run it"));
    assert_eq!(host.turns[&SESSION].attached.as_deref(), Some("thread1"));
    // A second launch in the same turn reuses the thread.
    let again = main_launch_thread(&mut host, MONO, SESSION, "Other", "more", true);
    assert_eq!(again.as_deref(), Some("thread1"));
    assert_eq!(host.seeded.len(), 1);
}
