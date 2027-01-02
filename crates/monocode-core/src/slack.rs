//! Slack: lets a Mono or an agent session talk to people and agents (such as a ChatGPT Dot) in the
//! owner's Slack workspace through the owner's own Slack app.
//!
//! - Tokens live in the zptah Vault under [`BOT_TOKEN_ENTRY`] (`xoxb-`) and [`APP_TOKEN_ENTRY`]
//!   (`xapp-`, Socket Mode). They are read here only, never logged, printed or answered back.
//! - [`api`] is the Slack Web API client, [`events`] parses Socket Mode envelopes, [`watch`] keeps
//!   the persisted table of watched threads and the queue of undelivered messages, [`socket`] runs
//!   the Socket Mode listener and [`actions`] are the `slack.*` app actions.
//! - [`dots`] are the owner's Dots, [`route`] the ways a message reaches one, [`dot_guide`] what a
//!   Mono is told about it. [`config`], [`oauth`] and [`setup`] are what Settings does for the owner.
use crate::git_credentials::Secret;
use crate::mono::vault::Vault;

pub mod actions;
pub mod api;
pub mod browser_send;
pub mod config;
pub mod dot_guide;
pub mod dots;
pub mod events;
pub mod oauth;
pub mod route;
pub mod setup;
pub mod socket;
#[cfg(test)]
mod test_server;
pub mod unwatch;
pub mod watch;

/// The vault entry holding the bot token (`xoxb-`).
pub const BOT_TOKEN_ENTRY: &str = "slack-bot-token";
/// The vault entry holding the app-level token (`xapp-`) Socket Mode connects with.
pub const APP_TOKEN_ENTRY: &str = "slack-app-token";
/// The vault entry holding the owner's user token (`xoxp-`), used only to learn the owner's user
/// id (`auth.test`), so the message the owner's browser posted can be found.
pub const USER_TOKEN_ENTRY: &str = "slack-user-token";

/// Whether each token is in the vault. Never the value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStatus {
    pub bot: bool,
    pub app: bool,
}

pub fn token_status(vault: &Vault) -> TokenStatus {
    let present = |name| vault.find(name).ok().flatten().is_some();
    TokenStatus {
        bot: present(BOT_TOKEN_ENTRY),
        app: present(APP_TOKEN_ENTRY),
    }
}

fn token(vault: &Vault, entry: &str, prefix: &str) -> Result<Secret, String> {
    let missing = || format!("Add the Slack token to the vault as '{entry}' (Settings > Vault).");
    let Some(_) = vault.find(entry)? else {
        return Err(missing());
    };
    let (_, value) = vault.reveal(entry)?;
    let trimmed = value.as_str().trim();
    if !trimmed.starts_with(prefix) {
        return Err(format!(
            "The vault entry '{entry}' does not hold a {prefix} token."
        ));
    }
    Ok(Secret::new(trimmed.to_owned()))
}

/// The bot token from the vault.
pub fn bot_token(vault: &Vault) -> Result<Secret, String> {
    token(vault, BOT_TOKEN_ENTRY, "xoxb-")
}

/// The app-level token from the vault.
pub fn app_token(vault: &Vault) -> Result<Secret, String> {
    token(vault, APP_TOKEN_ENTRY, "xapp-")
}

/// Resolves the owner's user id with `auth.test` on the user token and stores it, so the owner's
/// replies are trusted before any browser send. Called when the listener connects, when the user
/// token changes in the vault and when Settings checks the setup. A missing or failing token clears the stored
/// id: a stale id would keep trusting the previous owner. Answers the owner's identity or why not.
pub fn refresh_owner(vault: &Vault, shared: &watch::Shared) -> Result<watch::BotIdentity, String> {
    let found = user_token(vault).and_then(|token| api::Client::new(token).auth_test());
    store_owner(
        shared,
        found
            .as_ref()
            .map(|me| me.user_id.clone())
            .map_err(Clone::clone),
    );
    found
}

/// A marker that changes whenever the user token's vault entry is added, changed or removed (its
/// update time), so the listener knows to read the owner's identity again. Never the token.
pub fn owner_stamp(vault: &Vault) -> Option<i64> {
    vault
        .find(USER_TOKEN_ENTRY)
        .ok()
        .flatten()
        .map(|m| m.updated_at)
}

/// The same for the two tokens the listener connects with. `Err`: the vault could not be read.
fn listener_stamp(vault: &Vault) -> Result<Vec<Option<(String, i64)>>, String> {
    [BOT_TOKEN_ENTRY, APP_TOKEN_ENTRY]
        .iter()
        .map(|entry| Ok(vault.find(entry)?.map(|m| (m.id, m.updated_at))))
        .collect()
}

fn store_owner(shared: &watch::Shared, found: Result<String, String>) {
    let id = found.unwrap_or_default();
    if shared.snapshot().owner_user_id != id {
        let _ = shared.update(|s| s.owner_user_id = id);
    }
}

/// The owner's user token from the vault.
pub fn user_token(vault: &Vault) -> Result<Secret, String> {
    token(vault, USER_TOKEN_ENTRY, "xoxp-")
}

/// `text` with every Slack token shape replaced, a last guard so an error quoting a request never
/// carries a token to a Mono, a session or the log.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = ["xoxb-", "xoxp-", "xapp-", "xoxa-", "xoxe-"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        out.push_str(&rest[..at]);
        out.push_str("[slack token]");
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_hides_every_token_shape() {
        let fake = concat!("xo", "xb-", "FAKE-not-a-token");
        let text = format!("failed with {fake}, and xapp-1-FAKE too");
        let out = redact(&text);
        assert_eq!(out, "failed with [slack token], and [slack token] too");
    }

    #[test]
    fn the_owner_stamp_follows_the_user_token_in_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().join("native.db"));
        assert_eq!(owner_stamp(&vault), None);
        vault
            .add(crate::mono::vault::NewEntry {
                name: USER_TOKEN_ENTRY.into(),
                origin: String::new(),
                username: String::new(),
                note: String::new(),
                value: Secret::new(concat!("xo", "xp-", "FAKE").into()),
            })
            .unwrap();
        let added = owner_stamp(&vault);
        assert!(added.is_some());
        vault.remove(USER_TOKEN_ENTRY).unwrap();
        assert_eq!(owner_stamp(&vault), None);
    }

    #[test]
    fn tokens_come_from_the_vault_and_check_their_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::at(dir.path().join("native.db"));
        assert_eq!(token_status(&vault), TokenStatus::default());
        assert!(bot_token(&vault).unwrap_err().contains(BOT_TOKEN_ENTRY));
        let add = |name: &str, value: &str| {
            vault
                .add(crate::mono::vault::NewEntry {
                    name: name.into(),
                    origin: String::new(),
                    username: String::new(),
                    note: String::new(),
                    value: Secret::new(value.into()),
                })
                .unwrap();
        };
        add(BOT_TOKEN_ENTRY, concat!("xo", "xb-", "FAKE"));
        add(APP_TOKEN_ENTRY, "not-an-app-token");
        assert_eq!(
            token_status(&vault),
            TokenStatus {
                bot: true,
                app: true
            }
        );
        assert_eq!(
            bot_token(&vault).unwrap().as_str(),
            concat!("xo", "xb-", "FAKE")
        );
        let err = app_token(&vault).unwrap_err();
        assert!(err.contains("xapp-") && !err.contains("not-an-app-token"));
    }
}
