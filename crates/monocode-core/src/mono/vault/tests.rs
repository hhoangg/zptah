use super::*;

const FAKE: &str = "fake-vault-value-123";

fn vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::at(dir.path().join("store.db"));
    (dir, vault)
}

fn entry(name: &str, value: &str) -> NewEntry {
    NewEntry {
        name: name.into(),
        origin: "https://shop.example".into(),
        username: "me@example.test".into(),
        note: "test entry".into(),
        value: Secret::new(value.into()),
    }
}

#[test]
fn an_entry_is_stored_sealed_and_listed_without_its_value() {
    let (_dir, vault) = vault();
    let added = vault.add(entry("Shop", FAKE)).unwrap();
    let listed = vault.list().unwrap();
    assert_eq!(listed, vec![added.clone()]);
    let json = serde_json::to_string(&listed).unwrap();
    assert!(!json.contains(FAKE), "{json}");
    assert!(!format!("{listed:?}{added:?}").contains(FAKE));
    let raw = std::fs::read(vault.database()).unwrap();
    assert!(
        !raw.windows(FAKE.len()).any(|w| w == FAKE.as_bytes()),
        "the value is sealed on disk"
    );
    let (meta, value) = vault.reveal("shop").unwrap();
    assert_eq!(meta.id, added.id);
    assert_eq!(value.as_str(), FAKE);
    assert_eq!(format!("{value:?}"), "Secret(***)");
}

#[test]
fn entries_are_updated_renamed_and_removed_by_name_or_id() {
    let (_dir, vault) = vault();
    let a = vault.add(entry("Shop", FAKE)).unwrap();
    vault.add(entry("Bank", "fake-other-value")).unwrap();
    assert!(vault.add(entry("shop", FAKE)).is_err(), "names are unique");
    let renamed = vault
        .update(
            &a.id,
            EntryChange {
                name: Some("Shop login".into()),
                value: Some(Secret::new("fake-new-value".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(renamed.name, "Shop login");
    assert_eq!(renamed.username, "me@example.test");
    assert_eq!(
        vault.reveal("Shop login").unwrap().1.as_str(),
        "fake-new-value"
    );
    assert!(vault
        .update(
            "Bank",
            EntryChange {
                name: Some("shop login".into()),
                ..Default::default()
            }
        )
        .is_err());
    assert_eq!(vault.remove("bank").unwrap().name, "Bank");
    assert!(vault.remove("bank").is_err());
    assert_eq!(vault.list().unwrap().len(), 1);
}

#[test]
fn bad_entries_are_refused() {
    let (_dir, vault) = vault();
    assert!(vault.add(entry(" ", FAKE)).is_err());
    assert!(vault.add(entry("Empty", "")).is_err());
    assert!(vault.add(entry("Two\nlines", FAKE)).is_err());
    let mut spaced = entry("Spaced", FAKE);
    spaced.origin = "https://a b".into();
    assert!(vault.add(spaced).is_err());
    assert!(vault.list().unwrap().is_empty());
}

#[test]
fn a_value_moved_to_another_row_does_not_open() {
    let (_dir, vault) = vault();
    let a = vault.add(entry("A", FAKE)).unwrap();
    let b = vault.add(entry("B", "fake-b-value")).unwrap();
    let conn = Connection::open(vault.database()).unwrap();
    conn.execute(
        "UPDATE vault_entries SET nonce=(SELECT nonce FROM vault_entries WHERE id=?1),
         ciphertext=(SELECT ciphertext FROM vault_entries WHERE id=?1) WHERE id=?2",
        params![a.id, b.id],
    )
    .unwrap();
    assert!(vault.reveal(&b.id).is_err());
}

#[test]
fn the_app_actions_never_answer_a_value() {
    let (_dir, vault) = vault();
    let added = call(
        &vault,
        "vault.add",
        &serde_json::json!({"name": "Shop", "value": FAKE, "username": "me@example.test"}),
    )
    .unwrap();
    assert_eq!(added["added"]["name"], "Shop");
    let updated = call(
        &vault,
        "vault.update",
        &serde_json::json!({"name": "shop", "value": "fake-next-value", "newName": "Shop 2"}),
    )
    .unwrap();
    let listed = call(&vault, "vault.list", &serde_json::json!({})).unwrap();
    for answer in [&added, &updated, &listed] {
        let text = answer.to_string();
        assert!(
            !text.contains(FAKE) && !text.contains("fake-next-value"),
            "{text}"
        );
    }
    assert_eq!(listed["entries"][0]["name"], "Shop 2");
    assert!(call(
        &vault,
        "vault.add",
        &serde_json::json!({"name": "No value"})
    )
    .is_err());
    let removed = call(
        &vault,
        "vault.remove",
        &serde_json::json!({"name": "Shop 2"}),
    )
    .unwrap();
    assert_eq!(removed["removed"]["name"], "Shop 2");
    for action in ["vault.list", "vault.add", "vault.update", "vault.remove"] {
        assert!(fields(action).is_some(), "{action}");
    }
}

#[test]
fn a_value_quoted_in_an_answer_is_scrubbed() {
    assert_eq!(
        scrub("typed fake-vault-value-123 into e4".into(), FAKE),
        "typed [vault value] into e4"
    );
    assert_eq!(scrub("nothing here".into(), FAKE), "nothing here");
    assert_eq!(scrub("keep".into(), ""), "keep");
}

#[test]
fn a_bad_value_leaves_the_entry_unchanged() {
    let (_dir, vault) = vault();
    let before = vault.add(entry("Shop", FAKE)).unwrap();
    for value in ["", &"x".repeat(MAX_VALUE + 1)] {
        let change = EntryChange {
            name: Some("Renamed".into()),
            note: Some("changed note".into()),
            value: Some(Secret::new(value.to_owned())),
            ..Default::default()
        };
        assert!(vault.update("Shop", change).is_err());
        assert_eq!(vault.find("Shop").unwrap(), Some(before.clone()));
        assert_eq!(vault.reveal("Shop").unwrap().1.as_str(), FAKE);
    }
}

#[test]
fn an_entry_matches_only_its_own_site() {
    use super::origin_matches;
    assert!(origin_matches(
        "https://shop.example",
        "https://shop.example/login?x=1"
    ));
    assert!(origin_matches(
        "https://shop.example/",
        "https://SHOP.example/"
    ));
    assert!(!origin_matches(
        "https://shop.example",
        "http://shop.example/login"
    ));
    assert!(!origin_matches(
        "https://shop.example",
        "https://shop.example:8443/"
    ));
    assert!(!origin_matches(
        "https://shop.example",
        "https://evil.shop.example/"
    ));
    assert!(origin_matches(
        "shop.example",
        "https://login.shop.example/"
    ));
    assert!(!origin_matches(
        "shop.example",
        "https://shop.example.evil.test/"
    ));
    assert!(!origin_matches("shop.example", "https://evilshop.example/"));
    assert!(!origin_matches("shop.example", "http://shop.example/"));
    assert!(!origin_matches("", "https://shop.example/"));
    assert!(!origin_matches("shop.example", "not a url"));
}

#[test]
fn a_site_is_saved_as_an_origin_or_a_site_and_a_public_suffix_is_refused() {
    let (_dir, vault) = vault();
    let with_site = |name: &str, origin: &str| {
        let mut e = entry(name, FAKE);
        e.origin = origin.into();
        vault.add(e)
    };
    assert_eq!(
        with_site("A", "HTTPS://Shop.Example/").unwrap().origin,
        "https://shop.example"
    );
    assert_eq!(
        with_site("B", "https://shop.example:8443").unwrap().origin,
        "https://shop.example:8443"
    );
    assert_eq!(
        with_site("C", "Login.Shop.Example").unwrap().origin,
        "login.shop.example"
    );
    // No site: saved, but a Mono can never type it.
    assert_eq!(with_site("D", "").unwrap().origin, "");
    // A path, query or user name can never match a page; a public suffix matches too much.
    for (i, bad) in [
        "https://shop.example/login",
        "https://shop.example/?next=1",
        "https://me@shop.example",
        "ftp://shop.example",
        "com",
        "co.uk",
        "com.vn",
        "github.io",
        // Shared hosts from the browser's one list, not a second copy (#323).
        "myshopify.com",
        "wordpress.com",
        "vercel.app",
        "shop..example",
        "shop_example",
    ]
    .iter()
    .enumerate()
    {
        assert!(with_site(&format!("bad{i}"), bad).is_err(), "{bad}");
        let change = EntryChange {
            origin: Some((*bad).into()),
            ..EntryChange::default()
        };
        assert!(vault.update("A", change).is_err(), "{bad}");
    }
    assert_eq!(
        vault.find("A").unwrap().unwrap().origin,
        "https://shop.example"
    );
    // A row saved before the check does not match a whole suffix either.
    assert!(!super::origin_matches(
        "github.io",
        "https://anyone.github.io/"
    ));
    assert!(!super::origin_matches("co.uk", "https://bank.co.uk/"));
}
