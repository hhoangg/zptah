//! The provider and model a new conversation starts with. One resolver, so
//! every way of starting a chat agrees.
//!
//! Order: project default, Settings default, last choice (`recent_models[0]`),
//! then Codex (or the first allowed provider). A step is skipped when its
//! provider is hidden. Hidden providers are ignored for remote projects, as
//! the model picker ignores them there.
use super::Preferences;
use monocode_core::provider::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewChatChoice {
    pub kind: Kind,
    pub model: Option<String>,
}

impl NewChatChoice {
    /// A provider picked by the caller: the model follows project then Settings.
    pub fn explicit(prefs: &Preferences, cwd: &str, kind: Kind) -> Self {
        Self::of(kind, default_model(prefs, cwd, kind))
    }
    fn of(kind: Kind, model: Option<String>) -> Self {
        Self { kind, model }
    }
}

/// The project's model for the provider, else the Settings default.
fn default_model(prefs: &Preferences, cwd: &str, kind: Kind) -> Option<String> {
    prefs
        .project_providers
        .get(cwd)
        .and_then(|p| p.models.get(kind.id()))
        .or(prefs.default_models.get(kind.id()))
        .cloned()
}

fn allowed(prefs: &Preferences, cwd: &str, kind: Kind) -> bool {
    monocode_core::remote::parse_remote_path(cwd).is_some()
        || !prefs.hidden_for(cwd).iter().any(|id| id == kind.id())
}

pub fn resolve(prefs: &Preferences, cwd: &str) -> NewChatChoice {
    // 1. The project's provider.
    // 2. The Settings provider.
    for id in [
        prefs
            .project_providers
            .get(cwd)
            .and_then(|p| p.provider.as_deref()),
        prefs.default_provider.as_deref(),
    ] {
        if let Some(kind) = id.and_then(Kind::parse).filter(|k| allowed(prefs, cwd, *k)) {
            return NewChatChoice::of(kind, default_model(prefs, cwd, kind));
        }
    }
    // 3. The last model picked anywhere.
    if let Some(recent) = prefs.recent_models.first()
        && let Some(kind) = Kind::parse(&recent.provider).filter(|k| allowed(prefs, cwd, *k))
    {
        return NewChatChoice::of(
            kind,
            default_model(prefs, cwd, kind).or_else(|| recent.model.clone()),
        );
    }
    // 4. Codex, or the first provider left.
    let kind = [Kind::Codex]
        .into_iter()
        .chain(Kind::ALL)
        .find(|k| allowed(prefs, cwd, *k))
        .unwrap_or(Kind::Codex);
    NewChatChoice::of(kind, default_model(prefs, cwd, kind))
}
