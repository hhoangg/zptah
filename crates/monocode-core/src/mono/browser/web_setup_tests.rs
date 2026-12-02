use super::*;

fn known() -> Vec<KnownProfile> {
    vec![KnownProfile {
        id: "p-mono".into(),
        name: "Mono profile".into(),
    }]
}

fn on() -> MonoBrowser {
    MonoBrowser {
        enabled: true,
        ardia_profile: "p-mono".into(),
        ardia_profile_name: "Mono profile".into(),
        blocked_origins: vec!["https://bank.example".into()],
        allowed_origins: vec!["https://a.example".into(), "https://b.example".into()],
        trust: BrowserLevel::FullAuto,
    }
}

const NOTHING: Grant = Grant {
    setup_allowed: false,
    ticket: false,
};
const TOGGLE_ONLY: Grant = Grant {
    setup_allowed: true,
    ticket: false,
};
const TICKET_ONLY: Grant = Grant {
    setup_allowed: false,
    ticket: true,
};
const BOTH: Grant = Grant {
    setup_allowed: true,
    ticket: true,
};

fn change(params: Value) -> Change {
    parse(&params).unwrap()
}

#[test]
fn raising_needs_the_toggle_and_a_ticket() {
    let off = MonoBrowser::default();
    let raises = [
        json!({"monoId": "m", "enabled": true}),
        json!({"monoId": "m", "profileId": "p-mono"}),
        json!({"monoId": "m", "trust": "act"}),
    ];
    let before = MonoBrowser {
        trust: BrowserLevel::ReadOnly,
        ..off.clone()
    };
    for params in raises {
        let c = change(params.clone());
        assert_eq!(
            apply(&before, &c, &known(), NOTHING),
            Err(Refusal::SetupOff),
            "{params}"
        );
        assert_eq!(
            apply(&before, &c, &known(), TICKET_ONLY),
            Err(Refusal::SetupOff),
            "{params}"
        );
        assert_eq!(
            apply(&before, &c, &known(), TOGGLE_ONLY),
            Err(Refusal::TicketRequired),
            "{params}"
        );
        assert!(apply(&before, &c, &known(), BOTH).is_ok(), "{params}");
    }
    // Removing a blocked origin, adding an allowed one or emptying the allowed list raise too.
    let current = MonoBrowser {
        trust: BrowserLevel::Act,
        ..on()
    };
    for params in [
        json!({"removeBlocked": ["https://bank.example"]}),
        json!({"addAllowed": ["c.example"]}),
        json!({"removeAllowed": ["https://a.example", "https://b.example"]}),
    ] {
        let c = change(params.clone());
        assert_eq!(
            apply(&current, &c, &known(), TOGGLE_ONLY),
            Err(Refusal::TicketRequired),
            "{params}"
        );
        assert!(apply(&current, &c, &known(), BOTH).is_ok(), "{params}");
    }
}

#[test]
fn lowering_is_always_allowed() {
    let before = on();
    for params in [
        json!({"enabled": false}),
        json!({"trust": "act"}),
        json!({"trust": "read-only"}),
        json!({"addBlocked": ["evil.example"]}),
        json!({"removeAllowed": ["https://a.example"]}),
        json!({"enabled": false, "trust": "read-only", "addBlocked": ["https://x.example"]}),
    ] {
        let after = apply(&before, &change(params.clone()), &[], NOTHING)
            .unwrap_or_else(|e| panic!("{params}: {e:?}"));
        assert!(!raised(&before, &after), "{params}");
    }
    let after = apply(&before, &change(json!({"enabled": false})), &[], NOTHING).unwrap();
    assert!(!after.enabled);
    let after = apply(
        &before,
        &change(json!({"addBlocked": ["evil.example"]})),
        &[],
        NOTHING,
    )
    .unwrap();
    assert!(after
        .blocked_origins
        .contains(&"https://evil.example".to_owned()));
}

#[test]
fn full_auto_needs_a_ticket_and_the_confirmed_warning() {
    let before = MonoBrowser {
        trust: BrowserLevel::Act,
        ..on()
    };
    let unconfirmed = change(json!({"trust": "full-auto"}));
    assert_eq!(
        apply(&before, &unconfirmed, &known(), TOGGLE_ONLY),
        Err(Refusal::TicketRequired)
    );
    assert_eq!(
        apply(&before, &unconfirmed, &known(), BOTH),
        Err(Refusal::FullAutoUnconfirmed)
    );
    let confirmed = change(json!({"trust": "full-auto", "confirmFullAuto": true}));
    assert_eq!(
        apply(&before, &confirmed, &known(), BOTH).unwrap().trust,
        BrowserLevel::FullAuto
    );
}

#[test]
fn the_profile_must_be_one_the_desktop_knows_and_never_a_path() {
    let before = MonoBrowser::default();
    for id in ["/Users/me/Library/Ardia", "../x", "C:\\p", ""] {
        assert_eq!(
            parse(&json!({"profileId": id})),
            Err(Refusal::UnknownProfile),
            "{id}"
        );
    }
    let c = change(json!({"enabled": true, "profileId": "p-other"}));
    assert_eq!(
        apply(&before, &c, &known(), BOTH),
        Err(Refusal::UnknownProfile)
    );
    let c = change(json!({"enabled": true, "profileId": "p-mono"}));
    let after = apply(&before, &c, &known(), BOTH).unwrap();
    assert_eq!(
        after.ardia_profile_name, "Mono profile",
        "the name comes from the desktop"
    );
    assert!(after.active());
}

#[test]
fn unknown_keys_and_bad_values_are_refused() {
    for params in [
        json!({"ardiaProfile": "p-mono"}),
        json!({"secret": "x"}),
        json!({"enabled": "yes"}),
        json!({"trust": "god-mode"}),
        json!({"addAllowed": ["*.example.com"]}),
        json!({"addAllowed": "a.example"}),
        json!({"addBlocked": vec!["a.example"; 17]}),
        json!([]),
    ] {
        assert!(
            matches!(
                parse(&params),
                Err(Refusal::Invalid(_)) | Err(Refusal::UnknownProfile)
            ),
            "{params}"
        );
    }
    // The host's own key is read by the host; a device's copy is removed before this runs.
    assert!(parse(&json!({"ticketVerified": true})).is_ok());
}

#[test]
fn the_view_and_the_description_carry_no_path_or_secret() {
    let setting = on();
    let view = view(&setting).to_string();
    assert!(view.contains("p-mono") && view.contains("full-auto"));
    assert!(!view.contains("Library"));
    let after = MonoBrowser {
        enabled: false,
        trust: BrowserLevel::Act,
        ..setting.clone()
    };
    assert_eq!(describe(&setting, &after), "off, level Act for me");
    assert_eq!(describe(&setting, &setting), "no change");
}

#[test]
fn refusals_map_to_stable_codes() {
    use crate::mobile::policy::Code;
    assert_eq!(Refusal::SetupOff.code(), Some(Code::Disabled));
    assert_eq!(Refusal::TicketRequired.code(), Some(Code::FreshRequired));
    assert_eq!(Refusal::FullAutoUnconfirmed.code(), Some(Code::Forbidden));
    assert_eq!(Refusal::UnknownProfile.code(), Some(Code::NotFound));
    assert_eq!(Refusal::Invalid("x").code(), None);
}
