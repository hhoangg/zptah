use super::*;
use crate::mono::vault::Vault;

const FAKE: &str = "fake-vault-value-123";
const FAKE_TWO: &str = "fake-vault-value-456";
const PASS: &str = "fake passphrase 1";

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
fn entries_round_trip_between_two_vaults_with_their_own_keys() {
    let (_a, source) = vault();
    source.add(entry("Shop", FAKE)).unwrap();
    source.add(entry("Bank", FAKE_TWO)).unwrap();
    let file = export(&source, PASS).unwrap();
    let text = String::from_utf8_lossy(&file);
    assert!(
        !text.contains(FAKE) && !text.contains(FAKE_TWO),
        "no plain text"
    );
    assert!(!text.contains("Shop"), "names are sealed too");

    let (_b, target) = vault();
    let done = import(&target, &file, PASS).unwrap();
    assert_eq!(
        done,
        Imported {
            added: 2,
            skipped: 0
        }
    );
    let (meta, value) = target.reveal("shop").unwrap();
    assert_eq!(value.as_str(), FAKE);
    assert_eq!(meta.origin, "https://shop.example");
    assert_eq!(meta.username, "me@example.test");
    assert_eq!(target.reveal("Bank").unwrap().1.as_str(), FAKE_TWO);
}

#[test]
fn a_wrong_passphrase_or_damaged_file_adds_nothing() {
    let (_a, source) = vault();
    source.add(entry("Shop", FAKE)).unwrap();
    let file = export(&source, PASS).unwrap();
    let (_b, target) = vault();
    let error = import(&target, &file, "another passphrase").unwrap_err();
    assert!(!error.contains(FAKE) && !error.contains(PASS), "{error}");
    assert!(import(&target, b"{\"x\":1}", PASS).is_err());
    let mut broken: serde_json::Value = serde_json::from_slice(&file).unwrap();
    broken["log_n"] = 40.into();
    let broken = serde_json::to_vec(&broken).unwrap();
    assert!(
        import(&target, &broken, PASS).is_err(),
        "work factor is bounded"
    );
    assert!(target.list().unwrap().is_empty());
}

#[test]
fn import_keeps_an_entry_that_already_exists_and_a_short_passphrase_is_refused() {
    let (_a, source) = vault();
    source.add(entry("Shop", FAKE)).unwrap();
    source.add(entry("Bank", FAKE_TWO)).unwrap();
    let file = export(&source, PASS).unwrap();
    let (_b, target) = vault();
    target.add(entry("shop", "fake-local-value")).unwrap();
    let done = import(&target, &file, PASS).unwrap();
    assert_eq!(
        done,
        Imported {
            added: 1,
            skipped: 1
        }
    );
    assert_eq!(
        target.reveal("shop").unwrap().1.as_str(),
        "fake-local-value"
    );
    assert!(export(&source, "short").is_err());
}
