//! A Mono's browser as a paired device may read it (`browser` of `mono.profile`): whether it is on,
//! the Ardia profile's name, the trust level, the origin rules and the latest audit rows. Read only:
//! nothing here is an input, and the browser stays configured on the computer (H-03, G4).
//!
//! What it never carries: the Ardia profile id or any path, the bearer token, secrets, query strings
//! or fragments of an address, or the path of a page (an activity row names its site only).
use super::{AuditEntry, MonoBrowser};
use serde_json::{json, Value};

/// The most origins of each list sent; the counts are always the full numbers.
pub const MAX_ORIGINS: usize = 50;
/// The most activity rows sent (the desktop's own Activity card shows as many).
pub const MAX_ACTIVITY: usize = 20;
const MAX_TEXT: usize = 120;

/// Text the web shows as plain text: no control characters, white space collapsed, cut short.
fn clean(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !c.is_control()));
        if out.chars().count() >= max {
            break;
        }
    }
    out.chars().take(max).collect()
}

/// `https://host[:port]` of a stored address, or an empty string when it does not parse. The path,
/// query and fragment are dropped: even a logged path can hold an id or a token.
fn site(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .map(|u| u.origin().ascii_serialization())
        .unwrap_or_default()
}

/// The status of a Mono's browser. `browser` is `None` for a Mono that never set one up.
/// `rows` are the audit rows, newest first.
pub fn remote_status(browser: Option<&MonoBrowser>, rows: &[AuditEntry]) -> Value {
    let default = MonoBrowser::default();
    let browser = browser.unwrap_or(&default);
    let profile = clean(&browser.ardia_profile_name, 80);
    let origins = |list: &[String]| -> Vec<String> {
        list.iter()
            .map(|origin| site(origin))
            .filter(|origin| !origin.is_empty())
            .take(MAX_ORIGINS)
            .collect()
    };
    json!({
        "enabled": browser.active(),
        // The name the user gave it, never the id. Empty when none is chosen yet.
        "profile": (!profile.is_empty() && browser.active()).then_some(profile),
        "trust": browser.trust.id(),
        "trustLabel": browser.trust.label(),
        "blockedOrigins": origins(&browser.blocked_origins),
        "allowedOrigins": origins(&browser.allowed_origins),
        "blockedCount": browser.blocked_origins.len(),
        "allowedCount": browser.allowed_origins.len(),
        // Normalized patterns (`dev_passwords`): no path, query or secret.
        "devPasswordOrigins": browser.dev_password_origins.iter().take(MAX_ORIGINS).collect::<Vec<_>>(),
        "activity": rows
            .iter()
            .take(MAX_ACTIVITY)
            .map(|row| json!({
                "at": row.ts_ms,
                "tool": clean(&row.tool, 60),
                "summary": clean(&row.summary, MAX_TEXT),
                "site": site(&row.url),
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mono::browser::BrowserLevel;

    fn row(tool: &str, url: &str, summary: &str) -> AuditEntry {
        AuditEntry {
            ts_ms: 7,
            session_id: 3,
            tool: tool.into(),
            url: url.into(),
            summary: summary.into(),
        }
    }

    fn setting() -> MonoBrowser {
        MonoBrowser {
            enabled: true,
            ardia_profile: "p-secretid-9".into(),
            ardia_profile_name: "Work".into(),
            blocked_origins: vec!["https://bank.example".into()],
            allowed_origins: vec!["https://a.example".into(), "https://b.example:8443".into()],
            trust: BrowserLevel::FullAuto,
            site: Default::default(),
            dev_password_origins: vec![],
        }
    }

    #[test]
    fn a_mono_without_a_browser_reads_as_off() {
        let status = remote_status(None, &[]);
        assert_eq!(status["enabled"], false);
        assert_eq!(status["profile"], Value::Null);
        assert_eq!(status["trust"], "act");
        assert_eq!(status["blockedCount"], 0);
        assert_eq!(status["activity"], json!([]));
    }

    #[test]
    fn it_reports_the_setting_and_never_the_profile_id() {
        let status = remote_status(Some(&setting()), &[]);
        assert_eq!(status["enabled"], true);
        assert_eq!(status["profile"], "Work");
        assert_eq!(status["trust"], "full-auto");
        assert_eq!(status["trustLabel"], "Full auto");
        assert_eq!(status["blockedOrigins"], json!(["https://bank.example"]));
        assert_eq!(status["allowedCount"], 2);
        assert!(!status.to_string().contains("p-secretid-9"));
        let keys: Vec<&str> = status
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(!keys
            .iter()
            .any(|k| k.contains("rofileId") || *k == "ardiaProfile"));
    }

    #[test]
    fn a_browser_with_no_saved_profile_is_not_on() {
        let mut browser = setting();
        browser.ardia_profile.clear();
        browser.ardia_profile_name = "Ghost".into();
        let status = remote_status(Some(&browser), &[]);
        assert_eq!(status["enabled"], false);
        assert_eq!(status["profile"], Value::Null);
    }

    #[test]
    fn activity_names_the_site_only_and_never_a_query_path_or_token() {
        let rows = [
            row(
                "browser_navigate",
                "https://shop.example/orders/4242/pay?token=abc123#frag",
                "navigate",
            ),
            row("browser_click", "not a url", "click Buy\u{7}\nnow"),
            row(
                "browser_file_upload",
                "file:///Users/me/secret.txt",
                "upload file",
            ),
        ];
        let status = remote_status(Some(&setting()), &rows);
        let text = status.to_string();
        for leak in [
            "abc123",
            "frag",
            "4242",
            "/Users/me",
            "secret.txt",
            "orders",
        ] {
            assert!(!text.contains(leak), "{leak} leaked: {text}");
        }
        let activity = status["activity"].as_array().unwrap();
        assert_eq!(activity[0]["site"], "https://shop.example");
        assert_eq!(activity[1]["site"], "");
        assert_eq!(activity[1]["summary"], "click Buy now");
        assert_eq!(activity[2]["site"], "");
    }

    #[test]
    fn lists_and_activity_are_capped_but_counts_are_whole() {
        let mut browser = setting();
        browser.blocked_origins = (0..80).map(|n| format!("https://h{n}.example")).collect();
        let rows: Vec<AuditEntry> = (0..40)
            .map(|n| row("t", "https://a.example/x", &format!("s{n}")))
            .collect();
        let status = remote_status(Some(&browser), &rows);
        assert_eq!(
            status["blockedOrigins"].as_array().unwrap().len(),
            MAX_ORIGINS
        );
        assert_eq!(status["blockedCount"], 80);
        assert_eq!(status["activity"].as_array().unwrap().len(), MAX_ACTIVITY);
    }

    #[test]
    fn long_text_is_cut() {
        let long = "word ".repeat(100);
        let status = remote_status(Some(&setting()), &[row("t", "https://a.example", &long)]);
        assert!(
            status["activity"][0]["summary"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= MAX_TEXT
        );
    }
}
