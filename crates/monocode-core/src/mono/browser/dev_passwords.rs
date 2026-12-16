//! The development sites where a Mono may type a password (#316): a per-Mono list the user sets
//! (Settings > Browser on the desktop, the browser setup on the PWA behind its confirm), empty by
//! default. Only on a page whose address matches an entry may the Mono type into a password field;
//! one-time codes and recovery codes stay refused everywhere, and every such fill is written to the
//! Mono's action log. The Mono can never change the list.
//!
//! An entry is one of:
//! * an origin, `https://staging.example.com` or `http://localhost:3000`;
//! * an origin with any port, `http://localhost:*`;
//! * a host suffix, `*.test` or `*.staging.example.com`: any http or https page on a host that ends
//!   with it (the suffix itself included), on any port.

/// The most entries a Mono keeps.
pub const MAX: usize = 20;

const BAD: &str =
    "Enter a development site such as http://localhost:*, *.test or https://staging.example.com";

/// One entry, checked and written the one way it is kept.
pub fn normalize(input: &str) -> Result<String, String> {
    let text = input.trim().to_lowercase();
    if text.is_empty()
        || text.len() > 200
        || text.contains(char::is_whitespace)
        || text.contains(';')
    {
        return Err(BAD.into());
    }
    if let Some(suffix) = text.strip_prefix("*.") {
        return host_suffix(suffix).map(|s| format!("*.{s}"));
    }
    let (with_scheme, any_port) = match text.strip_suffix(":*") {
        Some(rest) => (rest.to_owned(), true),
        None => (text.clone(), false),
    };
    if with_scheme.contains('*') {
        return Err(BAD.into());
    }
    let with_scheme = if with_scheme.contains("://") {
        with_scheme
    } else {
        format!("https://{with_scheme}")
    };
    let url = url::Url::parse(&with_scheme).map_err(|_| BAD.to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(BAD.into());
    }
    if any_port {
        if url.port().is_some() {
            return Err(BAD.into());
        }
        Ok(format!(
            "{}://{}:*",
            url.scheme(),
            url.host_str().unwrap_or_default()
        ))
    } else {
        Ok(url.origin().ascii_serialization())
    }
}

/// A host suffix: dot-separated labels of letters, digits and `-`.
fn host_suffix(suffix: &str) -> Result<String, String> {
    let ok = !suffix.is_empty()
        && suffix.split('.').all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    if ok {
        Ok(suffix.to_owned())
    } else {
        Err(BAD.into())
    }
}

/// The entries kept: valid, once each, at most [`MAX`].
pub fn normalize_list(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in list {
        if let Ok(entry) = normalize(entry) {
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    out.truncate(MAX);
    out
}

/// The entry of `list` that allows a password on `page`, if one does.
pub fn allowing<'a>(list: &'a [String], page: &str) -> Option<&'a str> {
    let url = url::Url::parse(page).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_lowercase();
    let origin = url.origin().ascii_serialization();
    list.iter().map(String::as_str).find(|entry| {
        if let Some(suffix) = entry.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else if let Some(base) = entry.strip_suffix(":*") {
            base.split_once("://")
                .is_some_and(|(scheme, h)| scheme == url.scheme() && h == host)
        } else {
            *entry == origin
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_normalized_and_bad_ones_refused() {
        assert_eq!(
            normalize(" http://localhost:* ").unwrap(),
            "http://localhost:*"
        );
        assert_eq!(normalize("*.Test").unwrap(), "*.test");
        assert_eq!(
            normalize("staging.example.com").unwrap(),
            "https://staging.example.com"
        );
        assert_eq!(
            normalize("http://localhost:3000/").unwrap(),
            "http://localhost:3000"
        );
        for bad in [
            "",
            "*",
            "*.",
            "ftp://x.test",
            "https://*.example.com",
            "https://a.test/login",
            "https://user:pw@a.test",
            "http://localhost:3000:*",
            "*.ex ample",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
        let list = normalize_list(&[
            "*.test".into(),
            "*.TEST".into(),
            "nope nope".into(),
            "http://localhost:*".into(),
        ]);
        assert_eq!(list, vec!["*.test", "http://localhost:*"]);
    }

    #[test]
    fn a_page_is_allowed_only_by_a_matching_entry() {
        let list = normalize_list(&[
            "http://localhost:*".into(),
            "*.test".into(),
            "https://staging.example.com".into(),
        ]);
        for page in [
            "http://localhost:5173/login",
            "http://localhost/",
            "https://app.test/sign-in",
            "http://test/",
            "https://staging.example.com/auth",
        ] {
            assert!(allowing(&list, page).is_some(), "{page}");
        }
        for page in [
            "https://localhost:5173/login",
            "https://example.com/login",
            "https://app.test.evil.com/",
            "https://staging.example.com:8443/",
            "https://evilstaging.example.com/",
            "file:///tmp/a.test",
        ] {
            assert!(allowing(&list, page).is_none(), "{page}");
        }
        assert!(allowing(&[], "http://localhost:5173/").is_none());
    }
}
