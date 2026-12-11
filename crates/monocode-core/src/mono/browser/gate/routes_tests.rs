//! Per-route behavior of the gate (spec 9.2): run locks, pending cards and remembered pages.
use super::*;
use crate::mono::browser::copy::{ActionDesc, CardFacts};
use crate::mono::browser::risk::Category;
use crate::mono::browser::trust::approval::{ApprovalQueue, Outcome, Request};

/// An upstream that never answers: these tests do not forward anything.
struct Silent;
impl Upstream for Silent {
    fn post(
        &self,
        _: &str,
        _: Option<&str>,
        _: &Value,
    ) -> Result<(Option<Value>, Option<String>), String> {
        Err("not used".into())
    }
}

fn gate() -> Arc<Gate> {
    let gate = Gate::start_with_timeout(
        Arc::new(Silent),
        Policy::ardia(BrowserLevel::Act, Vec::new()),
        "http://127.0.0.1:41000/mcp",
        Duration::from_secs(5),
    )
    .unwrap();
    // A call that cannot take its turn is refused at once instead of waiting.
    gate.set_run_wait(Duration::ZERO);
    gate
}

fn reply_text(reply: &Value) -> &str {
    reply["content"][0]["text"].as_str().unwrap_or("")
}

/// Holds the run lock of `route` on a thread until `release` is sent.
fn hold(gate: &Arc<Gate>, route: &str) -> (std::thread::JoinHandle<()>, mpsc::Sender<()>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (gate, route) = (gate.clone(), route.to_owned());
    let handle = std::thread::spawn(move || {
        gate.inner
            .take_turn(&route, || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            })
            .unwrap();
    });
    entered_rx.recv().unwrap();
    (handle, release_tx)
}

#[test]
fn two_routes_hold_their_run_locks_at_once() {
    let gate = gate();
    let (one, two) = (gate.route_for(Some(1)), gate.route_for(Some(2)));
    let (first, release_first) = hold(&gate, &one);
    // The second route takes its turn while the first still holds its own.
    let second = gate.inner.take_turn(&two, || {
        assert!(gate.inner.run_lock(&one).try_lock().is_err());
        assert!(gate.inner.run_lock(&two).try_lock().is_err());
        "ran"
    });
    assert_eq!(second.unwrap(), "ran");
    release_first.send(()).unwrap();
    first.join().unwrap();
}

#[test]
fn a_second_call_on_the_same_route_waits_for_the_first() {
    let gate = gate();
    let route = gate.route_for(Some(1));
    let (first, release) = hold(&gate, &route);
    let refused = gate.inner.take_turn(&route, || ()).unwrap_err();
    assert_eq!(reply_text(&refused), BROWSER_BUSY);
    release.send(()).unwrap();
    first.join().unwrap();
    assert!(gate.inner.take_turn(&route, || ()).is_ok());
}

fn card_request(session: i64) -> Request {
    Request {
        mono_id: "mono-gate".into(),
        session_id: session,
        tool: "browser_click".into(),
        tab: None,
        facts: CardFacts::new(
            "Mira",
            "shop.example",
            ActionDesc::Click {
                label: "Delete".into(),
            },
            vec![Category::Destructive],
        ),
        screenshot: None,
        offer_conversation: false,
        offer_session: None,
    }
}

#[test]
fn card_pending_is_returned_only_for_the_session_with_the_card() {
    let gate = gate();
    let queue = ApprovalQueue::new("mono-gate");
    gate.set_approvals(queue.clone());
    let (changed_tx, changed_rx) = mpsc::channel();
    let _listener = queue.subscribe(move || {
        let _ = changed_tx.send(());
    });
    let (one, two) = (gate.route_for(Some(1)), gate.route_for(Some(2)));

    // Session 1 has a card open.
    let asking = {
        let queue = queue.clone();
        std::thread::spawn(move || {
            queue
                .ask(
                    card_request(1),
                    Duration::from_secs(60),
                    Duration::from_millis(50),
                    || {},
                )
                .1
        })
    };
    changed_rx.recv().unwrap();
    assert!(queue.has_pending_for(1));
    assert!(!queue.has_pending_for(2));

    let (first, release_first) = hold(&gate, &one);
    let (second, release_second) = hold(&gate, &two);
    let own = gate.inner.take_turn(&one, || ()).unwrap_err();
    assert_eq!(reply_text(&own), CARD_PENDING);
    let other = gate.inner.take_turn(&two, || ()).unwrap_err();
    assert_eq!(reply_text(&other), BROWSER_BUSY);

    release_first.send(()).unwrap();
    release_second.send(()).unwrap();
    first.join().unwrap();
    second.join().unwrap();
    queue.withdraw_all();
    assert_eq!(asking.join().unwrap(), Outcome::Withdrawn);
}

#[test]
fn the_remembered_page_is_kept_per_route() {
    let gate = gate();
    let (one, two) = (gate.route_for(Some(1)), gate.route_for(Some(2)));
    assert_eq!(gate.inner.page_of(&one), "");
    gate.inner.set_page(&one, "https://one.example/a".into());
    gate.inner.set_page(&two, "https://two.example/b".into());
    assert_eq!(gate.inner.page_of(&one), "https://one.example/a");
    assert_eq!(gate.inner.page_of(&two), "https://two.example/b");
    gate.inner.set_page(&one, "https://one.example/c".into());
    assert_eq!(gate.inner.page_of(&one), "https://one.example/c");
    assert_eq!(gate.inner.page_of(&two), "https://two.example/b");
}
