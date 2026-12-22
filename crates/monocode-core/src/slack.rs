//! Slack: lets a Mono or an agent session talk to people and agents (such as a ChatGPT Dot) in the
//! owner's Slack workspace through the owner's own Slack app.
//!
//! - Tokens live in the zptah Vault under [`BOT_TOKEN_ENTRY`] (`xoxb-`) and [`APP_TOKEN_ENTRY`]
//!   (`xapp-`, Socket Mode). They are read here only, never logged, printed or answered back.
//! - [`api`] is the Slack Web API client, [`events`] parses Socket Mode envelopes, [`watch`] keeps
//!   the persisted table of watched threads and the queue of undelivered messages, [`socket`] runs
//!   the Socket Mode listener and [`actions`] are the `slack.*` app actions.
use crate::git_credentials::Secret;
use crate::mono::vault::Vault;

pub mod actions;
pub mod api;
pub mod browser_send;
pub mod events;
pub mod socket;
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

/// What Test connection found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestReport {
    /// The bot identity (`auth.test` on the bot token).
    pub bot: watch::BotIdentity,
    /// The owner's identity (`auth.test` on the user token) or why it could not be read. While it is
    /// an error no reply of the owner is trusted.
    pub owner: Result<watch::BotIdentity, String>,
    /// The Ardia profile a send to Dot types in, or why it cannot be used. `None` while no Dot is set.
    pub profile: Option<Result<String, String>>,
}

impl TestReport {
    /// The line Settings shows. `describe` writes one identity.
    pub fn line(&self, describe: &dyn Fn(&watch::BotIdentity) -> String) -> String {
        let mut line = format!("Connected as {}", describe(&self.bot));
        match &self.owner {
            Ok(me) => line.push_str(&format!(". Owner {}", describe(me))),
            Err(why) => line.push_str(&format!(
                ". Owner not known, so owner replies are dropped: {why}"
            )),
        }
        match &self.profile {
            Some(Ok(profile)) => line.push_str(&format!(". Ardia profile {profile}")),
            Some(Err(why)) => line.push_str(&format!(". Ardia profile: {why}")),
            None => (),
        }
        line
    }
}

/// Checks both tokens against Slack: the bot token with `auth.test` (the identity is saved so the
/// listener never routes the bot's own posts) and the app token by asking for a Socket Mode URL,
/// which is dropped unused. Also reads the owner's identity from the user token and checks Dot's
/// Ardia profile, and reports each.
pub fn test_connection(vault: &Vault, shared: &watch::Shared) -> Result<TestReport, String> {
    let bot = api::Client::new(bot_token(vault)?).auth_test()?;
    shared.update(|s| s.identity = Some(bot.clone()))?;
    let owner = refresh_owner(vault, shared).map_err(|e| redact(&e));
    drop(api::Client::new(app_token(vault)?).connections_open()?);
    let dot = shared.snapshot().dot;
    let profile = (!dot.user_id.is_empty()).then(|| {
        let list = browser_send::profiles()?;
        let id = browser_send::pick_profile(&dot.browser_profile, &list)?;
        // The name Ardia shows, which is what the owner can type.
        Ok(list
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| if p.name.is_empty() { p.id } else { p.name })
            .unwrap_or(id))
    });
    let profile = profile.map(|r: Result<String, String>| r.map_err(|e| redact(&e)));
    Ok(TestReport {
        bot,
        owner,
        profile,
    })
}

/// Resolves the owner's user id with `auth.test` on the user token and stores it, so the owner's
/// replies are trusted before any browser send. Called when the listener connects, when the user
/// token changes in the vault and by Test connection. A missing or failing token clears the stored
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
    fn the_test_report_shows_the_owner_and_why_it_is_missing() {
        let me = |id: &str| watch::BotIdentity {
            user_id: id.into(),
            ..Default::default()
        };
        let describe = |m: &watch::BotIdentity| format!("@{}", m.user_id);
        let mut report = TestReport {
            bot: me("UBOT"),
            owner: Ok(me("UOWN")),
            profile: Some(Ok("Main".into())),
        };
        assert_eq!(
            report.line(&describe),
            "Connected as @UBOT. Owner @UOWN. Ardia profile Main"
        );
        report.owner = Err("invalid_auth".into());
        report.profile = Some(Err("Ardia has no profile named 'x'.".into()));
        let line = report.line(&describe);
        assert!(
            line.contains("owner replies are dropped: invalid_auth"),
            "{line}"
        );
        assert!(
            line.contains("Ardia profile: Ardia has no profile named 'x'."),
            "{line}"
        );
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
