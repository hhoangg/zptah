use super::*;
use crate::mono::browser::copy::{ActionDesc, CardFacts};
use crate::mono::browser::trust::approval::{queue_for, Outcome, Request};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(1);

/// Opens one card of a fresh Mono on a thread and waits until it is listed. Returns the Mono id,
/// the card id and the thread that ends with the card's outcome.
fn open_card(categories: Vec<Category>) -> (String, String, std::thread::JoinHandle<Outcome>) {
    open_facts(facts(categories, ""))
}

fn facts(categories: Vec<Category>, url: &str) -> CardFacts {
    let mut facts = CardFacts::new("Mira", "example.com", ActionDesc::Other, categories);
    facts.url = url.into();
    facts
}

fn open_facts(facts: CardFacts) -> (String, String, std::thread::JoinHandle<Outcome>) {
    let mono = format!("mono-remote-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let queue = queue_for(&mono);
    let sub = queue.subscribe(|| {});
    let offer = !facts.categories.iter().any(|c| money(*c));
    let request = Request {
        mono_id: mono.clone(),
        session_id: 1,
        tool: "browser_click".into(),
        tab: None,
        facts,
        screenshot: None,
        offer_conversation: offer,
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
    assert_eq!(card["risk"], "high");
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
        let reason = card["readOnlyReason"].as_str().unwrap();
        assert!(reason.contains("only on the computer"), "{reason}");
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

const BANK: &str = "https://vietcombank.com.vn/transfer";
const SHOP: &str = "https://shop.example/notes";

#[test]
fn a_card_on_a_banking_or_payment_site_is_allowed_only_on_the_computer_whatever_its_category() {
    let mut cards: Vec<CardFacts> = [
        Category::Unclear,
        Category::BlindPointer,
        Category::Destructive,
        Category::SendUnnamed,
        Category::SoulRule,
        Category::Upload,
    ]
    .into_iter()
    .map(|c| facts(vec![c], BANK))
    .collect();
    // Taking over a tab of the user has no category.
    cards.push(facts(Vec::new(), "https://www.paypal.com/home"));
    // A flow that starts elsewhere and reaches the bank later, and one the card only names.
    let mut later = facts(vec![Category::Unclear], SHOP);
    later.touched_urls = vec![SHOP.into(), BANK.into()];
    cards.push(later);
    let mut named = facts(vec![Category::Unclear], SHOP);
    named.site_kind = site_category(BANK);
    assert!(named.site_kind.is_some());
    cards.push(named);
    for card in cards {
        let what = format!("{:?} {}", card.categories, card.url);
        let (mono, id, handle) = open_facts(card);
        let listed = &cards_json(&mono, Lang::En, true)["cards"][0];
        assert_eq!(listed["answerable"], false, "{what}");
        assert_eq!(listed["readOnlyReason"], SITE_ON_THE_COMPUTER, "{what}");
        assert_eq!(listed["risk"], "payment", "{what}");
        for allow in ["allowOnce", "allowConversation"] {
            assert_eq!(
                answer(&mono, &id, allow),
                Err(Refused::OnTheComputer),
                "{what}"
            );
        }
        // The refused answer left the card waiting; a deny is still taken.
        assert_eq!(queue_for(&mono).pending().len(), 1, "{what}");
        assert_eq!(answer(&mono, &id, "deny"), Ok(()), "{what}");
        assert_eq!(handle.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
    }
}

#[test]
fn what_the_gate_counts_as_a_sensitive_site_is_never_allowed_from_a_device() {
    // No address on the card says so: only the gate's own flags do.
    let mut judged = facts(vec![Category::Destructive], SHOP);
    assert_eq!(computer_only(&judged), None);
    judged.sensitive_site = true;
    assert_eq!(computer_only(&judged), Some(SITE_ON_THE_COMPUTER));
    judged.destination_unknown = true;
    assert_eq!(computer_only(&judged), Some(UNREAD_ON_THE_COMPUTER));
    let (mono, id, handle) = open_facts(judged);
    for allow in ["allowOnce", "allowConversation"] {
        assert_eq!(answer(&mono, &id, allow), Err(Refused::OnTheComputer));
    }
    assert_eq!(answer(&mono, &id, "deny"), Ok(()));
    assert_eq!(handle.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
}

#[test]
fn a_step_that_could_not_be_read_on_a_checkout_page_is_allowed_only_on_the_computer() {
    let checkout = "https://shop.example/checkout";
    for c in [Category::Unclear, Category::BlindPointer] {
        assert_eq!(
            computer_only(&facts(vec![c], checkout)),
            Some(ON_THE_COMPUTER)
        );
        assert_eq!(computer_only(&facts(vec![c], SHOP)), None, "{c:?}");
    }
    // A step whose meaning is known and is not a payment stays answerable there.
    let known = facts(vec![Category::Destructive], checkout);
    assert_eq!(computer_only(&known), None);
}

#[test]
fn the_computer_still_allows_a_card_a_device_can_not() {
    let (mono, id, handle) = open_facts(facts(vec![Category::Unclear], BANK));
    assert_eq!(answer(&mono, &id, "allowOnce"), Err(Refused::OnTheComputer));
    assert!(queue_for(&mono).answer(&id, UserAnswer::AllowOnce));
    assert_eq!(
        handle.join().unwrap(),
        Outcome::Answered(UserAnswer::AllowOnce)
    );
}
