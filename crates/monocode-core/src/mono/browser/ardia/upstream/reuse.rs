//! `browser_open` goes to a tab the conversation already has on that site, then to a free tab of
//! the same Mono, and only then opens one.
//!
//! The move itself is the normal `browser_navigate`, so its checks, its cards and its taint rules
//! apply as they are. A tab is never shared between Monos or conversations, and one the user looks
//! at right now is not moved.
use super::super::controller::{site_of, Wanted};
use super::*;

impl ArdiaUpstream {
    /// The reply of an open that used a tab zptah has already; `None`: open a new one.
    pub(super) fn reuse(
        &self,
        id: i64,
        url: &str,
        profile: &str,
    ) -> Result<Option<String>, String> {
        let site = site_of(url);
        if site.is_empty() {
            return Ok(None);
        }
        // Nothing of this Mono is open there: no question to Ardia.
        let any = self.controller.book().iter().any(|e| {
            e.owner == self.mono_id
                && e.profile == profile
                && (e.free || e.session == self.session(id))
        });
        if !any {
            return Ok(None);
        }
        self.ready_in(id, profile)?;
        let Ok(rows) = self.controller.let_go_of_users_tabs() else {
            return Ok(None);
        };
        let viewed = self.controller.viewed_tab();
        let (bound, halted) = self.conv(id, |c| (c.bound.clone(), c.halted.clone()));
        let mut mine: Vec<_> = self
            .own_tabs(id)
            .into_iter()
            .filter(|tab| !halted.contains(tab) && viewed.as_deref() != Some(tab))
            .filter_map(|tab| {
                let entry = self.controller.tab_entry(&tab)?;
                let row = rows.iter().find(|r| r.id == tab)?;
                (entry.profile == profile && site_of(&row.url) == site).then(|| {
                    (
                        row.url == url,
                        bound.as_ref() == Some(&tab),
                        entry.used_ms,
                        tab,
                    )
                })
            })
            .collect();
        // The tab on that very address first, then the current one, then the one used last.
        mine.sort_by(|a, b| b.cmp(a));
        for (_, _, _, tab) in mine {
            let Ok(data) = self.bind(id, &tab) else {
                if self.conv(id, |c| c.lost) {
                    return Err("Ardia can not be reached (it is not running).".into());
                }
                continue;
            };
            let note = self.reused_note(&tab, profile, "");
            if data["url"].as_str() == Some(url) {
                // Typed text and the place on the page stay.
                let title = data["title"].as_str().unwrap_or("");
                let note = self.reused_note(
                    &tab,
                    profile,
                    " It already showed this address, so it was not loaded again (browser_reload does).",
                );
                return self
                    .page_reply(id, &tab, "browser_open", url, title, note)
                    .map(Some);
            }
            return self.navigate_with(id, url, &note).map(Some);
        }
        let label = self.mono_label();
        let want = Wanted {
            owner: &self.mono_id,
            label: &label,
            session: &self.session(id),
            conversation: id,
            profile,
            site: &site,
        };
        while let Some(tab) = self.controller.take_free(&want, viewed.as_deref()) {
            // Nothing is remembered about it in this conversation.
            self.conv(id, |c| {
                c.seen.remove(&tab);
                c.forget_posts(&tab);
                c.pointer.forget_page(&tab);
            });
            if self.bind(id, &tab).is_err() {
                let _ = self.controller.close_own_or_later(&self.session(id), &tab);
                if self.conv(id, |c| c.lost) {
                    return Err("Ardia can not be reached (it is not running).".into());
                }
                continue;
            }
            let note = self.reused_note(&tab, profile, "");
            return self.navigate_with(id, url, &note).map(Some);
        }
        Ok(None)
    }

    fn reused_note(&self, tab: &str, profile: &str, more: &str) -> String {
        let account = self
            .named_profile(profile)
            .map(|name| format!("Ardia profile: {name}\n"))
            .unwrap_or_default();
        format!("### Result\nReused tab {tab}, which was open on this site, and made it this conversation's tab.{more} Pass new_tab: true for a second tab.\n{account}")
    }

    /// The Mono's name as the user reads it.
    pub(super) fn mono_label(&self) -> String {
        self.config().act.map(|a| a.mono_label).unwrap_or_default()
    }

    /// The tabs that took a form or a secret are never handed to another run.
    pub(super) fn seal_used_tabs(&self, id: i64) {
        let tabs: HashSet<String> = self.conv(id, |c| {
            let typed = c.bound.clone().filter(|_| !c.vault_typed.is_empty());
            c.post_entries
                .keys()
                .chain(c.on_post.keys())
                .cloned()
                .chain(typed)
                .collect()
        });
        for tab in tabs {
            self.controller.seal_tab(&tab);
        }
    }

    /// How many turns the conversation began.
    pub(super) fn turns(&self, id: i64) -> u64 {
        self.convs().get(&id).map_or(0, |c| c.turns)
    }

    /// The habit run of this conversation ended: its tabs are free for the Mono's next run. What
    /// the conversation may do (its grants, its scrubbed values) stays as it is.
    /// `false`: a call of it still runs, so nothing was freed yet.
    pub fn free_conversation(&self, id: i64) -> bool {
        let session = self.session(id);
        let known = self.convs().contains_key(&id);
        let idle = !self.convs().get(&id).is_some_and(|c| c.in_flight > 0);
        let has_tabs = !self.controller.session_tabs(&session).is_empty()
            || !self.controller.session_popups(&session, None).is_empty();
        if !idle {
            return false;
        }
        if !(known || has_tabs) {
            return true;
        }
        let freeing = self.popup_guard();
        if known {
            self.collect_before_end(id);
            self.seal_used_tabs(id);
        }
        self.controller.free_session(&session);
        if known {
            self.conv(id, |c| {
                c.bound = None;
                c.user_tab = None;
                c.user_profiles.clear();
                c.page.clear();
                c.seen.clear();
                c.targets.clear();
                c.marks.clear();
                c.post_entries.clear();
                c.on_post.clear();
            });
        }
        drop(freeing);
        self.controller.turn_ended(&self.turn_key(id));
        true
    }
}
