//! Trusted sites: the sites where a Mono's browser is fully automatic. On a trusted site every
//! card is answered without asking, including deleting, account-security changes, banking sites
//! and steps a page on another site may be steering (owner decision on #329, 2026-12-19). These
//! still ask: a payment or card number (the global hard rule), a rule the user wrote to be asked,
//! the Mono's own approval request, saving a flow into the store all Monos share, a flow that
//! also acts on an untrusted site or has a step zptah cannot read, and taking over the user's own
//! open tab. Refusals (passwords, one-time codes, the checks of an emailed code, blocked origins, file checks of an upload)
//! still apply. A single step that may lead to an address zptah could not read is answered like any
//! other; a flow with a host left open is not known to stay on trusted sites, so it asks.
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
pub const NOTE: &str = "Trusted sites are fully automatic: on them zptah approves every browser step itself, with no approval card, including deleting, account-security changes, banking sites and steps that text on another site may be steering. A payment still asks you, and so do a browser rule you wrote to be asked, the Mono asking you directly, saving a flow, and a flow that also acts on a site you did not trust. Add only sites you fully trust: text on any page can steer the Mono there.";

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

/// The categories that still ask on a trusted site: a payment and a card number typed into a
/// field (filed as credential entry), the global hard rule, and a rule the user wrote to be asked.
/// Everything else is answered there, also deleting, account security, banking sites and steps a
/// page on another site may be steering (owner decision on #329, 2026-12-19: the owner accepted
/// the prompt-injection risk on sites they trust).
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
    fn every_category_but_a_payment_or_a_user_rule_is_answered_on_a_trusted_site() {
        let set = |cs: &[Category]| cs.iter().copied().collect::<BTreeSet<_>>();
        for c in [
            Category::Injection,
            Category::Tainted,
            Category::BlindPointer,
            Category::Upload,
            Category::SendUnnamed,
            Category::Destructive,
            Category::AccountSecurity,
            Category::SensitiveSite,
            Category::Unclear,
        ] {
            assert!(answers(&set(&[c])), "{c:?}");
        }
        for c in [
            Category::Payment,
            Category::CredentialEntry,
            Category::SoulRule,
        ] {
            assert!(!answers(&set(&[c, Category::Injection])), "{c:?}");
        }
    }
}
