//! The notification rules kept in `Preferences`: project identity, mutes and per-category
//! switches. The Settings page that edits them stays in `settings`.
use super::Preferences;
use monocode_core::files::looks_like_project;
use serde_json::{Value, json};

pub const CATEGORIES: [(&str, &str); 5] = [
    ("pullRequests", "Pull requests / Merge requests"),
    ("issues", "Issues and Linear tasks"),
    ("agentFinished", "Agent finished"),
    ("agentInput", "Agent approvals and questions"),
    ("reminders", "Reminders"),
];
pub fn path_key(path: &str) -> String {
    let windows =
        path.as_bytes().get(1) == Some(&b':') || path.starts_with("\\\\") || path.starts_with("//");
    let normalized = if windows || cfg!(target_os = "windows") {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let normalized = normalized.trim_end_matches('/');
    if normalized.is_empty() {
        return "/".into();
    }
    if windows {
        normalized.to_lowercase()
    } else {
        normalized.into()
    }
}
pub fn valid_project(p: &Value) -> bool {
    ["id", "name", "detail"]
        .iter()
        .all(|key| p[*key].is_string())
        && p["kind"].as_str().is_some_and(|kind| {
            ["repository", "local", "linear", "jira", "clickup"].contains(&kind)
        })
        && p["paths"]
            .as_array()
            .is_some_and(|paths| paths.iter().all(Value::is_string))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectRule {
    pub enabled: bool,
    /// Last suppressed millisecond. A scheduled mute expires at its deadline.
    pub after: u64,
}

impl Default for ProjectRule {
    fn default() -> Self {
        Self {
            enabled: true,
            after: 0,
        }
    }
}

impl ProjectRule {
    /// Read the exact React preference schema, including indefinite null mutes.
    /// Invalid fields are ignored, as in loadNotificationPreferences.
    pub fn from_preferences(preferences: &Value, project: &str, category: &str) -> Self {
        let preference = &preferences[project];
        // A project with no saved choice has every category off; saving any choice creates the
        // entry (see `saved_entry`), so a saved project keeps exactly what it chose.
        if !preference.is_object() {
            return Self {
                enabled: false,
                after: 0,
            };
        }
        let disabled = preference["disabled"]
            .as_array()
            .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(category)));
        Self {
            enabled: preference.get("mutedUntil") != Some(&Value::Null) && !disabled,
            after: timestamp(&preference["resumedAt"])
                .max(timestamp(&preference["mutedUntil"]).saturating_sub(1))
                .max(timestamp(&preference["enabledAfter"][category])),
        }
    }

    pub fn allows(self, occurred_at: u64, now: u64) -> bool {
        self.enabled && now > self.after && occurred_at > self.after
    }
}

/// The first saved choice of a project: every category off, so a change to one category does not
/// switch the others on.
fn saved_entry() -> Value {
    json!({"disabled": CATEGORIES.map(|(category, _)| category)})
}

fn timestamp(value: &Value) -> u64 {
    value
        .as_f64()
        .filter(|number| number.is_finite() && *number >= 0.0)
        .map(|number| number.min(u64::MAX as f64) as u64)
        .unwrap_or(0)
}

impl Preferences {
    pub fn known_notification_project_id(&self, cwd: &str) -> Option<String> {
        if !looks_like_project(cwd) {
            return None;
        }
        let key = path_key(cwd);
        self.notification_projects
            .as_array()
            .into_iter()
            .flatten()
            .find(|project| {
                valid_project(project)
                    && project["paths"].as_array().is_some_and(|paths| {
                        paths
                            .iter()
                            .any(|p| p.as_str().is_some_and(|p| path_key(p) == key))
                    })
            })
            .and_then(|project| project["id"].as_str())
            .map(str::to_owned)
            .or_else(|| Some(format!("local:{key}")))
    }
    /// None means muted until manually resumed. Time is milliseconds since epoch.
    pub fn mute_notification_project(&mut self, cwd: &str, until: Option<u64>) {
        if let Some(id) = self.known_notification_project_id(cwd) {
            self.mute_projects(
                &[id],
                Some(until.map_or(Value::Null, |at| json!(at))),
                monocode_core::time::now_ms(),
            );
        }
    }
    pub fn resume_notification_project(&mut self, cwd: &str) {
        if let Some(id) = self.known_notification_project_id(cwd) {
            self.mute_projects(&[id], None, monocode_core::time::now_ms());
        }
    }
    pub fn allows_project_notification(
        &self,
        cwd: &str,
        category: &str,
        occurred_at: Option<u64>,
        now: u64,
    ) -> bool {
        self.known_notification_project_id(cwd)
            .is_some_and(|id| self.allows_notification_project(&id, category, occurred_at, now))
    }
    pub fn allows_notification_project(
        &self,
        id: &str,
        category: &str,
        occurred_at: Option<u64>,
        now: u64,
    ) -> bool {
        let rule = ProjectRule::from_preferences(&self.project_notifications, id, category);
        rule.allows(occurred_at.unwrap_or(now), now)
    }
    /// How many of the times notification rules switch at (mutes ending,
    /// resumes, categories enabled) are at or before `now`. A change means
    /// some rule now answers differently.
    pub fn notification_times_passed(&self, now: u64) -> usize {
        let passed = |value: &Value| value.as_f64().is_some_and(|at| at <= now as f64);
        self.project_notifications
            .as_object()
            .into_iter()
            .flat_map(|map| map.values())
            .map(|p| {
                let enabled = p["enabledAfter"]
                    .as_object()
                    .map_or(0, |map| map.values().filter(|at| passed(at)).count());
                usize::from(passed(&p["mutedUntil"]))
                    + usize::from(passed(&p["resumedAt"]))
                    + enabled
            })
            .sum()
    }
    /// Whether `category` is on for the project: off when nothing was saved for it, otherwise
    /// every category not listed in its `disabled` array.
    pub fn notification_category_enabled(&self, id: &str, category: &str) -> bool {
        let p = &self.project_notifications[id];
        p.is_object()
            && !p["disabled"]
                .as_array()
                .is_some_and(|values| values.iter().any(|v| v.as_str() == Some(category)))
    }
    pub fn project_muted(&self, id: &str, now: u64) -> bool {
        let p = &self.project_notifications[id];
        p.get("mutedUntil") == Some(&Value::Null)
            || p["mutedUntil"].as_u64().is_some_and(|at| at > now)
    }
    pub fn mute_projects(&mut self, ids: &[String], until: Option<Value>, now: u64) {
        if !self.project_notifications.is_object() {
            self.project_notifications = json!({});
        }
        for id in ids {
            let p = &mut self.project_notifications[id];
            if !p.is_object() {
                *p = saved_entry();
            }
            if let Some(until) = &until {
                p["mutedUntil"] = until.clone();
            } else if p.get("mutedUntil").is_some() {
                p.as_object_mut().unwrap().remove("mutedUntil");
                p["resumedAt"] = json!(now);
            }
        }
    }
    pub fn set_category(&mut self, id: &str, category: &str, enabled: bool, now: u64) {
        if !self.project_notifications.is_object() {
            self.project_notifications = json!({});
        }
        let p = &mut self.project_notifications[id];
        if !p.is_object() {
            *p = saved_entry();
        }
        let mut disabled: Vec<_> = p["disabled"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|id| CATEGORIES.iter().any(|(cat, _)| id == cat))
            .map(str::to_owned)
            .collect();
        let was_disabled = disabled.iter().any(|id| id == category);
        disabled.retain(|id| id != category);
        if !enabled {
            disabled.push(category.to_owned());
        }
        if enabled && was_disabled {
            if !p["enabledAfter"].is_object() {
                p["enabledAfter"] = json!({});
            }
            p["enabledAfter"][category] = json!(now);
        }
        p["disabled"] = json!(disabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/work/app";

    fn prefs(saved: Value) -> Preferences {
        Preferences {
            project_notifications: saved,
            ..Preferences::default()
        }
    }

    #[test]
    fn project_without_saved_choice_has_every_category_off() {
        let prefs = prefs(json!({}));
        for (category, _) in CATEGORIES {
            assert!(!prefs.allows_notification_project("p", category, None, 10));
            assert!(!prefs.notification_category_enabled("p", category));
        }
        assert!(!prefs.allows_project_notification(DIR, "agentFinished", None, 10));
    }

    #[test]
    fn saved_choices_are_kept() {
        let prefs = prefs(json!({
            "p": {"disabled": ["issues"]},
            "all": {"disabled": []},
            "muted": {"disabled": [], "mutedUntil": null}
        }));
        assert!(prefs.allows_notification_project("p", "agentFinished", None, 10));
        assert!(!prefs.allows_notification_project("p", "issues", None, 10));
        assert!(prefs.allows_notification_project("all", "issues", None, 10));
        assert!(!prefs.allows_notification_project("muted", "issues", None, 10));
        assert!(prefs.notification_category_enabled("p", "reminders"));
        assert!(!prefs.notification_category_enabled("p", "issues"));
    }

    #[test]
    fn first_saved_choice_turns_on_only_that_category() {
        let mut prefs = prefs(json!({}));
        prefs.set_category("p", "reminders", true, 5);
        assert!(prefs.notification_category_enabled("p", "reminders"));
        assert!(!prefs.notification_category_enabled("p", "agentFinished"));
        let mut muted = self::prefs(json!({}));
        muted.mute_projects(&["q".into()], Some(json!(null)), 5);
        assert!(!muted.notification_category_enabled("q", "reminders"));
    }
}
