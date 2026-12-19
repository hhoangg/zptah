//! Trusted sites: the sites where a Mono's browser is fully automatic for ordinary steps. On a
//! trusted site the cards about sending, posting, uploading, a blind pointer and a prompt
//! injection found on a trusted site are answered without asking. These still ask: the categories
//! of [`still_asks`], a step a page on another site may be steering ([`answers`]), an always-ask
//! card (flow save, the Mono's own approval request, a file chooser), a flow that also acts on an
//! untrusted site, and taking over the user's own open tab. Refusals (passwords, one-time codes,
//! blocked origins, file checks of an upload) still apply.
//!
//! This is separate from a Mono's allowed origins, which only restrict where it may go.
//! There are two lists, joined: one for all Monos on this computer (the settings store,
//! [`GLOBAL_KEY`]) and one per Mono (`MonoBrowser::trusted_origins`).
use super::risk::Category;
use std::collections::BTreeSet;
use std::sync::RwLock;

/// The settings-store key of the list for all Monos (a JSON array of origins).
pub const GLOBAL_KEY: &str = "browser-trusted-sites";

/// What the settings show above the lists.
pub const NOTE: &str = "Trusted sites are fully automatic for ordinary steps: on them zptah approves typing, clicking, sending, posting and uploading itself, with no approval card, also when the site's own text looks like an instruction. These still ask you there: a payment or card number, deleting, password, two-step verification and recovery changes, banking and payment sites, steps zptah cannot read, saving a flow or asking you directly, a flow that also acts on another site, anything a page on another site may be steering, and a browser rule you wrote to be asked. Add only sites you fully trust.";

static GLOBAL: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// The trusted origins for all Monos.
pub fn global() -> Vec<String> {
    GLOBAL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the trusted origins for all Monos (normalized); every Mono's next step follows them.
pub fn set_global(origins: &[String]) {
    *GLOBAL.write().unwrap_or_else(|e| e.into_inner()) = normalize(origins);
}

/// The list as saved: valid origins only, once each, in order.
pub fn normalize(origins: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for origin in origins {
        if let Ok(origin) = super::normalize_origin(origin) {
            if !out.contains(&origin) {
                out.push(origin);
            }
        }
    }
    out
}

/// Reads the saved list for all Monos (a JSON array); anything else is an empty list.
pub fn parse(text: &str) -> Vec<String> {
    normalize(&serde_json::from_str::<Vec<String>>(text).unwrap_or_default())
}

/// Whether `url` is on one of the `trusted` origins. A `www.` in front of the host does not
/// matter on either side, so `https://chatgpt.com` also covers `https://www.chatgpt.com`.
pub fn covers<'a>(trusted: impl IntoIterator<Item = &'a String>, url: &str) -> bool {
    let Some(origin) = super::gate::origins::origin_of(url) else {
        return false;
    };
    let bare = |o: &str| o.replacen("://www.", "://", 1);
    let origin = bare(&origin);
    trusted.into_iter().any(|t| bare(t) == origin)
}

/// The categories that still ask on a trusted site, whatever the level: a payment, a card number
/// typed into a field (filed as credential entry), deleting, a change to the account's security,
/// an act on a banking or payment site, a step zptah could not read (a script or unknown flow
/// step, a form sent again), and a rule the user wrote to be asked.
pub fn still_asks(c: Category) -> bool {
    matches!(
        c,
        Category::Payment
            | Category::CredentialEntry
            | Category::Destructive
            | Category::AccountSecurity
            | Category::SensitiveSite
            | Category::Unclear
            | Category::SoulRule
    )
}

/// Whether a card about `categories` is answered without asking because it is on a trusted site.
/// `steered_from_trusted_only`: every prompt injection pattern of the run was found on a trusted
/// site. When one came from anywhere else (or from an unknown page), a step the page may be
/// steering (`Injection`) or that carries data read elsewhere (`Tainted`) still asks.
pub fn answers(categories: &BTreeSet<Category>, steered_from_trusted_only: bool) -> bool {
    categories.iter().all(|c| {
        !still_asks(*c)
            && (steered_from_trusted_only || !matches!(c, Category::Injection | Category::Tainted))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_list_keeps_valid_origins_once() {
        let list = parse(
            r#"["https://chatgpt.com/c/1", "chatgpt.com", "not a site", "https://a.example"]"#,
        );
        assert_eq!(list, vec!["https://chatgpt.com", "https://a.example"]);
        assert!(parse("garbage").is_empty());
    }

    #[test]
    fn a_trusted_origin_covers_its_pages_and_www_but_not_other_hosts() {
        let list = vec!["https://chatgpt.com".to_owned()];
        assert!(covers(&list, "https://chatgpt.com/c/123"));
        assert!(covers(&list, "https://www.chatgpt.com/"));
        assert!(!covers(&list, "https://auth.chatgpt.com/"));
        assert!(!covers(&list, "http://chatgpt.com/"));
        assert!(!covers(&list, "https://chatgpt.com.evil.example/"));
        assert!(!covers(&list, ""));
        assert!(!covers(&Vec::new(), "https://chatgpt.com/"));
    }

    #[test]
    fn ordinary_steps_are_answered_and_the_hard_asks_still_ask_on_a_trusted_site() {
        let set = |cs: &[Category]| cs.iter().copied().collect::<BTreeSet<_>>();
        for c in [
            Category::BlindPointer,
            Category::Upload,
            Category::SendUnnamed,
            Category::PostPublic,
            Category::Sharing,
        ] {
            assert!(answers(&set(&[c]), false), "{c:?}");
        }
        for c in [
            Category::Payment,
            Category::CredentialEntry,
            Category::Destructive,
            Category::AccountSecurity,
            Category::SensitiveSite,
            Category::Unclear,
            Category::SoulRule,
        ] {
            assert!(!answers(&set(&[c]), true), "{c:?}");
            assert!(!answers(&set(&[c, Category::SendUnnamed]), true), "{c:?}");
        }
    }

    #[test]
    fn injection_and_carried_data_ask_unless_every_pattern_came_from_a_trusted_site() {
        let set = |cs: &[Category]| cs.iter().copied().collect::<BTreeSet<_>>();
        for c in [Category::Injection, Category::Tainted] {
            assert!(answers(&set(&[c]), true), "{c:?}");
            assert!(!answers(&set(&[c]), false), "{c:?}");
        }
    }
}
