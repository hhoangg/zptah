//! A caller that works in one tab of its own (the Slack sender): the tab is reused for every call,
//! a passing bind failure is retried, and no tab zptah opened is forgotten while it is open.
use super::*;
use crate::mono::browser::ardia::upstream::BIND_TRIES;

/// How often a bind that timed out is tried: each try waits the whole step.
const TIMEOUT_TRIES: usize = 2;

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
}

impl Controller {
    /// Binds the session to its one tab in the profile, opening it when there is none. Only tabs
    /// zptah opened for the session are bound or closed. A second tab is opened only after the
    /// first is gone or closed; a tab that can not be closed stays tracked for the sweep.
    pub fn bind_single_tab(&self, want: &SingleTab) -> Result<(), String> {
        let session = want.session;
        let usable = self.session_tabs_in(session, want.profile);
        // The user picked another profile: the old one's tab is not used again.
        for tab in self.session_tabs(session) {
            if !usable.contains(&tab) {
                let _ = self.close_tab(session, &tab);
            }
        }
        let mut bound = false;
        for tab in usable {
            if bound {
                let _ = self.close_tab(session, &tab);
                continue;
            }
            match self.bind_own(want, &tab) {
                Ok(()) => bound = true,
                Err(Unbound::Gone) => self.remove_tab(session, &tab),
                Err(Unbound::NoArdia(why)) => return Err(why),
                Err(Unbound::Unusable(why)) => {
                    if self.close_tab(session, &tab).is_err() {
                        return Err(why);
                    }
                }
            }
        }
        if bound {
            return Ok(());
        }
        let tab = self
            .keep_focus(|| self.cli.tabs_open(want.url, want.profile))
            .map_err(|f| format!("Ardia could not open a tab: {}", f.text()))?;
        self.add_tab(session, want.owner, want.profile, &tab);
        self.bind_own(want, &tab).map_err(|why| match why {
            Unbound::Gone => "Ardia closed the new tab right away.".to_owned(),
            Unbound::NoArdia(why) => why,
            Unbound::Unusable(why) => {
                let _ = self.close_tab(session, &tab);
                why
            }
        })
    }

    fn bind_own(&self, want: &SingleTab, tab: &str) -> Result<(), Unbound> {
        let session = want.session;
        let mut timeouts = 0;
        let mut attempt = 1;
        loop {
            // The hold names a tab that is gone, and keeps a live one awake.
            let params = session_params(session, json!({"tabs": [tab], "seconds": HOLD_SECONDS}));
            if let Ok(reply) = self.cli.call("tabs.hold", &params) {
                let gone = reply["gone"].as_array();
                if gone.is_some_and(|gone| gone.iter().any(|id| id == tab)) {
                    return Err(Unbound::Gone);
                }
            }
            let failed = match self
                .cli
                .browse_timeout(session, &["tab", tab], &[], want.step)
            {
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
            if attempt >= BIND_TRIES || timeouts >= TIMEOUT_TRIES {
                return Err(failed);
            }
            attempt += 1;
            std::thread::sleep(want.delay);
        }
    }
}
