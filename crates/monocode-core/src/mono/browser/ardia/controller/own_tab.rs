//! A caller that works in one tab of its own (the Slack sender): the tab is reused for every call,
//! a passing bind failure is retried, and no tab zptah opened is forgotten while it is open.
use super::*;
use crate::mono::browser::ardia::upstream::BIND_TRIES;

/// How often a bind that timed out is tried: each try waits the whole step.
const TIMEOUT_TRIES: usize = 2;
/// A tab is opened only with this long left: an open that is cut off leaves a tab whose id zptah
/// never learns.
const OPEN_NEEDS: Duration = Duration::from_secs(5);
const NO_TIME: &str = "The time for this send ran out before the tab was ready.";

/// What [`Controller::bind_single_tab`] bound, with the id of the tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bound {
    /// A tab of an earlier call: it shows what that call left.
    Reused(String),
    /// A new tab, already opening [`SingleTab::url`].
    Opened(String),
}

/// Why [`Controller::bind_own`] did not bind.
enum Unbound {
    /// Ardia has no such tab.
    Gone,
    /// The tab may still be open and can not be used.
    Unusable(String),
    /// Ardia itself does not answer: nothing was learned about the tab.
    NoArdia(String),
}

/// Where and how [`Controller::bind_single_tab`] binds.
pub struct SingleTab<'a> {
    pub session: &'a str,
    pub owner: &'a str,
    pub profile: &'a str,
    /// The address a new tab is opened on.
    pub url: &'a str,
    /// Each browse command's timeout.
    pub step: Duration,
    /// The pause before a bind is tried again.
    pub delay: Duration,
    /// Nothing starts from this time on (the controller's clock, [`Controller::deadline_in`]).
    pub until: u64,
}

impl Controller {
    /// The time `left` from now on the controller's clock.
    pub fn deadline_in(&self, left: Duration) -> u64 {
        self.now()
            .saturating_add(u64::try_from(left.as_millis()).unwrap_or(u64::MAX))
    }

    /// How long is left until `until` on the controller's clock.
    pub fn left_until(&self, until: u64) -> Duration {
        Duration::from_millis(until.saturating_sub(self.now()))
    }

    /// Binds the session to its one tab in the profile, opening it when there is none. Only tabs
    /// zptah opened for the session are bound or closed. A second tab is opened only after the
    /// first is gone or closed; a tab that can not be closed stays tracked for the sweep.
    pub fn bind_single_tab(&self, want: &SingleTab) -> Result<Bound, String> {
        let session = want.session;
        // One the user pinned or moved is theirs now, and the one they look at is left alone.
        let mut viewed = None;
        if !self.session_tabs(session).is_empty() {
            self.let_go_of_users_tabs()
                .map_err(|f| format!("Ardia could not list its tabs: {}", f.text()))?;
            viewed = self.viewed_tab();
        }
        let usable = self.session_tabs_in(session, want.profile);
        // The user picked another profile: the old one's tab is not used again.
        for tab in self.session_tabs(session) {
            if !usable.contains(&tab) && viewed.as_ref() != Some(&tab) {
                let _ = self.close_tab(session, &tab);
            }
        }
        let mut bound = None;
        for tab in usable {
            if viewed.as_ref() == Some(&tab) {
                continue;
            }
            if bound.is_some() {
                let _ = self.close_tab(session, &tab);
                continue;
            }
            match self.bind_own(want, &tab) {
                Ok(()) => {
                    self.tab_shows(&tab, want.url);
                    bound = Some(tab);
                }
                Err(Unbound::Gone) => self.remove_tab(session, &tab),
                Err(Unbound::NoArdia(why)) => return Err(why),
                Err(Unbound::Unusable(why)) => {
                    if self.close_tab(session, &tab).is_err() {
                        return Err(why);
                    }
                }
            }
        }
        if let Some(tab) = bound {
            return Ok(Bound::Reused(tab));
        }
        if self.left_until(want.until) < OPEN_NEEDS {
            return Err(NO_TIME.into());
        }
        self.make_room(session, &[]);
        if self.left_until(want.until) < OPEN_NEEDS {
            return Err(NO_TIME.into());
        }
        let tab = self
            .keep_focus(|| self.cli.tabs_open(want.url, want.profile))
            .map_err(|f| format!("Ardia could not open a tab: {}", f.text()))?;
        self.add_tab(session, want.owner, want.profile, &tab);
        self.tab_shows(&tab, want.url);
        self.group_tab(&tab, want.profile);
        match self.bind_own(want, &tab) {
            Ok(()) => Ok(Bound::Opened(tab)),
            Err(Unbound::Gone) => Err("Ardia closed the new tab right away.".to_owned()),
            Err(Unbound::NoArdia(why)) => Err(why),
            Err(Unbound::Unusable(why)) => {
                let _ = self.close_tab(session, &tab);
                Err(why)
            }
        }
    }

    fn bind_own(&self, want: &SingleTab, tab: &str) -> Result<(), Unbound> {
        let session = want.session;
        let mut timeouts = 0;
        let mut attempt = 1;
        loop {
            if self.left_until(want.until).is_zero() {
                return Err(Unbound::NoArdia(NO_TIME.into()));
            }
            // The hold names a tab that is gone, and keeps a live one awake.
            if let Ok(gone) = self.hold_tabs(session) {
                if gone.iter().any(|id| id == tab) {
                    return Err(Unbound::Gone);
                }
            }
            let step = want.step.min(self.left_until(want.until));
            if step.is_zero() {
                return Err(Unbound::NoArdia(NO_TIME.into()));
            }
            let failed = match self.cli.browse_timeout(session, &["tab", tab], &[], step) {
                // Never act in another tab than the one asked for.
                Ok(data) if data["appTabId"].as_str() == Some(tab) => return Ok(()),
                Ok(_) => Unbound::Unusable(
                    "Ardia selected another tab than zptah's, so nothing was done in it.".into(),
                ),
                Err(failure) => {
                    let why = format!("Ardia could not select the tab: {}", failure.text());
                    match failure {
                        // A dead browse daemon: the next try starts a fresh one.
                        Failure::Unreachable(_) => {
                            self.reset_browse_session(session);
                            Unbound::NoArdia(why)
                        }
                        Failure::NotInstalled
                        | Failure::ControlOff
                        | Failure::BudgetSpent
                        | Failure::Cancelled => return Err(Unbound::NoArdia(why)),
                        Failure::TimedOut => {
                            timeouts += 1;
                            Unbound::Unusable(why)
                        }
                        Failure::Refused { .. } | Failure::Malformed(_) => Unbound::Unusable(why),
                    }
                }
            };
            // A try cut short by the deadline says nothing about the tab: it is not closed.
            if self.left_until(want.until).is_zero() {
                return Err(Unbound::NoArdia(NO_TIME.into()));
            }
            if attempt >= BIND_TRIES || timeouts >= TIMEOUT_TRIES {
                return Err(failed);
            }
            attempt += 1;
            std::thread::sleep(want.delay);
        }
    }
}
