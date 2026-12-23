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
    let (file, _) = export(&source, PASS).unwrap();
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
    let (file, _) = export(&source, PASS).unwrap();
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
    let (file, _) = export(&source, PASS).unwrap();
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

#[test]
fn a_file_with_duplicate_names_imports_the_first_and_skips_the_rest() {
    let (_a, source) = vault();
    source.add(entry("Shop", FAKE)).unwrap();
    let (one, _) = export(&source, PASS).unwrap();
    // Build a file that holds the same name twice, in two cases, and a third entry.
    let items =
        [("Shop", FAKE), ("  shop ", FAKE_TWO), ("Bank", FAKE_TWO)].map(|(name, value)| Item {
            name: name.into(),
            origin: String::new(),
            username: String::new(),
            note: String::new(),
            value: value.into(),
        });
    let file = seal_items(&one, &items);
    let (_b, target) = vault();
    let done = import(&target, &file, PASS).unwrap();
    assert_eq!(
        done,
        Imported {
            added: 2,
            skipped: 1
        }
    );
    assert_eq!(target.reveal("Shop").unwrap().1.as_str(), FAKE);
    assert_eq!(target.list().unwrap().len(), 2);
}

#[test]
fn export_reports_how_many_entries_it_sealed() {
    let (_a, source) = vault();
    source.add(entry("Shop", FAKE)).unwrap();
    source.add(entry("Bank", FAKE_TWO)).unwrap();
    assert_eq!(export(&source, PASS).unwrap().1, 2);
}

/// Re-seals `items` under the salt and cost of the export `template`, with `PASS`.
fn seal_items(template: &[u8], items: &[Item]) -> Vec<u8> {
    let mut envelope: Envelope = serde_json::from_slice(template).unwrap();
    let salt = B64.decode(&envelope.salt).unwrap();
    let key = key_for(PASS, &salt, envelope.log_n).unwrap();
    let plain = serde_json::to_vec(items).unwrap();
    let (nonce, ciphertext) = sealed::encrypt(&key, AAD, &plain).unwrap();
    envelope.nonce = B64.encode(nonce);
    envelope.ciphertext = B64.encode(ciphertext);
    serde_json::to_vec(&envelope).unwrap()
}
