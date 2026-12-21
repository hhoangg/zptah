//! Moving vault entries between two zptah data folders (the installed app and a Native Dev build,
//! each with its own `credentials.key`). Only the user starts it, from Settings > Vault.
//!
//! The file is a JSON envelope around one AES-256-GCM ciphertext. Its key is derived from the
//! user's passphrase with scrypt and a random salt, so a value is never written in plain text and
//! never sealed under either app's own key. Import adds entries and never overwrites one.
use super::{EntryMeta, NewEntry, Vault, MAX_ENTRIES};
use crate::accounts::sealed;
use crate::git_credentials::Secret;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const FORMAT: &str = "zptah-vault-export";
const AAD: &[u8] = b"zptah-vault-export\0v1";
/// 2^15 rounds of scrypt (about 32 MiB, a fraction of a second).
const LOG_N: u8 = 15;
/// Import refuses a file that asks for more work than this, so a crafted file cannot stall the app.
const MAX_LOG_N: u8 = 18;
pub const MIN_PASSPHRASE: usize = 8;
const BAD_FILE: &str = "This is not a zptah vault export.";
const WRONG: &str = "Could not open the file. Check the passphrase.";

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    log_n: u8,
    salt: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    origin: String,
    username: String,
    note: String,
    value: String,
}

/// What an import did.
#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub added: usize,
    /// Entries whose name the vault already has: left as they are.
    pub skipped: usize,
}

fn key_for(passphrase: &str, salt: &[u8], log_n: u8) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = scrypt::Params::new(log_n, 8, 1, 32).map_err(|_| BAD_FILE)?;
    let mut key = Zeroizing::new([0u8; 32]);
    scrypt::scrypt(passphrase.as_bytes(), salt, &params, key.as_mut()).map_err(|_| BAD_FILE)?;
    Ok(key)
}

/// Every entry of `vault`, values included, sealed under `passphrase`. Returns the file's bytes
/// and the number of entries sealed in it.
pub fn export(vault: &Vault, passphrase: &str) -> Result<(Vec<u8>, usize), String> {
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(format!(
            "The passphrase needs at least {MIN_PASSPHRASE} characters."
        ));
    }
    let mut items = Vec::new();
    for meta in vault.list()? {
        let (meta, value) = vault.reveal(&meta.id)?;
        items.push(Item {
            name: meta.name,
            origin: meta.origin,
            username: meta.username,
            note: meta.note,
            value: value.as_str().to_owned(),
        });
    }
    let count = items.len();
    let plain = Zeroizing::new(serde_json::to_vec(&items).map_err(|_| "Could not export.")?);
    for item in &mut items {
        zeroize::Zeroize::zeroize(&mut item.value);
    }
    let salt: [u8; 16] = rand::random();
    let key = key_for(passphrase, &salt, LOG_N)?;
    let (nonce, ciphertext) =
        sealed::encrypt(&key, AAD, &plain).map_err(|_| "Could not export.".to_owned())?;
    let file = serde_json::to_vec_pretty(&Envelope {
        format: FORMAT.into(),
        version: 1,
        log_n: LOG_N,
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(ciphertext),
    })
    .map_err(|_| "Could not export.".to_owned())?;
    Ok((file, count))
}

/// Adds the entries of an export file to `vault`. Names the vault already has are skipped. A wrong
/// passphrase or a damaged file changes nothing; entries are then added one by one.
pub fn import(vault: &Vault, file: &[u8], passphrase: &str) -> Result<Imported, String> {
    let envelope: Envelope = serde_json::from_slice(file).map_err(|_| BAD_FILE)?;
    if envelope.format != FORMAT || envelope.version != 1 || envelope.log_n > MAX_LOG_N {
        return Err(BAD_FILE.into());
    }
    let decode = |text: &str| B64.decode(text).map_err(|_| BAD_FILE.to_owned());
    let (salt, nonce, ciphertext) = (
        decode(&envelope.salt)?,
        decode(&envelope.nonce)?,
        decode(&envelope.ciphertext)?,
    );
    let key = key_for(passphrase, &salt, envelope.log_n)?;
    // `decrypt` hands the plaintext back in a `Zeroizing` buffer, wiped when it drops.
    let plain = sealed::decrypt(&key, AAD, &nonce, &ciphertext).map_err(|_| WRONG)?;
    let mut items: Vec<Item> = serde_json::from_slice(&plain).map_err(|_| BAD_FILE)?;
    let mut taken: Vec<String> = vault
        .list()?
        .into_iter()
        .map(|EntryMeta { name, .. }| name.to_lowercase())
        .collect();
    // A name the vault has, or that came earlier in the file, is skipped: `add` would refuse it
    // after earlier entries were written, leaving the import half done.
    let existing = taken.len();
    let (mut fresh, mut old) = (Vec::new(), Vec::new());
    for item in items.drain(..) {
        let name = item.name.trim().to_lowercase();
        if taken.contains(&name) {
            old.push(item);
        } else {
            taken.push(name);
            fresh.push(item);
        }
    }
    if existing + fresh.len() > MAX_ENTRIES {
        return Err(format!("The vault holds at most {MAX_ENTRIES} entries."));
    }
    let (added, skipped) = (fresh.len(), old.len());
    for item in &mut old {
        zeroize::Zeroize::zeroize(&mut item.value);
    }
    for item in fresh {
        vault.add(NewEntry {
            name: item.name,
            origin: item.origin,
            username: item.username,
            note: item.note,
            value: Secret::new(item.value),
        })?;
    }
    Ok(Imported { added, skipped })
}

#[cfg(test)]
mod tests;
