//! The notification rules kept in `Preferences`: project identity, mutes and per-category
//! switches. The Settings page that edits them stays in `settings`.
use super::Preferences;
use monocode_core::files::looks_like_project;
use serde_json::{Value, json};
#[cfg(not(test))]
use std::sync::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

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
    ///
    /// A project with no saved choice follows the app's own notification setting (`app_on`) for
    /// every category the Settings page lists: on when the app's notifications are on, off when
    /// they are off. Saving any choice creates the entry (see `saved_entry`), so a saved project
    /// keeps exactly what it chose. A category with no switch there (`monoMessages`, already
    /// gated by the Mono's own notify-on-delivery switch) is not part of that default and stays on.
    pub fn from_preferences(
        preferences: &Value,
        project: &str,
        category: &str,
        app_on: bool,
    ) -> Self {
        let preference = &preferences[project];
        if !preference.is_object() {
            return Self {
                enabled: app_on || !is_listed_category(category),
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

/// Whether Settings offers a switch for `category`.
fn is_listed_category(category: &str) -> bool {
    CATEGORIES.iter().any(|(listed, _)| *listed == category)
}

/// The main working copy of a linked git worktree at `cwd` (a `.git` file naming
/// `<main>/.git/worktrees/<name>`), read lexically so the id matches the paths the project
/// list stores. None for a normal folder or a worktree whose folder is gone.
fn linked_worktree_main(cwd: &str) -> Option<String> {
    let dot_git = std::path::Path::new(cwd).join(".git");
    if !std::fs::symlink_metadata(&dot_git).ok()?.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = std::path::Path::new(text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim());
    let admin = if gitdir.is_absolute() {
        gitdir.to_path_buf()
    } else {
        normalize(&std::path::Path::new(cwd).join(gitdir))
    };
    let worktrees = admin
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "worktrees"))?;
    let common = worktrees
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == ".git"))?;
    Some(common.parent()?.to_string_lossy().into_owned())
}

/// How long a folder's worktree answer is kept. Short, so a worktree made or removed after the
/// first look is noticed soon; long enough that a render loop does not read the disk each frame.
const WORKTREE_CACHE_TTL: Duration = Duration::from_secs(30);
const WORKTREE_CACHE_MAX: usize = 512;

/// Answers of `linked_worktree_main` per folder, so the render path reads `.git` once per
/// interval and not on every frame.
#[derive(Default)]
struct WorktreeCache {
    seen: HashMap<String, (Instant, Option<String>)>,
}

impl WorktreeCache {
    fn get(
        &mut self,
        cwd: &str,
        now: Instant,
        read: impl FnOnce(&str) -> Option<String>,
    ) -> Option<String> {
        if let Some((at, main)) = self.seen.get(cwd)
            && now.saturating_duration_since(*at) < WORKTREE_CACHE_TTL
        {
            return main.clone();
        }
        let main = read(cwd);
        if self.seen.len() >= WORKTREE_CACHE_MAX {
            self.seen.clear();
        }
        self.seen.insert(cwd.to_owned(), (now, main.clone()));
        main
    }
}

#[cfg(not(test))]
fn worktree_main(cwd: &str) -> Option<String> {
    static CACHE: Mutex<Option<WorktreeCache>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .get_or_insert_with(WorktreeCache::default)
        .get(cwd, Instant::now(), linked_worktree_main)
}

/// Tests change the files under a path between lookups, so they read the disk every time; the
/// cache itself is tested through `WorktreeCache`.
#[cfg(test)]
fn worktree_main(cwd: &str) -> Option<String> {
    linked_worktree_main(cwd)
}

/// `path` without `.` and `..` components, resolved lexically (the folder may be gone, so no
/// canonicalize): git 2.48 and later can write a relative `gitdir:` such as `../app/.git/worktrees/x`.
fn normalize(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The first saved choice of a project: what the project showed until now, so a change to one
/// category does not flip the others. That is every category on while the app's notifications
/// are on, and every category off while they are off.
fn saved_entry(app_on: bool) -> Value {
    if app_on {
        json!({"disabled": []})
    } else {
        json!({"disabled": CATEGORIES.map(|(category, _)| category)})
    }
}

fn timestamp(value: &Value) -> u64 {
    value
        .as_f64()
        .filter(|number| number.is_finite() && *number >= 0.0)
        .map(|number| number.min(u64::MAX as f64) as u64)
        .unwrap_or(0)
}

impl Preferences {
    /// The project a folder belongs to. A linked git worktree (for example an agent's temporary
    /// `mc-native-<id>-<ts>` folder) belongs to the project of its main working copy, so a
    /// choice made for the project also covers the worktrees made from it.
    ///
    /// A folder that is itself a known project, or already has a saved entry of its own, keeps
    /// that project: the user added it, or chose its notifications, as its own.
    pub fn known_notification_project_id(&self, cwd: &str) -> Option<String> {
        if !looks_like_project(cwd) {
            return None;
        }
        let key = path_key(cwd);
        if let Some(id) = self.listed_project_id(&key) {
            return Some(id);
        }
        let own = format!("local:{key}");
        if self.project_notifications[&own].is_object() {
            return Some(own);
        }
        match worktree_main(cwd) {
            Some(main) => self.project_id_of_folder(&main),
            None => Some(own),
        }
    }
    fn listed_project_id(&self, key: &str) -> Option<String> {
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
    }
    fn project_id_of_folder(&self, cwd: &str) -> Option<String> {
        let key = path_key(cwd);
        self.listed_project_id(&key)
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
        let rule = ProjectRule::from_preferences(
            &self.project_notifications,
            id,
            category,
            self.notifications,
        );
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
    /// Whether `category` is on for the project: for a listed category with nothing saved, the
    /// app's own notification setting; otherwise every category not listed in its `disabled` array.
    pub fn notification_category_enabled(&self, id: &str, category: &str) -> bool {
        let p = &self.project_notifications[id];
        if !p.is_object() {
            return self.notifications || !is_listed_category(category);
        }
        !p["disabled"]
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
        let app_on = self.notifications;
        for id in ids {
            let p = &mut self.project_notifications[id];
            if !p.is_object() {
                *p = saved_entry(app_on);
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
        let app_on = self.notifications;
        let p = &mut self.project_notifications[id];
        if !p.is_object() {
            *p = saved_entry(app_on);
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

    fn prefs_app_on(saved: Value) -> Preferences {
        Preferences {
            notifications: true,
            ..prefs(saved)
        }
    }

    #[test]
    fn project_without_saved_choice_has_every_category_off_while_the_app_is_off() {
        let prefs = prefs(json!({}));
        for (category, _) in CATEGORIES {
            assert!(!prefs.allows_notification_project("p", category, None, 10));
            assert!(!prefs.notification_category_enabled("p", category));
        }
        assert!(!prefs.allows_project_notification(DIR, "agentFinished", None, 10));
    }

    #[test]
    fn project_without_saved_choice_follows_the_app_when_it_is_on() {
        let prefs = prefs_app_on(json!({}));
        for (category, _) in CATEGORIES {
            assert!(prefs.allows_notification_project("p", category, None, 10));
            assert!(prefs.notification_category_enabled("p", category));
        }
        assert!(prefs.allows_project_notification(DIR, "agentInput", None, 10));
        // A saved choice wins over the app default in both directions.
        let saved = self::prefs_app_on(json!({"p": {"disabled": ["agentInput"]}}));
        assert!(!saved.allows_notification_project("p", "agentInput", None, 10));
        assert!(saved.allows_notification_project("p", "reminders", None, 10));
        let saved_off = self::prefs(json!({"p": {"disabled": []}}));
        assert!(saved_off.allows_notification_project("p", "agentInput", None, 10));
    }

    #[test]
    fn first_saved_choice_while_the_app_is_on_keeps_the_other_categories_on() {
        let mut prefs = prefs_app_on(json!({}));
        prefs.set_category("p", "issues", false, 5);
        assert!(!prefs.notification_category_enabled("p", "issues"));
        assert!(prefs.notification_category_enabled("p", "agentInput"));
        let mut muted = self::prefs_app_on(json!({}));
        muted.mute_projects(&["q".into()], Some(json!(null)), 5);
        assert!(muted.notification_category_enabled("q", "agentInput"));
        assert!(!muted.allows_notification_project("q", "agentInput", None, 10));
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

    #[test]
    fn a_category_without_a_settings_switch_stays_on_for_a_project_with_no_saved_choice() {
        let prefs = prefs(json!({}));
        assert!(prefs.allows_notification_project("p", "monoMessages", None, 10));
        assert!(prefs.allows_project_notification(DIR, "monoMessages", None, 10));
        assert!(prefs.notification_category_enabled("p", "monoMessages"));
        // Muting or choosing a category writes the entry; it still lists only the visible ones.
        let mut saved = self::prefs(json!({}));
        saved.mute_projects(&["p".into()], None, 5);
        saved.set_category("p", "reminders", true, 6);
        assert!(saved.allows_notification_project("p", "monoMessages", None, 10));
        assert!(!saved.allows_notification_project("p", "agentInput", None, 10));
    }

    #[test]
    fn a_linked_worktree_belongs_to_the_project_of_its_main_working_copy() {
        let root =
            std::env::temp_dir().join(format!("zptah-notify-worktree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let main = root.join("app");
        let admin = main.join(".git/worktrees/mc-native-1-2");
        let worktree = root.join("worktrees/mc-native-1-2");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", admin.display()),
        )
        .unwrap();
        let main_path = main.to_string_lossy().into_owned();
        let worktree_path = worktree.to_string_lossy().into_owned();
        let mut prefs = prefs(json!({}));
        prefs.notification_projects = json!([{
            "id": "repo:app", "name": "app", "detail": "", "kind": "repository",
            "paths": [main_path]
        }]);
        assert_eq!(
            prefs
                .known_notification_project_id(&worktree_path)
                .as_deref(),
            Some("repo:app")
        );
        prefs.set_category("repo:app", "agentInput", true, 5);
        assert!(prefs.allows_project_notification(&worktree_path, "agentInput", None, 10));
        // A plain folder keeps its own project.
        assert_eq!(
            prefs.known_notification_project_id(&main_path).as_deref(),
            Some("repo:app")
        );
        // A relative gitdir (git 2.48 `--relative-paths`) resolves to the same project.
        std::fs::write(
            worktree.join(".git"),
            "gitdir: ../../app/.git/worktrees/mc-native-1-2\n",
        )
        .unwrap();
        assert_eq!(
            prefs
                .known_notification_project_id(&worktree_path)
                .as_deref(),
            Some("repo:app")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_worktree_that_is_its_own_project_keeps_its_own_entry() {
        let root = std::env::temp_dir().join(format!("zptah-notify-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let main = root.join("app");
        let admin = main.join(".git/worktrees/wt");
        let worktree = root.join("wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", admin.display()),
        )
        .unwrap();
        let main_path = main.to_string_lossy().into_owned();
        let worktree_path = worktree.to_string_lossy().into_owned();
        let main_project = json!({
            "id": "repo:app", "name": "app", "detail": "", "kind": "repository",
            "paths": [main_path]
        });
        // Listed as a project of its own: it keeps that id.
        let mut listed = prefs(json!({}));
        listed.notification_projects = json!([main_project.clone(), {
            "id": "repo:wt", "name": "wt", "detail": "", "kind": "repository",
            "paths": [worktree_path]
        }]);
        assert_eq!(
            listed
                .known_notification_project_id(&worktree_path)
                .as_deref(),
            Some("repo:wt")
        );
        // Not listed, but it has a saved entry of its own: that entry is not orphaned.
        let mut saved = prefs(json!({}));
        saved.notification_projects = json!([main_project.clone()]);
        saved.set_category(
            &format!("local:{}", path_key(&worktree_path)),
            "issues",
            true,
            5,
        );
        assert_eq!(
            saved.known_notification_project_id(&worktree_path),
            Some(format!("local:{}", path_key(&worktree_path)))
        );
        // Neither: it belongs to the main working copy.
        let mut neither = prefs(json!({}));
        neither.notification_projects = json!([main_project]);
        assert_eq!(
            neither
                .known_notification_project_id(&worktree_path)
                .as_deref(),
            Some("repo:app")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_worktree_cache_reads_a_folder_once_per_interval() {
        let mut cache = WorktreeCache::default();
        let start = Instant::now();
        let reads = std::cell::Cell::new(0);
        let read = |_: &str| {
            reads.set(reads.get() + 1);
            Some("/main".to_owned())
        };
        assert_eq!(cache.get("/wt", start, read).as_deref(), Some("/main"));
        assert_eq!(
            cache
                .get("/wt", start + Duration::from_secs(5), read)
                .as_deref(),
            Some("/main")
        );
        assert_eq!(reads.get(), 1);
        // A folder with no worktree is remembered too, then looked at again after the interval.
        let none = |_: &str| {
            reads.set(reads.get() + 1);
            None
        };
        assert_eq!(cache.get("/plain", start, none), None);
        assert_eq!(
            cache.get("/plain", start + Duration::from_secs(5), none),
            None
        );
        assert_eq!(reads.get(), 2);
        cache.get("/wt", start + WORKTREE_CACHE_TTL, read);
        assert_eq!(reads.get(), 3);
    }
}
