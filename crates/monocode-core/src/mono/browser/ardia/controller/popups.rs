//! The popups of each session: windows and tabs a page of the session opened itself.
//!
//! `ardia tabs` does not list such a page, so it has no app tab id to hold or to close with
//! `ardia tabs close`. It is named by its DevTools target id instead: `ardia browse tab
//! <targetId>` selects it and `cdp Target.closeTarget` closes it. The book lives beside the tabs
//! zptah opened, so everything that ends a session (the conversation, the Mono, a profile change,
//! the sweep, the app quitting) closes its popups too.
use super::*;

/// How long one call about popups waits.
const POPUP_TIMEOUT: Duration = Duration::from_secs(5);

/// A window or tab a page of the session opened, and that the session may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Popup {
    /// Its DevTools target id: the name the Mono uses for it.
    pub target: String,
    /// Its app tab id, when Ardia gave it one.
    pub app_tab: Option<String>,
    /// The tab that opened it: an app tab id, or the target id of another popup.
    pub opener: String,
    pub profile: String,
}

/// One page target of `Target.getTargets`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageTarget {
    pub id: String,
    /// The target that opened it (`""`: Ardia names none). It stays when the page cuts its own
    /// link to the opener (COOP).
    pub opener: String,
    pub url: String,
    pub title: String,
}

/// Every page target Ardia has, of the user and of every session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageTargets {
    pub pages: Vec<PageTarget>,
    /// Page targets with no id (they can not be told apart).
    pub nameless: usize,
}
impl PageTargets {
    pub fn get(&self, id: &str) -> Option<&PageTarget> {
        self.pages.iter().find(|p| p.id == id)
    }
}

/// A target id is passed to `cdp --param targetId=...`: only the plain ids Ardia gives.
pub fn plain_target_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !id.starts_with('-')
}

impl Inner {
    /// The session has a tab zptah opened, or a popup of one.
    pub(super) fn has_tabs(&self, session: &str) -> bool {
        self.sessions.contains_key(session) || self.popups.contains_key(session)
    }
}

impl Controller {
    /// `Target.getTargets`. Not `tab list`: that leaves out a page still on `about:blank` the
    /// session did not open itself, which is how many popups start. The call has its own short
    /// timeout and runs after a Stop too.
    pub fn page_targets(&self, session: &str) -> Result<PageTargets, Failure> {
        let data = self.cli.browse_timeout(
            session,
            &["cdp", "--target", "browser"],
            &["Target.getTargets"],
            POPUP_TIMEOUT,
        )?;
        let infos = data["result"]["targetInfos"]
            .as_array()
            .ok_or_else(|| Failure::Malformed("no targetInfos".into()))?;
        let mut out = PageTargets::default();
        for info in infos
            .iter()
            .filter(|t| t["type"].as_str().is_none_or(|ty| ty == "page"))
        {
            let text = |key: &str| info[key].as_str().unwrap_or("").to_owned();
            if text("targetId").is_empty() {
                out.nameless += 1;
                continue;
            }
            out.pages.push(PageTarget {
                id: text("targetId"),
                opener: text("openerId"),
                url: text("url"),
                title: text("title"),
            });
        }
        Ok(out)
    }

    /// The session may use this popup from now on, and closes it when it ends.
    pub fn add_popup(&self, session: &str, mono_id: &str, popup: Popup) {
        let mut inner = self.lock();
        inner
            .session_monos
            .insert(session.to_owned(), mono_id.to_owned());
        let popups = inner.popups.entry(session.to_owned()).or_default();
        if !popups.iter().any(|p| p.target == popup.target) {
            popups.push(popup);
        }
    }
    /// Ardia told the app tab id of a popup. It is kept in the tab file: Ardia restores such a
    /// tab after a relaunch, and the next live check closes it.
    pub fn name_popup(&self, session: &str, target: &str, app_tab: &str) {
        let mut inner = self.lock();
        let Some(popup) = inner
            .popups
            .get_mut(session)
            .and_then(|all| all.iter_mut().find(|p| p.target == target))
        else {
            return;
        };
        if popup.app_tab.as_deref() == Some(app_tab) {
            return;
        }
        popup.app_tab = Some(app_tab.to_owned());
        inner.persisted.insert(app_tab.to_owned());
        save_tabs(&inner);
    }
    /// The popup is gone: forgotten, nothing is closed.
    pub fn remove_popup(&self, session: &str, target: &str) {
        let mut inner = self.lock();
        let Some(all) = inner.popups.get_mut(session) else {
            return;
        };
        let app_tabs: Vec<String> = all
            .iter()
            .filter(|p| p.target == target)
            .filter_map(|p| p.app_tab.clone())
            .collect();
        all.retain(|p| p.target != target);
        if all.is_empty() {
            inner.popups.remove(session);
        }
        if !app_tabs.is_empty() {
            for tab in &app_tabs {
                inner.persisted.remove(tab);
            }
            save_tabs(&inner);
        }
    }
    /// The popups of `session` in `profile` (`None`: any profile), oldest first.
    pub fn session_popups(&self, session: &str, profile: Option<&str>) -> Vec<Popup> {
        self.lock()
            .popups
            .get(session)
            .into_iter()
            .flatten()
            .filter(|p| profile.is_none_or(|want| p.profile == want))
            .cloned()
            .collect()
    }
    /// The popups of every session, by target id and by app tab id.
    pub fn popup_ids(&self) -> HashSet<String> {
        self.lock()
            .popups
            .values()
            .flatten()
            .flat_map(|p| std::iter::once(p.target.clone()).chain(p.app_tab.clone()))
            .collect()
    }

    /// Closes one popup and forgets it. One that Ardia no longer has counts as closed.
    pub fn close_popup(&self, session: &str, target: &str) -> Result<(), Failure> {
        if !plain_target_id(target) {
            return Err(Failure::Malformed("an odd target id".into()));
        }
        let param = format!("targetId={target}");
        let closed = self.cli.browse_timeout(
            session,
            &["cdp", "--param", &param, "--target", "browser"],
            &["Target.closeTarget"],
            POPUP_TIMEOUT,
        );
        let failure = match closed {
            Ok(data) if data["result"]["success"] == true => {
                self.remove_popup(session, target);
                return Ok(());
            }
            Ok(_) => Failure::Malformed("the window was not closed".into()),
            Err(Failure::Unreachable(why)) => {
                self.lock().up = false;
                return Err(Failure::Unreachable(why));
            }
            Err(other) => other,
        };
        match self.page_targets(session) {
            Ok(now) if now.get(target).is_none() => {
                self.remove_popup(session, target);
                Ok(())
            }
            _ => Err(failure),
        }
    }

    /// Closes the popups of a session that ends. `false`: one is still open.
    pub(super) fn close_popups(&self, session: &str, profile: Option<&str>) -> bool {
        let mut all_closed = true;
        for popup in self.session_popups(session, profile) {
            match self.close_popup(session, &popup.target) {
                Ok(()) => {}
                Err(Failure::Unreachable(_)) => return false,
                Err(_) => all_closed = false,
            }
        }
        all_closed
    }
}
