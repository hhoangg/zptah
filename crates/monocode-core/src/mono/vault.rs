//! The zptah Vault: one store of secrets shared by the whole app. Every Mono can use every entry.
//!
//! An entry has a name, an optional site and username, a note, and a secret value (a password, a
//! one-time code seed or any other secret). The value is sealed with the same AES-256-GCM key as
//! every other credential of the native store (`accounts::sealed`, `credentials.key` next to the
//! database), bound to the entry id.
//!
//! Monos use a value but never see it: [`Vault::list`] and every [`EntryMeta`] carry metadata only,
//! and the browser types a value into a field inside the app (`browser_fill_secret`). Only the
//! user reads a value back ([`Vault::reveal`], behind the app's confirm or passkey).
use crate::accounts::sealed;
use crate::git_credentials::Secret;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// DDL of the vault table, shared with the native store schema.
pub(crate) const VAULT_TABLE: &str = "CREATE TABLE IF NOT EXISTS vault_entries(
  id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE, origin TEXT NOT NULL DEFAULT '',
  username TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '', nonce BLOB NOT NULL,
  ciphertext BLOB NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);";

const UNAVAILABLE: &str = "The vault is unavailable.";
const NOT_FOUND: &str = "No vault entry has that name or id.";
pub const MAX_ENTRIES: usize = 500;
pub const MAX_NAME: usize = 120;
pub const MAX_FIELD: usize = 512;
pub const MAX_NOTE: usize = 2000;
pub const MAX_VALUE: usize = 8192;

/// What anyone but the user sees of an entry: never the value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryMeta {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub updated_at: i64,
}

/// A new entry. The value is wiped on drop and never printed.
#[derive(Debug)]
pub struct NewEntry {
    pub name: String,
    pub origin: String,
    pub username: String,
    pub note: String,
    pub value: Secret,
}

/// A change to an entry: `None` keeps a field as it is.
#[derive(Debug, Default)]
pub struct EntryChange {
    pub name: Option<String>,
    pub origin: Option<String>,
    pub username: Option<String>,
    pub note: Option<String>,
    pub value: Option<Secret>,
}

/// The associated data a value is sealed under: moving a ciphertext to another row breaks opening.
fn aad(id: &str) -> Vec<u8> {
    let mut aad = b"zptah-vault\0".to_vec();
    aad.extend_from_slice(id.as_bytes());
    aad
}

fn clean(text: &str, max: usize, what: &str) -> Result<String, String> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(format!("The {what} is longer than {max} characters."));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(format!("The {what} has control characters."));
    }
    Ok(text.to_owned())
}

fn clean_name(name: &str) -> Result<String, String> {
    let name = clean(name, MAX_NAME, "name")?;
    if name.is_empty() {
        return Err("A vault entry needs a name.".into());
    }
    if name.contains('\n') {
        return Err("The name is one line.".into());
    }
    Ok(name)
}

/// The page at `url` is the entry's site, so its value may be typed there. An entry with no site
/// matches no page. A full origin (`https://site.example`, a port allowed) matches that exact
/// origin; a bare site (`site.example`) matches it and its subdomains over https only.
pub fn origin_matches(entry_origin: &str, url: &str) -> bool {
    let entry_origin = entry_origin
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if entry_origin.is_empty() {
        return false;
    }
    let Ok(page) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = page.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    if entry_origin.contains("://") {
        return url::Url::parse(&entry_origin)
            .is_ok_and(|e| e.origin() == page.origin() && e.path() == "/");
    }
    // A row saved before bare sites were checked is held to the same rule.
    bare_site(&entry_origin).is_ok()
        && page.scheme() == "https"
        && (host == entry_origin || host.ends_with(&format!(".{entry_origin}")))
}

/// Public suffixes that many unrelated owners share, besides the multi-label country ones the risk
/// table knows (`co.uk`, `com.vn` ...): a bare site equal to one of these would match every site
/// under it.
const SHARED_SUFFIXES: [&str; 16] = [
    "github.io",
    "gitlab.io",
    "pages.dev",
    "workers.dev",
    "vercel.app",
    "netlify.app",
    "herokuapp.com",
    "web.app",
    "firebaseapp.com",
    "appspot.com",
    "blogspot.com",
    "azurewebsites.net",
    "cloudfront.net",
    "amazonaws.com",
    "onrender.com",
    "fly.dev",
];

/// A bare site (`shop.example`): host labels only, at least two of them, and not itself a public
/// suffix (`com`, `co.uk`, `github.io`), which would match every site under it.
fn bare_site(site: &str) -> Result<(), String> {
    let labels: Vec<&str> = site.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if !labels.iter().all(label_ok) {
        return Err("The site must be a host name like shop.example, or an origin like https://shop.example.".into());
    }
    let public = labels.len() < 2
        || SHARED_SUFFIXES.contains(&site)
        || crate::mono::browser::risk::signals::is_registrable_suffix(site);
    if public {
        return Err(format!(
            "The site {site} is a public suffix shared by many sites. Use the site itself, like shop.{site}."
        ));
    }
    Ok(())
}

/// An origin (`https://site.example`, kept as scheme, host and port) or a bare site
/// (`site.example`, lowercased). Empty is allowed and matches no page: a Mono can never type
/// such an entry. A full origin with a path, query or user name is refused (it could never
/// match), as is a bare site that is a public suffix.
fn clean_origin(origin: &str) -> Result<String, String> {
    let origin = clean(origin, MAX_FIELD, "site")?;
    if origin.contains(char::is_whitespace) {
        return Err("The site has spaces.".into());
    }
    if origin.is_empty() {
        return Ok(origin);
    }
    if origin.contains("://") {
        let url = url::Url::parse(&origin).map_err(|_| "The site is not a valid address.")?;
        let plain = matches!(url.scheme(), "https" | "http")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none();
        if !plain {
            return Err("The site must be an origin only, like https://shop.example (no path, query or user name).".into());
        }
        return Ok(url.origin().ascii_serialization());
    }
    let site = origin.trim_end_matches('/').to_ascii_lowercase();
    bare_site(&site)?;
    Ok(site)
}

fn check_value(value: &Secret) -> Result<(), String> {
    if value.as_str().is_empty() {
        return Err("A vault entry needs a value.".into());
    }
    if value.as_str().len() > MAX_VALUE {
        return Err(format!("The value is longer than {MAX_VALUE} bytes."));
    }
    Ok(())
}

/// The vault in the native store database.
#[derive(Clone, Debug)]
pub struct Vault {
    database: PathBuf,
}

impl Vault {
    pub fn for_store(store: &crate::store::Store) -> Result<Self, String> {
        let dir = store.data_dir().ok_or(UNAVAILABLE)?;
        let database = crate::accounts::database_for(dir).ok_or(UNAVAILABLE)?;
        Ok(Self::at(database))
    }
    pub fn at(database: PathBuf) -> Self {
        Self { database }
    }
    pub fn database(&self) -> &Path {
        &self.database
    }

    fn open(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.database).map_err(|_| UNAVAILABLE)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| UNAVAILABLE)?;
        conn.execute_batch(VAULT_TABLE).map_err(|_| UNAVAILABLE)?;
        Ok(conn)
    }

    fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EntryMeta> {
        Ok(EntryMeta {
            id: row.get(0)?,
            name: row.get(1)?,
            origin: row.get(2)?,
            username: row.get(3)?,
            note: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }

    /// Every entry, by name. Metadata only.
    pub fn list(&self) -> Result<Vec<EntryMeta>, String> {
        let conn = self.open()?;
        let mut stmt = conn
            .prepare(
                "SELECT id,name,origin,username,note,updated_at FROM vault_entries ORDER BY name",
            )
            .map_err(|_| UNAVAILABLE)?;
        let rows = stmt
            .query_map([], Self::row)
            .map_err(|_| UNAVAILABLE)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| UNAVAILABLE)?;
        Ok(rows)
    }

    /// The entry with this id, or else this name (names are case-insensitive).
    pub fn find(&self, id_or_name: &str) -> Result<Option<EntryMeta>, String> {
        let key = id_or_name.trim();
        if key.is_empty() {
            return Ok(None);
        }
        let conn = self.open()?;
        conn.query_row(
            "SELECT id,name,origin,username,note,updated_at FROM vault_entries
             WHERE id=?1 OR name=?1 ORDER BY id=?1 DESC LIMIT 1",
            params![key],
            Self::row,
        )
        .optional()
        .map_err(|_| UNAVAILABLE.into())
    }

    fn require(&self, id_or_name: &str) -> Result<EntryMeta, String> {
        self.find(id_or_name)?.ok_or_else(|| NOT_FOUND.into())
    }

    fn name_taken(conn: &Connection, name: &str, except: &str) -> Result<bool, String> {
        conn.query_row(
            "SELECT 1 FROM vault_entries WHERE name=?1 AND id<>?2",
            params![name, except],
            |_| Ok(()),
        )
        .optional()
        .map(|found| found.is_some())
        .map_err(|_| UNAVAILABLE.into())
    }

    pub fn add(&self, entry: NewEntry) -> Result<EntryMeta, String> {
        let name = clean_name(&entry.name)?;
        let origin = clean_origin(&entry.origin)?;
        let username = clean(&entry.username, MAX_FIELD, "username")?;
        let note = clean(&entry.note, MAX_NOTE, "note")?;
        check_value(&entry.value)?;
        let conn = self.open()?;
        if Self::name_taken(&conn, &name, "")? {
            return Err(format!("A vault entry named \"{name}\" already exists."));
        }
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM vault_entries", [], |r| r.get(0))
            .map_err(|_| UNAVAILABLE)?;
        if count as usize >= MAX_ENTRIES {
            return Err(format!("The vault holds at most {MAX_ENTRIES} entries."));
        }
        let id = format!("vault-{}", crate::accounts::request_id());
        let (nonce, ciphertext) =
            sealed::seal(&self.database, &aad(&id), entry.value.as_str().as_bytes())?;
        let now = crate::time::now_ms() as i64;
        conn.execute(
            "INSERT INTO vault_entries(id,name,origin,username,note,nonce,ciphertext,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8)",
            params![id, name, origin, username, note, nonce.as_slice(), ciphertext, now],
        )
        .map_err(|_| "Could not save the vault entry.")?;
        Ok(EntryMeta {
            id,
            name,
            origin,
            username,
            note,
            updated_at: now,
        })
    }

    /// Changes an entry. Everything is checked first and written in one transaction, so a bad
    /// value leaves the entry exactly as it was.
    pub fn update(&self, id_or_name: &str, change: EntryChange) -> Result<EntryMeta, String> {
        let mut meta = self.require(id_or_name)?;
        let mut conn = self.open()?;
        if let Some(name) = &change.name {
            let name = clean_name(name)?;
            if Self::name_taken(&conn, &name, &meta.id)? {
                return Err(format!("A vault entry named \"{name}\" already exists."));
            }
            meta.name = name;
        }
        if let Some(origin) = &change.origin {
            meta.origin = clean_origin(origin)?;
        }
        if let Some(username) = &change.username {
            meta.username = clean(username, MAX_FIELD, "username")?;
        }
        if let Some(note) = &change.note {
            meta.note = clean(note, MAX_NOTE, "note")?;
        }
        let sealed_value = match &change.value {
            Some(value) => {
                check_value(value)?;
                Some(sealed::seal(
                    &self.database,
                    &aad(&meta.id),
                    value.as_str().as_bytes(),
                )?)
            }
            None => None,
        };
        meta.updated_at = crate::time::now_ms() as i64;
        const FAILED: &str = "Could not save the vault entry.";
        let tx = conn.transaction().map_err(|_| FAILED)?;
        tx.execute(
            "UPDATE vault_entries SET name=?2,origin=?3,username=?4,note=?5,updated_at=?6 WHERE id=?1",
            params![meta.id, meta.name, meta.origin, meta.username, meta.note, meta.updated_at],
        )
        .map_err(|_| FAILED)?;
        if let Some((nonce, ciphertext)) = sealed_value {
            tx.execute(
                "UPDATE vault_entries SET nonce=?2,ciphertext=?3 WHERE id=?1",
                params![meta.id, nonce.as_slice(), ciphertext],
            )
            .map_err(|_| FAILED)?;
        }
        tx.commit().map_err(|_| FAILED)?;
        Ok(meta)
    }

    pub fn remove(&self, id_or_name: &str) -> Result<EntryMeta, String> {
        let meta = self.require(id_or_name)?;
        let conn = self.open()?;
        conn.execute("DELETE FROM vault_entries WHERE id=?1", params![meta.id])
            .map_err(|_| "Could not remove the vault entry.")?;
        Ok(meta)
    }

    /// The decrypted value. Only for typing it into a field inside the app and for the user's own
    /// reveal: callers never log it or return it to a Mono, and send it to Ardia on stdin, never in argv.
    pub fn reveal(&self, id_or_name: &str) -> Result<(EntryMeta, Secret), String> {
        let meta = self.require(id_or_name)?;
        let conn = self.open()?;
        let (nonce, ciphertext): (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT nonce,ciphertext FROM vault_entries WHERE id=?1",
                params![meta.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| UNAVAILABLE)?;
        let plain = sealed::open(&self.database, &aad(&meta.id), &nonce, &ciphertext)?;
        let text = String::from_utf8(plain.to_vec())
            .map_err(|_| "Could not read the vault entry. Save it again.")?;
        Ok((meta, Secret::new(text)))
    }
}

/// `text` with every copy of a vault value replaced, so an answer or an error that quotes what was
/// typed never carries it back to a Mono.
pub fn scrub(text: String, secret: &str) -> String {
    if secret.is_empty() || !text.contains(secret) {
        return text;
    }
    text.replace(secret, "[vault value]")
}

/// The fields of each vault app action (`api::validate`). `name` is an entry's name or id.
pub fn fields(action: &str) -> Option<&'static str> {
    Some(match action {
        "vault.list" => "",
        "vault.add" => "name origin username value note",
        "vault.update" => "name newName origin username value note",
        "vault.remove" => "name",
        _ => return None,
    })
}

fn text_field(input: &serde_json::Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{key} must be text")),
    }
}

/// Runs a vault app action of a Mono. The answer is metadata only: a value given in `value` goes
/// straight into storage and is never answered back.
pub fn call(
    vault: &Vault,
    action: &str,
    input: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let name = || text_field(input, "name")?.ok_or_else(|| "Provide name".to_owned());
    match action {
        "vault.list" => Ok(json!({"entries": vault.list()?})),
        "vault.add" => {
            let entry = NewEntry {
                name: name()?,
                origin: text_field(input, "origin")?.unwrap_or_default(),
                username: text_field(input, "username")?.unwrap_or_default(),
                note: text_field(input, "note")?.unwrap_or_default(),
                value: Secret::new(text_field(input, "value")?.ok_or("Provide value")?),
            };
            Ok(json!({"added": vault.add(entry)?}))
        }
        "vault.update" => {
            let change = EntryChange {
                name: text_field(input, "newName")?,
                origin: text_field(input, "origin")?,
                username: text_field(input, "username")?,
                note: text_field(input, "note")?,
                value: text_field(input, "value")?.map(Secret::new),
            };
            Ok(json!({"updated": vault.update(&name()?, change)?}))
        }
        "vault.remove" => Ok(json!({"removed": vault.remove(&name()?)?})),
        _ => Err("Unknown app action. Run app help".into()),
    }
}

#[cfg(test)]
mod tests;
