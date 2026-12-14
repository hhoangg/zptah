use super::*;
use serde_json::json;

#[test]
fn queries_keep_identifiers_and_phrases_and_drop_short_words() {
    let q = parse(r#"  Fix the CI for PR #239, deploy* "Release notes" ab ci deploy  "#);
    assert_eq!(
        q.terms,
        ["fix", "the", "for", "#239", "deploy", "release notes"]
    );
    assert_eq!(q.dropped, ["ci", "pr", "ab"]);
}

#[test]
fn queries_fold_case_and_cap_terms() {
    let q = parse("Cập NHẬT Đơn hàng src/main.rs a.b_c");
    assert_eq!(
        q.terms,
        ["cập", "nhật", "đơn", "hàng", "src/main.rs", "a.b_c"]
    );
    let many = (0..20)
        .map(|n| format!("word{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(parse(&many).terms.len(), MAX_TERMS);
}

#[test]
fn expressions_quote_every_term() {
    let terms = vec!["deploy".to_string(), "say \"hi\"".to_string()];
    assert_eq!(and_expression(&terms), r#""deploy" AND "say ""hi""""#);
    assert_eq!(or_expression(&terms), r#""deploy" OR "say ""hi""""#);
}

#[test]
fn snippets_center_on_the_match_keep_case_and_mask_secrets() {
    let text = format!(
        "{} We moved the Deployment to Fly.io token={} {}",
        "x ".repeat(200),
        concat!("gh", "p_", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        "y ".repeat(200)
    );
    let s = snippet(&text, &["deploy".into()]);
    assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
    assert!(s.contains("Deployment to Fly.io"), "{s}");
    assert!(!s.contains("aaaaaaaaaaaaaaaa"), "{s}");
    assert!(
        s.chars().count() <= SNIPPET_SIDE * 3 + 40,
        "{}",
        s.chars().count()
    );
    // Multi-byte text before the match keeps the window on characters.
    let vi = format!("{}Đã cập nhật đơn hàng #12", "ể".repeat(300));
    assert!(snippet(&vi, &["đơn hàng".into()]).contains("đơn hàng #12"));
    // No match: the start of the text.
    assert!(snippet("short text", &["zzz".into()]).starts_with("short text"));
}

#[test]
fn a_window_edge_never_splits_a_secret() {
    let key = format!(
        "-----BEGIN {} KEY-----\n{}\n-----END {} KEY-----",
        "PRIVATE",
        "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7".repeat(3),
        "PRIVATE"
    );
    let token = concat!("gh", "p_", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    // The match sits far enough after each secret that the window starts inside it.
    let after = format!("{} the deploy finished", "z ".repeat(40));
    for secret in [
        key,
        format!("DB_PASSWORD=hunter2hunter2 token={token}"),
        token.to_string(),
    ] {
        let pad = "w ".repeat(60);
        let s = snippet(&format!("{pad}{secret} {after}"), &["deploy".into()]);
        assert!(!s.contains("MIIEvQ"), "{s}");
        assert!(!s.contains("hunter2"), "{s}");
        assert!(!s.contains("bbbbbbbbbbbb"), "{s}");
    }
}

#[test]
fn title_tags_count_words_across_titles() {
    let tags = title_tags(
        [
            "Fix deploy script",
            "Deploy to staging",
            "Review PR 239",
            "deploy staging again",
            "Untitled",
        ],
        5,
    );
    assert_eq!(tags[0], ("deploy".to_string(), 3));
    assert!(tags.contains(&("staging".to_string(), 2)));
    // Words seen once are not tags.
    assert!(!tags.iter().any(|(t, _)| t == "review"));
}

#[test]
fn the_scope_keeps_own_sessions_and_project_sessions_but_not_hidden_ones() {
    let scope = Scope {
        projects: vec!["/work/app".into()],
        own: [1].into_iter().collect(),
        hidden: [1, 2].into_iter().collect(),
    };
    // Its own chat, though hidden and outside the projects.
    assert!(scope.allows(1, "/home/me"));
    // Another Mono's chat in the same project.
    assert!(!scope.allows(2, "/work/app"));
    assert!(scope.allows(3, "/work/app"));
    assert!(scope.allows(3, "/work/app/sub"));
    assert!(!scope.allows(3, "/work/application"));
    assert!(!scope.allows(4, "/work/other"));
}

#[test]
fn requests_are_checked() {
    let projects = vec!["/work/app".to_string()];
    let ok = request(
        &json!({"query": "deploy", "limit": 3, "since": "2026-01-02", "project": "/work/app"}),
        &projects,
    )
    .unwrap();
    assert_eq!(
        ok,
        Request {
            query: "deploy".into(),
            since: Some("2026-01-02".into()),
            project: Some("/work/app".into()),
            limit: 3
        }
    );
    assert_eq!(
        request(&json!({"query": "x y z"}), &projects)
            .unwrap()
            .limit,
        DEFAULT_LIMIT
    );
    for bad in [
        json!({}),
        json!({"query": ""}),
        json!({"query": 7}),
        json!({"query": "deploy", "limit": 0}),
        json!({"query": "deploy", "limit": 21}),
        json!({"query": "deploy", "since": "yesterday"}),
        json!({"query": "deploy", "project": "/work/other"}),
        json!({"query": "deploy", "kinds": ["user"]}),
        json!({"query": "q".repeat(MAX_QUERY + 1)}),
    ] {
        assert!(request(&bad, &projects).is_err(), "{bad}");
    }
}
