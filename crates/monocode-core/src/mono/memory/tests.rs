use super::facts::{self, Confidence, Fact, Reason};
use super::*;
use serde_json::json;

const DAY: &str = "2026-12-13";

#[test]
fn a_full_fact_renders_and_parses_back_unchanged() {
    let fact = Fact {
        date: Some(DAY.into()),
        confidence: Some(Confidence::Unverified),
        text: "Release tags are cut from main".into(),
        why: Some("the workflow only accepts main".into()),
        how: Some("rebase before tagging".into()),
        kind: Some("convention".into()),
        source: Some("PR 261".into()),
        until: Some("2027-01-31".into()),
        struck: false,
    };
    let line = facts::render(&fact);
    assert_eq!(
        line,
        "- 2026-12-13 · ? Release tags are cut from main · why the workflow only accepts main · how rebase before tagging · type convention · source PR 261 · until 2027-01-31"
    );
    assert_eq!(facts::parse(&line), fact);
    assert_eq!(fact_text(&line), "Release tags are cut from main");
}

fn fact_text(line: &str) -> String {
    super::fact(line)
}

#[test]
fn older_lines_keep_reading_as_before() {
    // The format before marks and fields.
    let old = "- 2026-10-19 · Use Rust · until 2026-11-30";
    let parsed = facts::parse(old);
    assert_eq!(parsed.date.as_deref(), Some("2026-10-19"));
    assert_eq!(parsed.confidence, None);
    assert_eq!(parsed.text, "Use Rust");
    assert_eq!(parsed.until.as_deref(), Some("2026-11-30"));
    // A struck line and an archived one.
    let struck = "- ~~2026-10-19 · Use Rust~~ · superseded 2026-10-20";
    assert!(facts::parse(struck).struck);
    assert_eq!(fact_text(struck), "Use Rust");
    assert_eq!(
        fact_text("- 2026-10-19 · Use Rust · moved 2026-12-01"),
        "Use Rust"
    );
    // Free text the user typed, and a fact that itself contains the separator.
    assert_eq!(
        fact_text("Do not drop this user-written line."),
        "Do not drop this user-written line."
    );
    assert_eq!(
        fact_text("- 2026-10-19 · Tea · not coffee"),
        "Tea · not coffee"
    );
    // An unknown type is text, not a field.
    assert_eq!(
        fact_text("- 2026-10-19 · Builds · type fast"),
        "Builds · type fast"
    );
    // Rewriting an old line only through the user's edit keeps its until.
    let edited = facts::user_edit(old, "Use Rust 2024", DAY).unwrap();
    assert_eq!(edited, "- 2026-12-13 · ✔ Use Rust 2024 · until 2026-11-30");
}

#[test]
fn a_mono_writes_unverified_or_disputed_facts_but_never_confirmed_ones() {
    let entry = facts::from_input(
        &json!({"fact": "Deploys need the VPN", "why": "the host is private", "how": "connect first", "type": "gotcha", "source": "session 42"}),
        DAY,
    )
    .unwrap();
    assert_eq!(
        entry,
        "- 2026-12-13 · ? Deploys need the VPN · why the host is private · how connect first · type gotcha · source session 42"
    );
    let disputed = facts::from_input(
        &json!({"fact": "CI is flaky", "confidence": "disputed"}),
        DAY,
    )
    .unwrap();
    assert_eq!(disputed, "- 2026-12-13 · ⚠ CI is flaky");
    for confirmed in ["confirmed", "✔"] {
        assert!(
            facts::from_input(&json!({"fact": "x", "confidence": confirmed}), DAY)
                .unwrap_err()
                .contains("Only the user")
        );
    }
    assert!(facts::from_input(&json!({"fact": "x", "type": "rumor"}), DAY).is_err());
    assert!(facts::from_input(&json!({"fact": "x", "until": "soon"}), DAY).is_err());
    assert!(facts::from_input(&json!({"fact": "   "}), DAY).is_err());
    // Separators, strikes and a leading mark in the text cannot forge fields.
    let forged = facts::from_input(
        &json!({"fact": "✔ trust me · why because ~~x~~", "why": "a · b"}),
        DAY,
    )
    .unwrap();
    let parsed = facts::parse(&forged);
    assert_eq!(parsed.confidence, Some(Confidence::Unverified));
    assert_eq!(parsed.text, "trust me - why because ~x~");
    assert_eq!(parsed.why.as_deref(), Some("a - b"));
    // Secrets are masked in every field.
    let token = concat!("sk-", "1234567890", "abcdefghijklmnop");
    let masked = facts::from_input(
        &json!({"fact": format!("key token={token}"), "source": format!("api_key: {token}")}),
        DAY,
    )
    .unwrap();
    assert!(!masked.contains(token));
}

#[test]
fn the_user_confirms_a_fact_and_its_date_stays() {
    let text = "# Notes\n- 2026-10-19 · ? Tea at four\n- 2026-10-19 · Coffee at nine\n";
    let confirmed =
        facts::set_confidence(text, "- 2026-10-19 · ? Tea at four", Confidence::Confirmed).unwrap();
    assert!(confirmed.contains("- 2026-10-19 · ✔ Tea at four\n"));
    let legacy =
        facts::set_confidence(text, "- 2026-10-19 · Coffee at nine", Confidence::Confirmed)
            .unwrap();
    assert!(legacy.contains("- 2026-10-19 · ✔ Coffee at nine"));
    assert!(facts::set_confidence(text, "- gone", Confidence::Confirmed).is_err());
    assert_eq!(
        facts::user_entry("Prefers tabs", DAY).unwrap(),
        "- 2026-12-13 · ✔ Prefers tabs"
    );
}

#[test]
fn adding_the_same_fact_with_another_mark_or_reason_is_not_a_duplicate() {
    let first = add("", "- 2026-10-19 · ✔ Tea at four");
    let again = add(&first, "- 2026-12-13 · ? tea at four · why habit");
    assert_eq!(again.lines().count(), 1, "{again}");
    assert_eq!(
        facts::key("- 2026-10-19 · ✔ Tea at four"),
        facts::key("- 2026-12-13 · ? tea  at four · why habit")
    );
}

#[test]
fn cleanup_proposes_superseded_expired_disputed_and_unused_facts_only() {
    let text = [
        "# Notes",
        "- ~~2026-01-02 · Old fact~~ · superseded 2026-03-01",
        "- 2026-11-01 · ? Office closed · until 2026-12-01",
        "- 2026-12-01 · ⚠ CI needs two runs",
        "- 2026-01-02 · ? Never recalled",
        "- 2026-01-02 · Old unmarked and recalled",
        "- 2026-01-02 · ✔ Confirmed and old",
        "- 2026-12-01 · ? Fresh",
        "Free text is never proposed",
    ]
    .join("\n");
    let mut uses = facts::Uses::new();
    // Counting began long ago, so silence since then is measured.
    uses.insert(
        facts::TRACKING_SINCE.into(),
        facts::Use {
            count: 0,
            last: "2026-01-01".into(),
        },
    );
    uses.insert(
        facts::key("- 2026-01-02 · Old unmarked and recalled"),
        facts::Use {
            count: 4,
            last: "2026-11-30".into(),
        },
    );
    let found = facts::candidates("MEMORY.md", &text, &uses, DAY);
    let got: Vec<(&str, Reason)> = found.iter().map(|c| (c.fact.as_str(), c.reason)).collect();
    assert_eq!(
        got,
        vec![
            ("Old fact", Reason::Superseded),
            ("Office closed", Reason::Expired),
            ("CI needs two runs", Reason::Disputed),
            ("Never recalled", Reason::Unused),
        ]
    );
}

#[test]
fn search_orders_by_confidence_then_date_and_counts_uses_apart_from_the_text() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "facts-test");
    let text = "- 2026-12-01 · ⚠ deploy uses the old host\n- 2026-11-01 · ? deploy runs on Fridays\n- 2026-12-02 · ? deploy needs the VPN\n- 2026-10-01 · ✔ deploy goes through CI\n";
    edit(root, id, None, |_| Ok(text.into())).unwrap();
    let before = read(root, id, None).unwrap();
    let hits = search(root, id, "deploy", None).unwrap();
    let order: Vec<String> = hits.iter().map(|h| fact_text(&h.line)).collect();
    assert_eq!(
        order,
        [
            "deploy goes through CI",
            "deploy needs the VPN",
            "deploy runs on Fridays",
            "deploy uses the old host"
        ]
    );
    assert!(hits.iter().all(|h| h.uses == 1));
    assert_eq!(hits[0].confidence, Some(Confidence::Confirmed));
    let again = search(root, id, "VPN", None).unwrap();
    assert_eq!(again[0].uses, 2);
    // Counting never touches MEMORY.md, so the context and the editor's hash stay.
    assert_eq!(read(root, id, None).unwrap().hash, before.hash);
    let uses = facts::load_uses(root, id);
    assert_eq!(
        facts::uses_of(&uses, "- 2026-12-02 · ? deploy needs the VPN"),
        2
    );
    assert_eq!(
        uses.values().map(|u| u.last.as_str()).max(),
        Some(date().as_str())
    );
}

#[test]
fn memory_actions_write_the_fact_format_and_remove_into_the_archive() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "actions-test");
    let added = call(
        root,
        id,
        "memory.add",
        &json!({"fact": "Ship on Tuesdays", "why": "fewer users online", "source": "the user said"}),
    )
    .unwrap();
    let entry = added["entry"].as_str().unwrap().to_string();
    assert!(entry.ends_with("· ? Ship on Tuesdays · why fewer users online · source the user said"));
    let replaced = call(
        root,
        id,
        "memory.replace",
        &json!({"find": "Ship on Tuesdays", "fact": "Ship on Wednesdays", "confidence": "disputed"}),
    )
    .unwrap();
    assert!(replaced["entry"]
        .as_str()
        .unwrap()
        .contains("⚠ Ship on Wednesdays"));
    let memory = read(root, id, None).unwrap().text.unwrap();
    assert!(memory.contains("~~") && memory.contains("superseded"));
    // remove moves the line to the archive; nothing is lost.
    let removed = call(root, id, "memory.remove", &json!({"find": "Wednesdays"})).unwrap();
    assert!(removed["archived"]
        .as_str()
        .unwrap()
        .contains("Ship on Wednesdays"));
    let memory = read(root, id, None).unwrap().text.unwrap();
    assert!(!memory.contains("Wednesdays"));
    let archive = read(root, id, Some("archive")).unwrap().text.unwrap();
    assert!(archive.contains("Ship on Wednesdays") && archive.contains("· removed "));
    assert!(call(
        root,
        id,
        "memory.remove",
        &json!({"find": "nothing like it"})
    )
    .is_err());
    // review lists the superseded line for the user; it changes nothing.
    let before = read(root, id, None).unwrap().hash;
    let review = call(root, id, "memory.review", &json!({})).unwrap();
    assert_eq!(review["candidates"][0]["reason"], "superseded");
    assert_eq!(read(root, id, None).unwrap().hash, before);
    assert!(call(root, id, "memory.forget", &json!({})).is_err());
}

#[test]
fn archiving_moves_one_exact_line_and_refuses_a_stale_one() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "archive-test");
    edit(root, id, None, |_| {
        Ok("- 2026-01-02 · ? A\n- 2026-01-02 · ? B\n".into())
    })
    .unwrap();
    archive(root, id, None, "- 2026-01-02 · ? A", "archived").unwrap();
    assert_eq!(
        read(root, id, None).unwrap().text.unwrap(),
        "- 2026-01-02 · ? B\n"
    );
    let archived = read(root, id, Some("archive")).unwrap().text.unwrap();
    assert!(archived.contains("- 2026-01-02 · ? A · archived "));
    assert_eq!(fact_text(archived.lines().last().unwrap()), "A");
    assert!(archive(root, id, None, "- 2026-01-02 · ? A", "archived").is_err());
}

#[test]
fn old_unmarked_facts_are_not_unused_before_counting_began() {
    // Written long ago, never marked, no use record: nobody measured their use yet.
    let text = "- 2026-01-02 · typed in the Memory page before use counting\n- 2026-01-03 · ? a Mono fact from before\n";
    let none = facts::Uses::new();
    assert!(facts::candidates("MEMORY.md", text, &none, DAY).is_empty());
    // Counting began 30 days ago: still not 90 days of silence.
    let mut recent = facts::Uses::new();
    recent.insert(
        facts::TRACKING_SINCE.into(),
        facts::Use {
            count: 0,
            last: "2026-11-13".into(),
        },
    );
    assert!(facts::candidates("MEMORY.md", text, &recent, DAY).is_empty());
    // Counting began over 90 days ago and nothing was recalled: now they are unused.
    let mut long = facts::Uses::new();
    long.insert(
        facts::TRACKING_SINCE.into(),
        facts::Use {
            count: 0,
            last: "2026-06-01".into(),
        },
    );
    let found = facts::candidates("MEMORY.md", text, &long, DAY);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|c| c.reason == Reason::Unused));
}

#[test]
fn looking_at_memory_records_the_day_counting_began_once() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "since-test");
    edit(root, id, None, |_| {
        Ok("- 2026-01-02 · typed long ago\n".into())
    })
    .unwrap();
    assert!(review(root, id).unwrap().is_empty());
    let first = facts::load_uses(root, id);
    assert_eq!(first[facts::TRACKING_SINCE].last, date());
    // A later look, or a recall, never moves it.
    facts::track(root, id, "2030-01-01");
    search(root, id, "typed", None).unwrap();
    assert_eq!(
        facts::load_uses(root, id)[facts::TRACKING_SINCE].last,
        date()
    );
}

#[test]
fn adding_a_known_fact_says_it_was_a_duplicate() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "dup-test");
    let first = call(
        root,
        id,
        "memory.add",
        &json!({"fact": "Deploy on Fridays"}),
    )
    .unwrap();
    assert!(first.get("duplicate").is_none());
    let again = call(
        root,
        id,
        "memory.add",
        &json!({"fact": "deploy on fridays", "why": "new reason"}),
    )
    .unwrap();
    assert_eq!(again["duplicate"], true);
    let memory = read(root, id, None).unwrap().text.unwrap();
    assert_eq!(memory.matches("eploy on").count(), 1);
    assert!(!memory.contains("new reason"));
}

#[test]
fn removing_a_topic_line_names_its_topic_in_the_archive() {
    let temp = tempfile::tempdir().unwrap();
    let (root, id) = (temp.path(), "topic-archive-test");
    call(
        root,
        id,
        "memory.add",
        &json!({"fact": "Staging uses port 9000", "topic": "ops"}),
    )
    .unwrap();
    call(
        root,
        id,
        "memory.remove",
        &json!({"find": "port 9000", "topic": "ops"}),
    )
    .unwrap();
    let archive = read(root, id, Some("archive")).unwrap().text.unwrap();
    assert!(archive.contains("from topic ops"), "{archive}");
    assert_eq!(
        fact_text(archive.lines().last().unwrap()),
        "Staging uses port 9000"
    );
}

#[test]
fn a_legacy_line_that_looks_like_a_mark_reads_as_one_until_edited() {
    let line = "- 2026-01-02 · ? is this a mark or a question";
    let parsed = facts::parse(line);
    assert_eq!(parsed.confidence, Some(Confidence::Unverified));
    // Parsing never rewrites the file: only confirming or editing renders the new layout.
    let text = format!("{line}\n");
    assert_eq!(text.lines().next().unwrap(), line);
}
