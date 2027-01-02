//! What an act can do to the browser outside the session's own tab (design spec section 12b,
//! "Act inputs": popups).
//!
//! A `window.open` opens a page target that `ardia tabs` does not list (measured on Ardia 0.7.0:
//! `appTabId: null` in `tab list`, `changes` says nothing) and that `tab list` leaves out while it
//! is still on `about:blank`; it also switches the user's window to the Mono's profile. A login
//! window ("Continue with Google") is such a popup, and it reports back through `window.opener`,
//! so it must stay open and keep its opener. The gate therefore keeps it as a tab of the
//! conversation ([`Popup`]), under its DevTools target id.
//!
//! **Whose popup it is** is proven, never guessed from focus, title or timing alone. All of:
//!
//! * its `openerId` (`cdp --target browser -- Target.getTargets`, the gate's own call: the Mono
//!   never gets `cdp`) is the tab the Mono acted in, or a popup that act opened. Ardia keeps the
//!   `openerId` when the page cuts its own link to the opener (COOP);
//! * the Mono acted in that tab ([`ActMark`]), and the target was not there before the act;
//! * it was seen within [`LATE_WINDOW_MS`] of the act, and before the turn ended or was stopped: a
//!   popup found later may come from a click of the user in that tab (the Mono often ends its turn
//!   to ask for one);
//! * the act ran: one that Ardia refused leaves no mark.
//!
//! In the user's own tab ([`Conv::user_tab`]) only what the act's own call sees counts: the user
//! clicks there too. A target that fails any of this is left alone, and the Mono is told without
//! its address. One that belongs to the conversation but may not be kept (a page this Mono may not
//! use, the tab limit, a Stop) is closed.
//!
//! The checks of a tab apply in a popup unchanged: they all go by the address of the page an act
//! runs on. A popup with no address yet is the exception: its content comes from its opener and
//! nothing says which site it is, so nothing is done in it ([`ArdiaUpstream::popup_blank`]).
//!
//! When a popup closes, the conversation goes back to the tab that opened it, and a call that was
//! meant for the popup is not run there.
//!
//! The gate also puts the window back on the profile it showed (`windows.switchProfile`), only
//! when it now shows the Mono's profile, showed another one before and a new target appeared.
//!
//! This also runs after a Stop (with calls that ignore the Stop of the turn and a short timeout
//! each). Whatever could not be checked or undone is reported to the Mono and audited.
//!
//! A link with a `target` is not clicked at all: the gate loads its address in the session's own
//! tab instead (see `run_act`).
use super::*;
use crate::mono::browser::ardia::controller::{PageTargets, Popup};
use crate::mono::browser::risk::signals::{is_resend_risk, resend_risk};
use crate::mono::browser::trust::Evaluation;

/// How long one call of the cleanup waits.
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long after an act a popup of its tab still counts as opened by it. The next call of the
/// Mono looks again, and it may think for a while in between.
const LATE_WINDOW_MS: u64 = 60_000;
/// How many more times a click that changed nothing on the page is looked at for a popup, one
/// bind delay (500 ms) apart.
const LATE_LOOKS: usize = 2;

/// An act of the Mono in one of its tabs: what a popup is tied to.
pub(super) struct ActMark {
    /// The tab the Mono acted in, and its target id (the `openerId` a popup of it names).
    tab: String,
    opener: String,
    /// The page targets there were before the act, and the ones already dealt with.
    seen: HashSet<String>,
    /// The popups this act opened: one they open is this act's too.
    family: HashSet<String>,
    /// When it ran, on the controller's clock.
    at: u64,
    /// The call of the act has not looked at what it opened yet.
    running: bool,
    /// The turn ended: looked at once more ([`ArdiaUpstream::collect_late_popups`]), then dropped.
    over: bool,
    /// The profile of the tab then, which its popups belong to.
    profile: String,
    /// The risk of the act: what sending its form again would repeat (see [`Conv::popup_risk`]).
    risk: BTreeSet<Category>,
    /// The window of the tab and the profile it showed before the act.
    window: Option<(Value, String)>,
    /// The mark of the tab this one replaced: back when this act did not run.
    replaced: Option<Box<ActMark>>,
}

impl ActMark {
    pub(super) fn is_running(&self) -> bool {
        self.running
    }
}

/// What was there before the act.
pub(super) struct Watch {
    /// The ids of the page targets, and how many had none. `None`: they could not be read.
    listing: Option<(HashSet<String>, usize)>,
    /// The window of the bound tab: its id as Ardia gave it, and the profile it showed.
    window: Option<(Value, String)>,
    /// `windows` could not be read.
    windows_unreadable: bool,
    /// The target id of the bound tab is known: without it no popup can be told to be its.
    opener_known: bool,
    /// Look again for a while when nothing appeared (see [`LATE_LOOKS`]).
    pub wait: bool,
    /// The act was meant for a popup that is not there any more.
    tab_gone: bool,
}

/// A popup the conversation has now, for the Mono's reply.
pub(super) struct Opened {
    id: String,
    url: String,
    opener: String,
}

/// What the gate saw and did after the act, for the Mono's reply.
#[derive(Default)]
pub(super) struct Effects {
    /// The popups that belong to the conversation now.
    pub opened: Vec<Opened>,
    /// The addresses (redacted, one line) of the popups that were closed, and why.
    pub closed: Vec<(String, &'static str)>,
    /// A popup of this page that had to be closed and could not be.
    pub left_open: Vec<String>,
    /// New windows that are not known to be this page's: left alone.
    pub others: usize,
    /// Something that could not be checked or undone: a window may have been left open.
    pub unchecked: bool,
    /// The window showed another profile after the act and was put back.
    pub profile_restored: bool,
    /// The window showed another profile after the act and could not be put back.
    pub profile_stuck: bool,
    /// The act ran in a popup, and that popup is gone.
    pub tab_closed: bool,
}

impl Effects {
    /// Whether anything is left for the user to look at.
    pub fn needs_attention(&self) -> bool {
        !self.left_open.is_empty() || self.unchecked || self.profile_stuck
    }

    /// The words for the audit row of the act.
    pub fn summary(&self) -> String {
        let mut out = String::new();
        if !self.opened.is_empty() {
            out.push_str(&format!("; the page opened {} popup(s)", self.opened.len()));
        }
        if !self.closed.is_empty() {
            out.push_str(&format!(
                "; closed {} new window(s) the page opened",
                self.closed.len()
            ));
        }
        if self.tab_closed {
            out.push_str("; the popup it ran in closed");
        }
        if self.profile_restored {
            out.push_str("; put the window back on its profile");
        }
        if self.needs_attention() {
            out.push_str("; a window the page opened may have been left open");
        }
        out
    }

    /// The lines of the Mono's reply about what the page did outside its tab.
    pub fn lines(&self) -> String {
        let mut out = String::new();
        for p in &self.opened {
            out.push_str(&format!(
                "- The page opened a popup: tab {} ({}), opened by tab {}. It belongs to this conversation and is still linked to the page that opened it. To work in it, call browser_tabs with select and that id; when it closes you are back in the tab that opened it.\n",
                p.id, p.url, p.opener
            ));
        }
        for (url, why) in &self.closed {
            out.push_str(&format!(
                "- The page opened a new window ({url}); zptah closed it: {why}.\n"
            ));
        }
        for url in &self.left_open {
            out.push_str(&format!(
                "- The page opened a new window ({url}) that zptah could not close. Tell the user.\n"
            ));
        }
        if self.others > 0 {
            out.push_str("- Another new window or tab appeared that zptah can not tie to what you did in this tab, so it left it alone. It is not one of your tabs; do not try to take it.\n");
        }
        if self.unchecked {
            out.push_str("- zptah could not check whether the page opened a new window, so a window may have been left open in Ardia. Tell the user.\n");
        }
        if self.profile_restored {
            out.push_str("- The click had switched the user's window to another profile; zptah put it back.\n");
        }
        if self.profile_stuck {
            out.push_str("- The user's window shows another profile than before and zptah could not put it back. Tell the user.\n");
        }
        out
    }
}

/// The conversation left a popup that closed.
pub(super) struct Left {
    /// The sentence for the Mono.
    pub note: String,
    /// The tab it is in now, and what the bind said about it. `None`: it has no tab.
    pub back: Option<(String, Value)>,
}

/// A page with no address: its content comes from the page that opened it.
fn blank(url: &str) -> bool {
    let url = url.trim();
    url.is_empty() || about_blank(url)
}

/// `about:blank`, also with a query or a fragment.
pub(super) fn about_blank(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    url.strip_prefix("about:blank")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
}

/// The risk of an act on the page at `url`, kept for the popups it opens.
pub(super) fn act_risk(url: &str, ev: &Evaluation) -> BTreeSet<Category> {
    let mut risk = resend_risk(std::iter::once(url));
    risk.extend(ev.categories.iter().copied().filter(|c| is_resend_risk(*c)));
    risk
}

/// A page a site can open (an extension page or a browser page is none).
fn page_like(url: &str) -> bool {
    blank(url) || url.starts_with("http:") || url.starts_with("https:") || load_failed(url)
}

/// An address for a line about a popup: no secrets, one line, never empty.
fn shown(url: &str) -> String {
    if url.trim().is_empty() {
        return "no address yet".into();
    }
    defense::redact_url_secrets(&one_line(url))
}

impl ActMark {
    /// The act ran in a tab of `profile`.
    pub(super) fn is_in(&self, profile: &str) -> bool {
        self.profile == profile
    }
}

impl ArdiaUpstream {
    fn targets_now(&self, id: i64) -> Option<PageTargets> {
        self.controller.page_targets(&self.session(id)).ok()
    }

    /// The popups of this conversation in the profiles the Mono may use.
    pub(super) fn popups_of(&self, id: i64) -> Vec<Popup> {
        let config = self.config();
        self.controller
            .session_popups(&self.session(id), None)
            .into_iter()
            .filter(|p| config.allows(&p.profile))
            .collect()
    }

    pub(super) fn is_popup(&self, id: i64, tab: &str) -> bool {
        self.popups_of(id).iter().any(|p| p.target == tab)
    }

    /// Closes a tab or a popup of this conversation: the one way a Mono's own tab is closed by a
    /// tool call. Never one the user took over ([`Failure::is_users_tab`]).
    pub(super) fn close_owned(&self, id: i64, tab: &str) -> Result<(), Failure> {
        let session = self.session(id);
        if self.is_popup(id, tab) {
            self.controller.close_popup(&session, tab)
        } else {
            self.controller.close_own(&session, tab)
        }
    }

    /// Nothing is done in a popup with no address: the checks go by the address, and what such a
    /// page shows was put there by its opener.
    pub(super) fn popup_blank(&self, id: i64, tab: &str, url: &str) -> Result<(), String> {
        if blank(url) && self.is_popup(id, tab) {
            return Err("This popup has no address yet, so zptah can not tell which site it is and nothing was done in it. Wait a moment and take a browser_snapshot, or go back to the tab that opened it.".into());
        }
        Ok(())
    }

    /// Every window with its tabs, or `None` when `windows` could not be read.
    fn windows_now(&self) -> Option<Value> {
        self.controller
            .cli()
            .call_without_params_timeout("windows", CLEANUP_TIMEOUT)
            .ok()
    }

    /// The window that holds `tab`: its id and the profile it shows now.
    fn window_in(windows: &Value, tab: &str) -> Option<(Value, String)> {
        windows.as_array()?.iter().find_map(|w| {
            let holds = w["tabs"]
                .as_array()?
                .iter()
                .any(|t| t["id"].as_str() == Some(tab));
            holds.then(|| {
                (
                    w["id"].clone(),
                    w["profile"].as_str().unwrap_or("").to_owned(),
                )
            })
        })
    }

    pub(super) fn watch_before(&self, id: i64, tab: &str, risk: BTreeSet<Category>) -> Watch {
        let windows = self.windows_now();
        let window = windows
            .as_ref()
            .and_then(|w| Self::window_in(w, tab))
            .filter(|(w, p)| !w.is_null() && !p.is_empty());
        let targets = self.targets_now(id);
        let opener = self.conv(id, |c| c.targets.get(tab).cloned());
        if let Some(now) = &targets {
            // A popup of an earlier act that shows up only now still belongs to that act.
            let mut late = Effects::default();
            self.take_new(id, now, |m| !m.over, &mut late);
            self.note(id, &late.lines());
            if let Some(opener) = opener.clone() {
                let mark = ActMark {
                    tab: tab.to_owned(),
                    opener,
                    seen: now.pages.iter().map(|p| p.id.clone()).collect(),
                    family: HashSet::new(),
                    at: self.controller.deadline_in(Duration::ZERO),
                    running: true,
                    over: false,
                    profile: self
                        .tab_profile(id, tab)
                        .unwrap_or_else(|| self.config().profile),
                    risk,
                    window: window.clone(),
                    replaced: None,
                };
                self.conv(id, |c| {
                    let mut mark = mark;
                    if let Some(at) = c.marks.iter().position(|m| m.tab == tab) {
                        let mut old = c.marks.remove(at);
                        old.replaced = None;
                        mark.replaced = Some(Box::new(old));
                    }
                    c.marks.push(mark);
                });
            }
        }
        Watch {
            tab_gone: targets
                .as_ref()
                .is_some_and(|now| now.get(tab).is_none() && self.is_popup(id, tab)),
            listing: targets
                .map(|now| (now.pages.into_iter().map(|p| p.id).collect(), now.nameless)),
            windows_unreadable: windows.is_none(),
            window,
            opener_known: opener.is_some(),
            wait: false,
        }
    }

    /// The act in `tab` did not run: a popup of that tab is not its doing. The act before it, if
    /// there was one, counts as it did (its popup may still be on its way).
    pub(super) fn act_did_not_run(&self, id: i64, tab: &str) {
        self.conv(id, |c| {
            let Some(at) = c.marks.iter().position(|m| m.tab == tab) else {
                return;
            };
            let mark = c.marks.remove(at);
            if let Some(old) = mark.replaced.filter(|_| !c.stopped && c.active) {
                c.marks.push(*old);
            }
        });
    }

    /// Right before an act: the popup it was judged for closed (while a card waited, for one).
    /// Nothing is sent then, and the conversation goes back to the opener.
    pub(super) fn gone_before_act(
        &self,
        id: i64,
        tab: &str,
        watch: Option<&Watch>,
    ) -> Option<String> {
        if !self.is_popup(id, tab) {
            return None;
        }
        let gone = match watch {
            Some(w) => w.listing.as_ref().map(|_| w.tab_gone),
            None => self.targets_now(id).map(|now| now.get(tab).is_none()),
        };
        if gone == Some(false) {
            return None;
        }
        if gone.is_none() {
            self.act_did_not_run(id, tab);
            return Some("Not done: zptah could not check that this popup is still open, so nothing was done. Try again.".into());
        }
        self.act_did_not_run(id, tab);
        let left = self.leave(id, &self.popups_of(id), &[tab.to_owned()]);
        Some(format!(
            "{LEFT_POPUP}\n{}",
            left.map(|l| l.note).unwrap_or_default()
        ))
    }

    pub(super) fn watch_after(&self, id: i64, tab: &str, before: Watch) -> Effects {
        // The cleanup of a call may use the time the budget keeps for it.
        let _cleanup = crate::mono::browser::ardia::budget::cleanup();
        let mut out = Effects::default();
        // What was listed before is what a new target is compared with: when it could not be
        // read, nothing can be told apart and a window may have been left open.
        let mut new_target = false;
        // Popups of a tab of the Mono that are too late to be its own.
        let mut stale = 0;
        match &before.listing {
            None => out.unchecked = true,
            Some((seen, nameless)) => {
                for look in 0..=LATE_LOOKS {
                    if look > 0 {
                        std::thread::sleep(self.bind_delay);
                    }
                    let Some(now) = self.targets_now(id) else {
                        out.unchecked = true;
                        break;
                    };
                    // A new target with no id: it cannot be closed or told apart.
                    out.unchecked |= now.nameless > *nameless;
                    out.tab_closed = self.is_popup(id, tab) && now.get(tab).is_none();
                    out.others = stale;
                    let ours = self.take_new(id, &now, |m| !m.over, &mut out);
                    stale = out.others;
                    out.others += now
                        .pages
                        .iter()
                        .filter(|p| !seen.contains(&p.id) && page_like(&p.url))
                        .filter(|p| !ours.contains(&p.id))
                        .count();
                    new_target = !ours.is_empty() || out.others > 0 || now.nameless > *nameless;
                    let done = new_target || out.tab_closed || !before.wait;
                    if done || self.not_stopped(id).is_err() {
                        break;
                    }
                }
                // Without the target id of the tab no window can be told to be this page's.
                out.unchecked |= new_target && !before.opener_known;
            }
        }
        let user_tab = self.is_user_tab(id, tab);
        self.conv(id, |c| {
            if user_tab || c.stopped || !c.active {
                // From here on the user may have opened it.
                c.marks.retain(|m| m.tab != tab);
            }
            for mark in c.marks.iter_mut().filter(|m| m.tab == tab) {
                mark.running = false;
            }
        });
        self.restore_profile(id, tab, &before.window, new_target, &mut out);
        out.unchecked |= before.windows_unreadable;
        if out.needs_attention() {
            self.audit(
                id,
                "popup_unchecked",
                "",
                "a window the page opened may have been left open, or the window profile could not be put back",
            );
        }
        out
    }

    /// [`Self::take_new_locked`], never while the conversation ends.
    fn take_new(
        &self,
        id: i64,
        now: &PageTargets,
        which: impl Fn(&ActMark) -> bool,
        out: &mut Effects,
    ) -> HashSet<String> {
        let _one = self.popup_guard();
        self.take_new_locked(id, now, which, out)
    }

    /// Held while popups join a conversation and while one ends, so none is added to a
    /// conversation that is gone (nothing would close it).
    pub(super) fn popup_guard(&self) -> MutexGuard<'_, ()> {
        self.popup_work.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the new targets the acts in `which` opened (see [`Self::take_opened`]).
    fn take_new_locked(
        &self,
        id: i64,
        now: &PageTargets,
        which: impl Fn(&ActMark) -> bool,
        out: &mut Effects,
    ) -> HashSet<String> {
        // Never makes a conversation: it may have ended meanwhile.
        let mut marks: Vec<ActMark> = match self.convs().get_mut(&id) {
            None => return self.controller.popup_ids(),
            Some(c) => {
                let (these, rest) = std::mem::take(&mut c.marks)
                    .into_iter()
                    .partition(|m| which(m));
                c.marks = rest;
                these
            }
        };
        let known = self.take_opened(id, now, &mut marks, out);
        if let Some(c) = self.convs().get_mut(&id) {
            // An act that started meanwhile made its own mark of the tab, and after a Stop only
            // the act that was running still counts.
            marks.retain(|m| {
                !m.over && (m.running || !c.stopped) && c.marks.iter().all(|n| n.tab != m.tab)
            });
            c.marks.append(&mut marks);
        }
        known
    }

    /// Takes the new targets the Mono's acts opened (see the module docs for the proof) into the
    /// conversation, or closes the ones it may not keep. Returns every target that is accounted
    /// for: the conversation's popups and the ones closed or reported here.
    fn take_opened(
        &self,
        id: i64,
        now: &PageTargets,
        marks: &mut Vec<ActMark>,
        out: &mut Effects,
    ) -> HashSet<String> {
        let time = self.controller.deadline_in(Duration::ZERO);
        // A popup of any conversation is never taken by another.
        let mut known = self.controller.popup_ids();
        let mut found = Vec::new();
        for mark in marks.iter_mut() {
            let fresh = time.saturating_sub(mark.at) <= LATE_WINDOW_MS;
            while let Some(page) = now.pages.iter().find(|p| {
                !mark.seen.contains(&p.id)
                    && !known.contains(&p.id)
                    && (p.opener == mark.opener || mark.family.contains(&p.opener))
            }) {
                mark.seen.insert(page.id.clone());
                known.insert(page.id.clone());
                if !fresh {
                    // Opened from a tab of the Mono, but long after what it did there.
                    out.others += 1;
                    continue;
                }
                mark.family.insert(page.id.clone());
                let opener = if page.opener == mark.opener {
                    mark.tab.clone()
                } else {
                    page.opener.clone()
                };
                found.push((page, opener, mark.profile.clone(), mark.risk.clone()));
            }
        }
        marks.retain(|m| time.saturating_sub(m.at) <= LATE_WINDOW_MS);
        for (page, opener, profile, risk) in found {
            let refused = !blank(&page.url)
                && !load_failed(&page.url)
                && self.config().origins.check(&page.url).is_err();
            // Popups come with a click and are needed at once (a login), so a tab makes room for
            // one; only a page that keeps opening them is stopped.
            let full = self.popups_of(id).len() >= super::super::controller::MAX_TABS;
            let why = if refused {
                Some("this Mono may not use that page")
            } else if self.not_stopped(id).is_err() {
                Some("the browser was stopped")
            } else if full {
                Some("this conversation already has 4 popups open; close one with browser_tabs and try again")
            } else {
                None
            };
            let url = shown(&page.url);
            let popup = Popup {
                target: page.id.clone(),
                app_tab: None,
                opener: opener.clone(),
                profile,
            };
            let session = self.session(id);
            let Some(why) = why else {
                self.controller.add_popup(&session, &self.mono_id, popup);
                self.conv(id, |c| c.popup_risk.insert(page.id.clone(), risk));
                self.audit(
                    id,
                    "popup_opened",
                    &page.url,
                    "the page opened a popup; it belongs to the conversation",
                );
                out.opened.push(Opened {
                    id: page.id.clone(),
                    url,
                    opener,
                });
                continue;
            };
            if self.controller.close_popup(&session, &page.id).is_err() {
                // Kept in the book, so ending the conversation tries again.
                self.controller.add_popup(&session, &self.mono_id, popup);
                out.left_open.push(url);
                continue;
            }
            self.audit(
                id,
                if refused {
                    "origin_blocked"
                } else {
                    "popup_closed"
                },
                &page.url,
                &format!("the page opened a new window; zptah closed it: {why}"),
            );
            out.closed.push((url, why));
        }
        known
    }

    /// Something for the reply of the call that runs, or of the next one.
    fn note(&self, id: i64, lines: &str) {
        if !lines.is_empty() {
            self.conv(id, |c| c.popup_notes.push_str(lines));
        }
    }

    /// Before a call: takes the popups that appeared since the last one, and leaves the ones that
    /// closed or went to a page this Mono may not use. `true`: the conversation was in one of
    /// those, so the call would run in another tab than the Mono meant. Costs one read of the
    /// targets, only while there is a popup or a recent act.
    pub(super) fn follow_popups(&self, id: i64) -> bool {
        let book = self.popups_of(id);
        if book.is_empty() && self.conv(id, |c| c.marks.iter().all(|m| m.over)) {
            return false;
        }
        let Some(now) = self.targets_now(id) else {
            return false;
        };
        let windows: Vec<(String, Option<(Value, String)>)> = self.conv(id, |c| {
            c.marks
                .iter()
                .map(|m| (m.tab.clone(), m.window.clone()))
                .collect()
        });
        let mut late = Effects::default();
        self.take_new(id, &now, |m| !m.over, &mut late);
        if !late.opened.is_empty() || !late.closed.is_empty() {
            for (tab, window) in &windows {
                self.restore_profile(id, tab, window, true, &mut late);
            }
        }
        self.note(id, &late.lines());
        let gone: Vec<String> = book
            .iter()
            .filter(|p| match now.get(&p.target) {
                None => true,
                Some(page) => {
                    let refused = !blank(&page.url)
                        && !load_failed(&page.url)
                        && self.config().origins.check(&page.url).is_err();
                    if refused {
                        self.audit(
                            id,
                            "origin_blocked",
                            &page.url,
                            "a popup went to a page this Mono may not use",
                        );
                    }
                    refused && self.close_owned(id, &p.target).is_ok()
                }
            })
            .map(|p| p.target.clone())
            .collect();
        let bound = self.conv(id, |c| c.bound.clone());
        let left = self.leave(id, &book, &gone);
        if let Some(left) = &left {
            self.note(id, &left.note);
        }
        bound.is_some_and(|tab| gone.contains(&tab))
    }

    /// The popup the call ran in is gone: the conversation goes back to its opener. `None`: `tab`
    /// is no popup, it is still there, or the targets could not be read.
    pub(super) fn left_popup(&self, id: i64, tab: &str) -> Option<Left> {
        let book = self.popups_of(id);
        if !book.iter().any(|p| p.target == tab) {
            return None;
        }
        let now = self.targets_now(id)?;
        if now.get(tab).is_some() {
            return None;
        }
        self.leave(id, &book, &[tab.to_owned()])
    }

    /// `tab` is a popup of the conversation and Ardia does not have it any more.
    pub(super) fn popup_is_gone(&self, id: i64, tab: &str) -> bool {
        self.is_popup(id, tab)
            && self
                .targets_now(id)
                .is_some_and(|now| now.get(tab).is_none())
    }

    /// Forgets the popups in `gone` (closed already). When the conversation was in one of them,
    /// it goes back to the tab that opened it: the nearest one that is still there.
    pub(super) fn leave(&self, id: i64, book: &[Popup], gone: &[String]) -> Option<Left> {
        if gone.is_empty() {
            return None;
        }
        let session = self.session(id);
        let bound = self.conv(id, |c| c.bound.clone());
        for tab in gone {
            self.controller.remove_popup(&session, tab);
            self.conv(id, |c| {
                c.seen.remove(tab);
                c.targets.remove(tab);
                c.forget_posts(tab);
                c.pointer.forget_page(tab);
                if c.bound.as_deref() == Some(tab) {
                    c.bound = None;
                }
            });
            self.audit(id, "popup_gone", "", "a popup of the conversation closed");
        }
        let names = gone.join(", ");
        let Some(from) = bound.filter(|tab| gone.contains(tab)) else {
            return Some(Left {
                note: format!("- The popup {names} closed.\n"),
                back: None,
            });
        };
        let opener_of = |tab: &str| {
            book.iter()
                .find(|p| p.target == tab)
                .map(|p| p.opener.clone())
        };
        let opener = opener_of(&from);
        let mut next = opener.clone();
        // Each popup is passed once: the chain can not loop.
        for _ in 0..=book.len() {
            match &next {
                Some(tab) if !self.usable(id, tab) => next = opener_of(tab),
                _ => break,
            }
        }
        let to = next.filter(|tab| self.usable(id, tab)).or_else(|| {
            // Never a tab of another account than the popup's.
            let profile = self.tab_profile(id, &from);
            self.own_tabs(id)
                .into_iter()
                .rev()
                .find(|tab| self.tab_profile(id, tab) == profile)
        });
        let back = to.and_then(|tab| self.bind(id, &tab).ok().map(|data| (tab, data)));
        Some(Left {
            note: match &back {
                Some((tab, _)) => format!(
                    "- The popup {names} closed, so you are back in tab {tab}{}. Take a browser_snapshot there to see what changed.\n",
                    if Some(tab) == opener.as_ref() {
                        ", the one that opened it"
                    } else {
                        ""
                    }
                ),
                None => format!(
                    "- The popup {names} closed and the tab that opened it can not be used now. List your tabs with browser_tabs.\n"
                ),
            },
            back,
        })
    }

    /// The reply of an act whose popup closed while it ran: where the conversation is now,
    /// checked like after every act. `None`: see [`Self::left_popup`].
    pub(super) fn popup_closed_reply(
        &self,
        id: i64,
        tab: &str,
        tool: &str,
        done: &str,
    ) -> Option<Result<String, String>> {
        let left = self.left_popup(id, tab)?;
        // It may name what was clicked: page text.
        let done = clean(done);
        let Some((opener, data)) = left.back else {
            return Some(Ok(format!("### Result\n{done}{}", left.note)));
        };
        // The login may be loading the opener's next page right now.
        let reported = data["url"].as_str().unwrap_or("");
        let url = match self.settle(id, &opener, reported, false) {
            Ok(Some(url)) => url,
            _ => {
                return Some(Ok(format!(
                    "### Result\n{done}{}- That tab is still loading.\n",
                    left.note
                )))
            }
        };
        if let Err(error) = self.after(id, &opener, &url, tool) {
            return Some(Err(format!("{done}{}{error}", left.note)));
        }
        Some(Ok(format!(
            "{}### Result\n{done}{}",
            header(&url, ""),
            left.note
        )))
    }

    /// The popups for `browser_tabs list`.
    pub(super) fn popup_lines(&self, id: i64) -> String {
        let book = self.popups_of(id);
        if book.is_empty() {
            return String::new();
        }
        let now = self.targets_now(id).unwrap_or_default();
        let bound = self.conv(id, |c| c.bound.clone());
        let mut out = String::new();
        for popup in &book {
            let name = &popup.target;
            let current = if bound.as_deref() == Some(name) {
                " (current)"
            } else {
                ""
            };
            let what = match now.get(name) {
                None => "[its page could not be read]".to_owned(),
                Some(page) if load_failed(&page.url) => "[the page did not load]".into(),
                Some(page) if blank(&page.url) => "[no address yet]".into(),
                // A page this Mono may not use is not described to it.
                Some(page) if self.config().origins.check(&page.url).is_err() => {
                    "[a page this Mono may not use]".into()
                }
                Some(page) => format!("[{}]({})", clean(&one_line(&page.title)), shown(&page.url)),
            };
            out.push_str(&format!(
                "- {name} (popup opened by {}){current} {what}\n",
                popup.opener
            ));
        }
        out
    }

    /// The turn ended: what its acts opened is looked for once more, now. A popup that appears
    /// after that may be the user's, so the marks go.
    pub(super) fn turn_popups_over(&self, id: i64) {
        let any = self.convs().get_mut(&id).is_some_and(|c| {
            // An act that still runs looks for its popups itself, and then drops its mark.
            let done = c.marks.iter_mut().filter(|m| !m.running);
            done.map(|m| m.over = true).count() > 0
        });
        if !any {
            return;
        }
        // On a thread: the caller never waits for `ardia`.
        match upstream_for(&self.mono_id).filter(|u| std::ptr::eq(Arc::as_ptr(u), self)) {
            Some(me) => {
                std::thread::spawn(move || {
                    let now = me.targets_now(id);
                    let _one = me.popup_guard();
                    me.collect_late_popups(id, now, |m| m.over);
                });
            }
            None => self.conv(id, |c| c.marks.retain(|m| !m.over)),
        }
    }

    /// Before the conversation ends: a popup that opened after the last call is taken now, so it
    /// closes with the conversation. The caller holds [`Self::popup_guard`].
    pub(super) fn collect_before_end(&self, id: i64) {
        if self.convs().get(&id).is_some_and(|c| !c.marks.is_empty()) {
            self.collect_late_popups(id, self.targets_now(id), |_| true);
        }
    }

    fn collect_late_popups(
        &self,
        id: i64,
        now: Option<PageTargets>,
        which: impl Fn(&ActMark) -> bool,
    ) {
        if let Some(now) = now {
            let mut late = Effects::default();
            self.take_new_locked(id, &now, &which, &mut late);
            if self.convs().contains_key(&id) {
                self.note(id, &late.lines());
            }
        }
        if let Some(c) = self.convs().get_mut(&id) {
            c.marks.retain(|m| !which(m));
        }
    }

    /// The Mono's profile changed: the popups its last acts opened in the old one go into the
    /// book, so ending that profile closes them.
    pub(super) fn collect_of_ended(&self, ended: Vec<(i64, Vec<ActMark>)>) {
        for (id, mut marks) in ended {
            if let Some(now) = self.targets_now(id) {
                let _one = self.popup_guard();
                self.take_opened(id, &now, &mut marks, &mut Effects::default());
            }
        }
    }

    /// Puts the window back on the profile it showed, only when it now shows the Mono's profile,
    /// showed another one before and a new target appeared (the popup is what switches it).
    fn restore_profile(
        &self,
        id: i64,
        tab: &str,
        window: &Option<(Value, String)>,
        new_target: bool,
        out: &mut Effects,
    ) {
        let Some((window, profile)) = window else {
            return;
        };
        let mono_profile = self
            .tab_profile(id, tab)
            .unwrap_or_else(|| self.config().profile);
        if *profile == mono_profile || !new_target {
            return;
        }
        let Some(windows) = self.windows_now() else {
            out.profile_stuck = true;
            return;
        };
        let Some((now_window, now_profile)) = Self::window_in(&windows, tab) else {
            return;
        };
        if now_window != *window || now_profile != mono_profile {
            return;
        }
        let params = json!({"window": window, "profile": profile});
        if self
            .controller
            .cli()
            .call_timeout("windows.switchProfile", &params, CLEANUP_TIMEOUT)
            .is_ok()
        {
            out.profile_restored = true;
            self.audit(
                id,
                "window_profile_restored",
                "",
                &format!(
                    "the act switched the window to profile {now_profile}; put back on {profile}"
                ),
            );
        } else {
            out.profile_stuck = true;
        }
    }
}
