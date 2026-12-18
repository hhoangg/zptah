//! Trusted sites: the sites where a Mono's browser is fully automatic. On a trusted site zptah
//! posts no approval card of its own (no injection or page-steered step, blind pointer, form sent
//! again, data from another site, upload, flow save, banking or account-security heuristics).
//! Only a payment still asks, and a rule the user wrote to be asked and taking over the user's own
//! open tab, which are not about the site. Refusals (passwords, one-time codes, blocked origins,
//! file checks of an upload) still apply.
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
pub const NOTE: &str = "Trusted sites are fully automatic: on them zptah approves every browser step itself, with no approval card. A payment still asks you, and so does a browser rule you wrote to be asked. Add only sites you fully trust: text on a trusted site can steer the Mono without a check.";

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

/// The categories that still ask on a trusted site: a payment, and a card number typed into a
/// field (which the classifier files as credential entry). A rule the user wrote is the user's own
/// choice, so it asks too.
pub fn still_asks(c: Category) -> bool {
    matches!(
        c,
        Category::Payment | Category::CredentialEntry | Category::SoulRule
    )
}

/// Whether a card about `categories` is answered without asking because it is on a trusted site.
pub fn answers(categories: &BTreeSet<Category>) -> bool {
    !categories.iter().any(|c| still_asks(*c))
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
    fn only_a_payment_or_a_user_rule_still_asks_on_a_trusted_site() {
        for c in [
            Category::Injection,
            Category::Tainted,
            Category::BlindPointer,
            Category::Upload,
            Category::SensitiveSite,
            Category::AccountSecurity,
            Category::Unclear,
            Category::SendUnnamed,
            Category::Destructive,
        ] {
            assert!(answers(&[c].into_iter().collect()), "{c:?}");
        }
        for c in [
            Category::Payment,
            Category::CredentialEntry,
            Category::SoulRule,
        ] {
            assert!(
                !answers(&[c, Category::Injection].into_iter().collect()),
                "{c:?}"
            );
        }
    }
}
