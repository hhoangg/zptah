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
        site: Default::default(),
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

#[test]
fn a_first_allowed_site_narrows_an_open_list_and_needs_no_ticket() {
    let open = MonoBrowser {
        allowed_origins: Vec::new(),
        ..on()
    };
    let after = apply(
        &open,
        &change(json!({"addAllowed": ["a.example"]})),
        &[],
        NOTHING,
    )
    .unwrap();
    assert_eq!(after.allowed_origins, vec!["https://a.example".to_owned()]);
    assert!(!raised(&open, &after));
    // Once the list restricts, a second site widens it.
    assert_eq!(
        apply(
            &after,
            &change(json!({"addAllowed": ["b.example"]})),
            &[],
            TOGGLE_ONLY
        ),
        Err(Refusal::TicketRequired)
    );
}

#[test]
fn combining_fields_cannot_hide_a_raise() {
    // Emptying the allowed list in the same call as a lowering is still a raise, and so is
    // swapping one allowed site for another or unblocking while blocking something else.
    let before = MonoBrowser {
        trust: BrowserLevel::Act,
        ..on()
    };
    for params in [
        json!({"enabled": false, "removeAllowed": ["https://a.example", "https://b.example"]}),
        json!({"removeAllowed": ["https://a.example"], "addAllowed": ["c.example"]}),
        json!({"addBlocked": ["x.example"], "removeBlocked": ["https://bank.example"]}),
        json!({"trust": "read-only", "profileId": "p-mono", "removeBlocked": ["bank.example"]}),
    ] {
        assert_eq!(
            apply(&before, &change(params.clone()), &known(), TOGGLE_ONLY),
            Err(Refusal::TicketRequired),
            "{params}"
        );
    }
}

#[test]
fn an_entry_stored_in_an_older_form_is_not_a_removal() {
    // `normalize` rewrites it; that alone must not need a ticket.
    let before = MonoBrowser {
        blocked_origins: vec!["Bank.Example".into()],
        trust: BrowserLevel::Act,
        ..on()
    };
    let after = apply(
        &before,
        &change(json!({"addBlocked": ["evil.example"]})),
        &[],
        NOTHING,
    )
    .unwrap();
    assert!(!raised(&before, &after));
    assert!(after
        .blocked_origins
        .contains(&"https://bank.example".to_owned()));
}

#[test]
fn a_list_cannot_grow_past_its_cap_but_a_long_one_can_shrink() {
    let many: Vec<String> = (0..MAX_LIST)
        .map(|n| format!("https://s{n}.example"))
        .collect();
    let full = MonoBrowser {
        blocked_origins: many.clone(),
        ..on()
    };
    assert_eq!(
        apply(
            &full,
            &change(json!({"addBlocked": ["extra.example"]})),
            &[],
            NOTHING
        ),
        Err(Refusal::Invalid("Too many sites in the list"))
    );
    assert!(apply(
        &full,
        &change(json!({"addBlocked": ["https://s1.example"]})),
        &[],
        NOTHING
    )
    .is_ok());
}

#[test]
fn origins_are_checked_for_count_length_scheme_and_wildcards() {
    let too_many: Vec<String> = (0..=MAX_ORIGINS).map(|n| format!("s{n}.example")).collect();
    for params in [
        json!({"addBlocked": too_many}),
        json!({"addBlocked": ["https://*.example.com"]}),
        json!({"addAllowed": ["ftp://example.com"]}),
        json!({"addAllowed": ["javascript:alert(1)"]}),
        json!({"addBlocked": [format!("https://{}.example", "a".repeat(600))]}),
        json!({"addBlocked": [5]}),
        json!({"addBlocked": "https://a.example"}),
    ] {
        assert!(parse(&params).is_err(), "{params}");
    }
    // A path, a query and credentials are dropped: only the origin is kept.
    let c = parse(&json!({"addBlocked": ["https://user:pw@a.example/x?y=1#z"]})).unwrap();
    assert_eq!(c.add_blocked, vec!["https://a.example".to_owned()]);
}
