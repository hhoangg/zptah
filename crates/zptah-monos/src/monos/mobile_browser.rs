//! `mono.browserSettings` and `mono.browserUpdate` from a paired web device. Whether a change may
//! happen is decided by `monocode_core::mono::browser::web_setup` (lowering with Control only,
//! raising with the desktop's toggle and a verified passkey ticket); this applies it to the roster
//! like a change made on the Browser page, and writes it to the Mono's browser activity log.
use super::*;
use gpui::Task;
use monocode_core::mono::browser::ardia::ArdiaProfile;
use monocode_core::mono::browser::web_setup::{self, Grant, KnownProfile, Refusal};
use monocode_core::mono::browser::{self, AuditEntry, BrowserLevel, MonoBrowser};
use serde_json::{Value, json};

/// A remote change that was applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserChanged {
    /// The Mono as the notice names it.
    pub mono: String,
    /// What changed, with no path or secret.
    pub summary: String,
    /// The change raised the Mono's browser (needed the toggle and a ticket).
    pub raised: bool,
}

impl Monos {
    /// Every profile this desktop knows: what Ardia listed (on the Browser page or for a web
    /// device) and what a Mono has saved. Ids and names only.
    pub(crate) fn known_browser_profiles(&self) -> Vec<KnownProfile> {
        let mut known: Vec<KnownProfile> = Vec::new();
        let listed = self
            .browser_ui
            .ardia
            .listed()
            .iter()
            .chain(self.browser_ui.remote_profiles.iter())
            .map(|p| (p.id.as_str(), p.name.as_str()));
        let saved = self
            .roster
            .monos
            .iter()
            .filter_map(|m| m.browser.as_ref())
            .flat_map(|b| b.allowed_profiles())
            .collect::<Vec<_>>();
        let saved = saved.iter().map(|p| (p.id.as_str(), p.name.as_str()));
        for (id, name) in listed.chain(saved) {
            if !browser::valid_ardia_profile(id) || known.iter().any(|k| k.id == id) {
                continue;
            }
            let name: String = name.trim().chars().take(80).collect();
            known.push(KnownProfile {
                id: id.to_owned(),
                name: if name.is_empty() { id.to_owned() } else { name },
            });
        }
        known
    }

    /// Ardia's profile list read for a web device (on a worker), kept for the next update.
    pub fn mobile_browser_profiles(
        &self,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<ArdiaProfile>, String>> {
        let ops = self.browser_ui.ops.clone();
        cx.background_executor().spawn(async move {
            ops.ardia_profiles()
                .map_err(|_| "Ardia is closed".to_owned())
        })
    }

    /// Keeps the profiles Ardia listed for a web device.
    pub fn remember_browser_profiles(&mut self, profiles: Vec<ArdiaProfile>) {
        self.browser_ui.remote_profiles = profiles;
    }

    /// `mono.browserSettings`: the Mono's browser setting, the profiles the desktop knows,
    /// whether raising is allowed from the web, and the Full auto warning to show before it.
    pub fn mobile_browser_settings(&self, id: &str) -> Result<Value, String> {
        let mono = self.roster.get(id).ok_or("Mono is no longer available")?;
        let setting = mono.browser.clone().unwrap_or_default();
        let profiles: Vec<Value> = self
            .known_browser_profiles()
            .into_iter()
            .map(|p| json!({"id": p.id, "name": p.name}))
            .collect();
        Ok(json!({
            "monoId": id,
            "setting": web_setup::view(&setting),
            "profiles": profiles,
            // Always true: raising needs only a passkey ticket now. Kept for web clients that
            // still read it (they hide the raise controls while it is false).
            "setupAllowed": true,
            "levels": BrowserLevel::ALL
                .iter()
                .map(|level| json!({"id": level.id(), "label": level.label(), "explanation": level.explanation()}))
                .collect::<Vec<_>>(),
            "fullAutoWarning": BrowserLevel::FULL_AUTO_WARNING,
        }))
    }

    /// `mono.browserUpdate`: applies the change when `grant` allows it, saves it, and writes it
    /// to the Mono's browser activity log as `device` changed it.
    pub fn mobile_browser_update(
        &mut self,
        id: &str,
        params: &Value,
        grant: Grant,
        device: &str,
        cx: &mut Context<Self>,
    ) -> Result<BrowserChanged, Refusal> {
        let change = web_setup::parse(params)?;
        let mono = self
            .roster
            .get(id)
            .ok_or(Refusal::Invalid("Mono is no longer available"))?;
        let label = mono.label();
        let before: MonoBrowser = mono.browser.clone().unwrap_or_default();
        let after = web_setup::apply(&before, &change, &self.known_browser_profiles(), grant)?;
        let summary = web_setup::describe(&before, &after);
        let raised = web_setup::raised(&before, &after);
        if before != after {
            let next = after.clone();
            self.browser_edit_mono(id, cx, move |setting| *setting = next);
            if let Ok(store) = self.browser_store() {
                let _ = store.record(
                    id,
                    &AuditEntry {
                        ts_ms: monocode_core::time::now_ms(),
                        session_id: 0,
                        tool: "settings".into(),
                        url: String::new(),
                        summary: format!("Changed from {device}: {summary}"),
                    },
                );
            }
            if self.active.as_deref() == Some(id) {
                self.browser_refresh(cx);
            }
        }
        Ok(BrowserChanged {
            mono: label,
            summary,
            raised,
        })
    }
}
