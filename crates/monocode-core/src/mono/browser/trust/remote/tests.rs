use super::*;
use crate::mono::browser::copy::{ActionDesc, CardFacts};
use crate::mono::browser::trust::approval::{queue_for, Outcome, Request};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(1);

/// Opens one card of a fresh Mono on a thread and waits until it is listed. Returns the Mono id,
/// the card id and the thread that ends with the card's outcome.
fn open_card(categories: Vec<Category>) -> (String, String, std::thread::JoinHandle<Outcome>) {
    let mono = format!("mono-remote-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let queue = queue_for(&mono);
    let sub = queue.subscribe(|| {});
    let offer = !categories.iter().any(|c| money(*c));
    let request = Request {
        mono_id: mono.clone(),
        session_id: 1,
        tool: "browser_click".into(),
        tab: None,
        facts: CardFacts::new("Mira", "example.com", ActionDesc::Other, categories),
        screenshot: None,
        offer_conversation: offer,
        offer_session: None,
    };
    let asker = queue.clone();
    let handle = std::thread::spawn(move || {
        let _sub = sub;
        asker
            .ask(
                request,
                Duration::from_secs(20),
                Duration::from_millis(20),
                || {},
            )
            .1
    });
    let started = Instant::now();
    let id = loop {
        if let Some(card) = queue.pending().first() {
            break card.id.clone();
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no card opened"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    (mono, id, handle)
}

#[test]
fn a_device_lists_the_open_card_and_answers_it_with_the_cards_own_choices() {
    let (mono, id, handle) = open_card(vec![Category::SendUnnamed]);
    let listed = cards_json(&mono, Lang::En, true);
    assert_eq!(listed["remoteApprovals"], true);
    let card = &listed["cards"][0];
    assert_eq!(card["id"], id.as_str());
    assert_eq!(card["answerable"], true);
    assert!(card["readOnlyReason"].is_null());
    assert!(card["allowConversation"].is_string(), "{card}");
    assert!(!card["headline"].as_str().unwrap().is_empty());
    // Another Mono's list never shows it.
    assert_eq!(
        cards_json("mono-remote-other", Lang::En, true)["cards"],
        json!([])
    );

    assert_eq!(answer(&mono, &id, "maybe"), Err(Refused::BadDecision));
    assert_eq!(
        answer("mono-remote-other", &id, "allowOnce"),
        Err(Refused::NotFound)
    );
    assert_eq!(answer(&mono, &id, "allowConversation"), Ok(()));
    assert_eq!(
        handle.join().unwrap(),
        Outcome::Answered(UserAnswer::AllowConversation)
    );
    // Answered once: a second answer finds nothing.
    assert_eq!(answer(&mono, &id, "deny"), Err(Refused::NotFound));
    assert_eq!(cards_json(&mono, Lang::En, true)["cards"], json!([]));
}

#[test]
fn a_payment_card_is_read_only_on_a_device_but_can_be_denied() {
    for category in [
        Category::Payment,
        Category::CredentialEntry,
        Category::SensitiveSite,
    ] {
        let (mono, id, handle) = open_card(vec![category, Category::SendUnnamed]);
        let card = &cards_json(&mono, Lang::En, true)["cards"][0];
        assert_eq!(card["answerable"], false, "{category:?}");
        assert_eq!(card["readOnlyReason"], ON_THE_COMPUTER);
        for allow in ["allowOnce", "allowConversation"] {
            assert_eq!(answer(&mono, &id, allow), Err(Refused::OnTheComputer));
        }
        // Still open: the computer can answer it.
        assert_eq!(queue_for(&mono).pending().len(), 1);
        assert_eq!(answer(&mono, &id, "deny"), Ok(()));
        assert_eq!(handle.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
    }
}

#[test]
fn the_list_says_when_the_desktop_keeps_remote_approvals_off() {
    let listed = cards_json("mono-remote-empty", Lang::En, false);
    assert_eq!(listed, json!({"cards": [], "remoteApprovals": false}));
    // Naming a Mono with no queue creates none.
    assert!(existing_queue("mono-remote-empty").is_none());
}
