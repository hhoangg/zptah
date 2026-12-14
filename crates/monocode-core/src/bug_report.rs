//! "Report a bug": builds one redacted report from what the user typed and what the app knows,
//! and turns it into the two things the apps send it with: a prefilled GitHub issue URL and a
//! message for a Mono's chat.
//!
//! Everything that leaves this module is already scrubbed (tokens, URL userinfo, e-mail
//! addresses, the user's home folder), so a caller cannot forget to redact. The GitHub repository
//! is public: the report carries no file contents, only the version, the platform, the screen
//! name, the description and a short tail of the app's own warnings. The web app has its own
//! redactor with the same test vectors (`web/app/src/features/bugReport/redact.ts`).
use std::sync::OnceLock;

/// The public repository the issue form lives in.
pub const ISSUES_URL: &str = "https://github.com/hhoangg/zptah/issues/new";
/// Shown next to the GitHub destination.
pub const PUBLIC_WARNING: &str = "GitHub issues on hhoangg/zptah are public. Check the report for anything private (project names, file paths, customer data) before you submit.";
/// The most log text a report carries.
pub const MAX_LOG_BYTES: usize = 6 * 1024;
/// GitHub refuses a very long URL; stay well below its limit.
const MAX_URL_BYTES: usize = 6_500;
const MASK: &str = "[redacted]";

/// What the app knows when the user opens the dialog.
#[derive(Clone, Debug, Default)]
pub struct ReportInput<'a> {
    pub app_version: &'a str,
    /// `macOS`, `Linux`, `Windows`, or `Web` for the PWA.
    pub os: &'a str,
    pub os_version: &'a str,
    /// The screen the user was on, for example `Settings > Appearance`.
    pub screen: &'a str,
    /// What the user typed.
    pub description: &'a str,
    /// Recent warnings and errors, newest last. Any length; the tail is kept.
    pub logs: &'a str,
    /// The user's home folder, replaced by `~` wherever it appears.
    pub home: Option<&'a str>,
}

/// A scrubbed report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BugReport {
    version: String,
    os: String,
    os_version: String,
    screen: String,
    description: String,
    logs: String,
}

impl BugReport {
    pub fn compose(input: &ReportInput<'_>) -> Self {
        let clean = |text: &str| scrub(text, input.home);
        Self {
            version: one_line(&clean(input.app_version)),
            os: one_line(&clean(input.os)),
            os_version: one_line(&clean(input.os_version)),
            screen: one_line(&clean(input.screen)),
            description: clean(input.description).trim().to_string(),
            logs: tail(&clean(input.logs), MAX_LOG_BYTES),
        }
    }

    /// The issue title: the first line of the description.
    pub fn title(&self) -> String {
        let first = self.description.lines().next().unwrap_or("").trim();
        let first = if first.is_empty() {
            "Bug report"
        } else {
            first
        };
        format!("[Bug] {}", head(first, 80))
    }

    /// The whole report as Markdown, for the clipboard, the preview and the Mono message.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "{}\n\n**Version:** {}\n**Platform:** {} {}\n",
            or_none(&self.description),
            or_none(&self.version),
            or_none(&self.os),
            self.os_version
        );
        if !self.screen.is_empty() {
            out.push_str(&format!("**Screen:** {}\n", self.screen));
        }
        if !self.logs.is_empty() {
            out.push_str(&format!(
                "\n**Recent log lines**\n```text\n{}\n```\n",
                self.logs
            ));
        }
        out
    }

    /// The message a Mono gets: the report and what to do with it.
    pub fn mono_message(&self) -> String {
        format!(
            "I hit a bug in zptah. Please find the cause in the code and fix it, or tell me what is needed to reproduce it.\n\n{}",
            self.markdown()
        )
    }

    /// The prefilled issue form (`bug_report.yml`). Long logs are cut from the front (the newest
    /// lines stay) until the URL fits; the full report is for the clipboard.
    pub fn github_url(&self) -> String {
        let mut logs = self.logs.clone();
        loop {
            let url = self.issue_url(&logs);
            if url.len() <= MAX_URL_BYTES || logs.is_empty() {
                return url;
            }
            let keep = logs.len() / 2;
            logs = tail(&logs, keep);
        }
    }

    fn issue_url(&self, logs: &str) -> String {
        let mut url = url::Url::parse(ISSUES_URL).expect("issues url");
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("template", "bug_report.yml");
            query.append_pair("title", &self.title());
            if !self.version.is_empty() {
                query.append_pair("version", &self.version);
            }
            // The form's dropdown only knows the desktop systems.
            if matches!(self.os.as_str(), "macOS" | "Linux" | "Windows") {
                query.append_pair("os", &self.os);
            }
            if !self.os_version.is_empty() {
                query.append_pair("os-version", &self.os_version);
            }
            query.append_pair("actual", &self.description);
            let mut context = String::new();
            if !self.screen.is_empty() {
                context.push_str(&format!("Screen: {}\n", self.screen));
            }
            context.push_str(logs);
            if !context.is_empty() {
                query.append_pair("logs", &context);
            }
        }
        url.into()
    }
}

/// Removes anything that should not leave the machine from `text`: tokens and passwords, secret
/// query values, e-mail addresses and home folders. A home folder is found by pattern
/// (`/Users/<name>`, `/home/<name>`, `<drive>:\Users\<name>`), so another user's folder, a path in
/// a log from a sandbox and a Windows path (where `HOME` is usually unset) are hidden too, plus
/// the literal `home` when it is known (it may hold spaces or sit elsewhere).
pub fn scrub(text: &str, home: Option<&str>) -> String {
    struct Patterns {
        email: regex::Regex,
        query: regex::Regex,
        home: regex::Regex,
    }
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    let p = PATTERNS.get_or_init(|| Patterns {
        email: regex::Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
            .expect("email pattern"),
        // Same pattern as `SECRET_QUERY` in web/app/src/features/bugReport/redact.ts.
        query: regex::Regex::new(
            r"(?i)([?&][A-Za-z0-9_-]*(?:token|key|code|ticket|secret|passw(?:or)?d|auth|invite|sig)[A-Za-z0-9_-]*=)[^&\s#]+",
        )
        .expect("query pattern"),
        // Same pattern as `HOME` in redact.ts. Doubled separators cover paths escaped in JSON.
        home: regex::Regex::new(r#"(?:/Users/|/home/|[A-Za-z]:[\\/]+Users[\\/]+)[^/\\\s"]+"#)
            .expect("home pattern"),
    });
    let mut out = p
        .query
        .replace_all(text, format!("${{1}}{MASK}"))
        .into_owned();
    out = crate::sandboxes::redact(&out);
    if let Some(home) = home
        .map(|h| h.trim_end_matches(['/', '\\']))
        .filter(|h| h.len() > 1)
    {
        out = out.replace(home, "~");
    }
    out = p.home.replace_all(&out, "~").into_owned();
    p.email.replace_all(&out, MASK).into_owned()
}

/// The last `max` bytes of `text`, starting at a line start when one is close.
pub fn tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let cut = &text[start..];
    match cut.find('\n') {
        Some(newline) if newline + 1 < cut.len() => cut[newline + 1..].to_string(),
        _ => cut.to_string(),
    }
}

fn head(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn or_none(text: &str) -> &str {
    if text.is_empty() {
        "(not given)"
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fake credentials, built so no realistic token sits in the source.
    fn github_token() -> String {
        format!("{}{}", "ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8")
    }

    fn input<'a>(description: &'a str, logs: &'a str) -> ReportInput<'a> {
        ReportInput {
            app_version: "0.9.1",
            os: "macOS",
            os_version: "15.5",
            screen: "Settings > Appearance",
            description,
            logs,
            home: Some("/Users/ada"),
        }
    }

    #[test]
    fn a_token_in_the_logs_or_the_description_never_reaches_any_output() {
        let token = github_token();
        let logs = format!(
            "WARN clone failed https://ada:{token}@github.com/x/y\nAuthorization: Bearer {token}"
        );
        let report = BugReport::compose(&input(&format!("it broke, my token is {token}"), &logs));
        for out in [
            report.markdown(),
            report.mono_message(),
            report.github_url(),
            report.title(),
        ] {
            assert!(!out.contains(&token), "token leaked in: {out}");
            assert!(!out.contains("a1B2c3D4"), "token body leaked in: {out}");
        }
    }

    #[derive(serde::Deserialize)]
    struct Vector {
        name: String,
        input: String,
        #[serde(default)]
        present: Vec<String>,
        #[serde(default)]
        absent: Vec<String>,
        #[serde(default)]
        unchanged: bool,
    }

    /// The vectors the web redactor runs too (`redact.test.ts`), so the two cannot drift apart.
    #[test]
    fn the_shared_redaction_vectors_hold() {
        #[derive(serde::Deserialize)]
        struct File {
            vectors: Vec<Vector>,
        }
        let file: File = serde_json::from_str(include_str!(
            "../../../web/app/src/features/bugReport/redaction-vectors.json"
        ))
        .expect("vectors parse");
        let token = github_token();
        // `home` stays unset: Windows has no `HOME`, and the pattern must work without it.
        for vector in file.vectors {
            let input = vector.input.replace("{TOKEN}", &token);
            let out = scrub(&input, None);
            for text in &vector.present {
                assert!(
                    out.contains(text),
                    "{}: lost {text:?} in {out:?}",
                    vector.name
                );
            }
            for text in &vector.absent {
                let text = text.replace("{TOKEN}", &token);
                assert!(
                    !out.contains(&text),
                    "{}: leaked {text:?} in {out:?}",
                    vector.name
                );
            }
            if vector.unchanged {
                assert_eq!(out, input, "{}", vector.name);
            }
        }
    }

    #[test]
    fn another_users_folder_is_hidden_even_when_home_is_known() {
        let out = scrub(
            "a /Users/ada/x b /home/bob/y c C:\\Users\\Eve\\z",
            Some("/Users/ada"),
        );
        assert_eq!(out, "a ~/x b ~/y c ~\\z");
    }

    #[test]
    fn a_home_folder_with_a_space_is_hidden_by_its_literal_path() {
        let out = scrub(
            "open C:\\Users\\Ada Lovelace\\x",
            Some("C:\\Users\\Ada Lovelace"),
        );
        assert_eq!(out, "open ~\\x");
    }

    #[test]
    fn the_home_folder_and_email_addresses_are_hidden() {
        let logs =
            "ERROR cannot read /Users/ada/Code/secret-client/app.rs\nsigned in as ada@example.com";
        let report = BugReport::compose(&input("crash", logs));
        let text = report.markdown();
        assert!(text.contains("~/Code/secret-client/app.rs"));
        assert!(!text.contains("/Users/ada"));
        assert!(!text.contains("ada@example.com"));
    }

    #[test]
    fn the_report_lists_version_platform_screen_and_description() {
        let text = BugReport::compose(&input("The sidebar is empty", "")).markdown();
        assert!(text.starts_with("The sidebar is empty"));
        assert!(text.contains("**Version:** 0.9.1"));
        assert!(text.contains("**Platform:** macOS 15.5"));
        assert!(text.contains("**Screen:** Settings > Appearance"));
        assert!(!text.contains("Recent log lines"), "no logs, no section");
    }

    #[test]
    fn only_the_newest_log_lines_are_kept() {
        let logs: String = (0..2000).map(|n| format!("WARN line {n:04}\n")).collect();
        let report = BugReport::compose(&input("x", &logs));
        let text = report.markdown();
        assert!(text.contains("line 1999"));
        assert!(!text.contains("line 0000"));
        assert!(text.len() < MAX_LOG_BYTES + 1024);
    }

    #[test]
    fn the_github_url_fits_and_prefills_the_bug_form() {
        let logs: String = (0..5000)
            .map(|n| format!("WARN something odd happened {n}\n"))
            .collect();
        let url = BugReport::compose(&input("Sidebar is empty\nmore detail", &logs)).github_url();
        assert!(
            url.starts_with("https://github.com/hhoangg/zptah/issues/new?template=bug_report.yml")
        );
        assert!(url.len() <= 6_500, "url is {} bytes", url.len());
        let parsed = url::Url::parse(&url).unwrap();
        let get = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        assert_eq!(get("title").as_deref(), Some("[Bug] Sidebar is empty"));
        assert_eq!(get("version").as_deref(), Some("0.9.1"));
        assert_eq!(get("os").as_deref(), Some("macOS"));
        assert!(
            get("logs").unwrap().contains("something odd happened 4999"),
            "the newest lines survive the cut"
        );
    }

    #[test]
    fn a_web_report_leaves_the_desktop_only_os_dropdown_unset() {
        let mut web = input("x", "");
        web.os = "Web";
        let url = BugReport::compose(&web).github_url();
        assert!(!url.contains("&os="));
    }

    #[test]
    fn the_mono_message_asks_for_a_fix_and_carries_the_report() {
        let message = BugReport::compose(&input("Sidebar is empty", "")).mono_message();
        assert!(message.contains("fix it"));
        assert!(message.contains("Sidebar is empty"));
    }

    #[test]
    fn an_empty_description_still_gets_a_title() {
        assert_eq!(
            BugReport::compose(&input("  ", "")).title(),
            "[Bug] Bug report"
        );
    }
}
