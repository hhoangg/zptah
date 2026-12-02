use super::*;
use monocode_core::mobile::policy::{DeviceKind, Permission};
use monocode_core::mono::browser::copy::{ActionDesc, CardFacts};
use monocode_core::mono::browser::risk::Category;
use monocode_core::mono::browser::trust::approval::{Outcome, Request, UserAnswer, queue_for};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(1);

fn device(permission: Permission, monos: Option<Vec<String>>) -> DeviceContext {
    DeviceContext {
        id: "web".into(),
        kind: DeviceKind::Web,
        permission,
        projects: None,
        monos,
    }
}

/// Opens one card of a fresh Mono on a thread; returns the Mono, the card and the asker.
fn open_card(categories: Vec<Category>) -> (String, String, std::thread::JoinHandle<Outcome>) {
    let mono = format!("mono-web-card-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let queue = queue_for(&mono);
    let sub = queue.subscribe(|| {});
    let request = Request {
        mono_id: mono.clone(),
        session_id: 1,
        tool: "browser_click".into(),
        tab: None,
        facts: CardFacts::new("Mira", "example.com", ActionDesc::Other, categories),
        screenshot: None,
        offer_conversation: true,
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

fn answer(mono: &str, id: &str, decision: &str) -> Value {
    json!({"monoId": mono, "approvalId": id, "decision": decision})
}

#[test]
fn a_control_device_lists_and_answers_a_browser_card_when_remote_approvals_are_on() {
    let (mono, id, handle) = open_card(vec![Category::PostPublic]);
    let control = device(Permission::Control, None);
    let listed = dispatch_with(
        &control,
        "mono.browserApprovals",
        &json!({"monoId": mono}),
        true,
    )
    .unwrap();
    assert_eq!(listed["remoteApprovals"], true);
    assert_eq!(listed["cards"][0]["id"], id.as_str());
    assert_eq!(listed["cards"][0]["answerable"], true);

    // Off on the desktop: the list says so, and an answer is refused.
    let off = dispatch_with(
        &control,
        "mono.browserApprovals",
        &json!({"monoId": mono}),
        false,
    )
    .unwrap();
    assert_eq!(off["remoteApprovals"], false);
    assert_eq!(
        dispatch_with(
            &control,
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "allowOnce"),
            false
        ),
        Err(policy::Code::Disabled.failure())
    );
    // A Read device and a device without this Mono can not answer.
    assert_eq!(
        dispatch_with(
            &device(Permission::Read, None),
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "allowOnce"),
            true
        ),
        Err(policy::Code::ReadOnly.failure())
    );
    let narrowed = device(Permission::Control, Some(vec!["someone-else".into()]));
    for method in ["mono.browserApprovals", "mono.answerBrowserApproval"] {
        assert_eq!(
            dispatch_with(&narrowed, method, &answer(&mono, &id, "allowOnce"), true),
            Err(policy::Code::NotSelected.failure()),
            "{method}"
        );
    }

    assert_eq!(
        dispatch_with(
            &control,
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "allowOnce"),
            true
        ),
        Ok(json!({"ok": true}))
    );
    assert_eq!(
        handle.join().unwrap(),
        Outcome::Answered(UserAnswer::AllowOnce)
    );
    assert_eq!(
        dispatch_with(
            &control,
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "deny"),
            true
        ),
        Err(policy::Code::NotFound.failure())
    );
}

#[test]
fn a_payment_card_is_answered_only_on_the_computer() {
    let (mono, id, handle) = open_card(vec![Category::Payment]);
    let control = device(Permission::Control, None);
    let listed = dispatch_with(
        &control,
        "mono.browserApprovals",
        &json!({"monoId": mono}),
        true,
    )
    .unwrap();
    assert_eq!(listed["cards"][0]["answerable"], false);
    assert!(listed["cards"][0]["readOnlyReason"].is_string());
    assert_eq!(
        dispatch_with(
            &control,
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "allowOnce"),
            true
        ),
        Err(policy::Code::Forbidden.failure())
    );
    // Still waiting for the computer; a deny is always taken.
    assert_eq!(queue_for(&mono).pending().len(), 1);
    assert_eq!(
        dispatch_with(
            &control,
            "mono.answerBrowserApproval",
            &answer(&mono, &id, "deny"),
            true
        ),
        Ok(json!({"ok": true}))
    );
    assert_eq!(handle.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
}
