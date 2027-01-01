//! Settings > Browser > Ardia profiles: Ardia's profiles, which Monos use each one, whether the
//! Slack Dot contact does, and "New Ardia profile…". While Ardia cannot be asked it shows the
//! profiles saved on this computer. Nothing is renamed or deleted here.
use super::browser_ui::{action, note};
use super::panels::card;
use super::*;
use crate::ardia_profiles::{NewProfileDialog, NewProfileEvent, new_profile_button, unavailable};
use monocode_core::mono::browser::ardia::{ArdiaProfile, Readiness};
use monocode_core::slack::{browser_send::pick_profile, watch};

const SUBTITLE: &str = "The profiles of your Ardia browser, each with its own sign-ins.";

/// What the page read last.
#[derive(Clone)]
struct Listing {
    profiles: Result<Vec<ArdiaProfile>, Readiness>,
    /// The name and the saved profile of each Dot that is set (no profile: the only one).
    dots: Vec<(String, String)>,
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileRow {
    pub name: String,
    pub monos: Vec<String>,
    /// The names of the Dots that are written to in it.
    pub dots: Vec<String>,
}

impl ProfileRow {
    pub fn used_by(&self) -> String {
        if self.monos.is_empty() {
            "Not used by any Mono".into()
        } else {
            format!("Used by {}", self.monos.join(", "))
        }
    }

    pub fn usage(&self) -> String {
        if self.dots.is_empty() {
            self.used_by()
        } else {
            format!(
                "{} · Used for Dot: {}",
                self.used_by(),
                self.dots.join(", ")
            )
        }
    }
}

pub struct ArdiaProfilesSettings {
    monos: Entity<Monos>,
    listing: Option<Listing>,
    loading: bool,
    generation: u64,
    dialog: Option<(Entity<NewProfileDialog>, Subscription)>,
    created: Option<String>,
    _observe: Subscription,
}

impl ArdiaProfilesSettings {
    pub fn new(monos: Entity<Monos>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&monos, |_, _, cx| cx.notify());
        Self {
            monos,
            listing: None,
            loading: false,
            generation: 0,
            dialog: None,
            created: None,
            _observe: observe,
        }
    }

    /// The Name field of the open dialog (tests type into it).
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_profile_name(&self, cx: &App) -> Option<Entity<crate::input::Input>> {
        self.dialog
            .as_ref()
            .map(|(dialog, _)| dialog.read(cx).name_field())
    }

    /// Asks Ardia for its profiles on a worker. It never launches Ardia.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.loading = true;
        let generation = self.generation;
        let monos = self.monos.read(cx);
        let ops = monos.browser_ui.profile_ops();
        let store = monos.store.clone();
        let work = cx.background_executor().spawn(async move {
            let dots = locked(&store)
                .and_then(|store| watch::Shared::for_store(&store))
                .map(|shared| shared.snapshot().dots)
                .unwrap_or_default()
                .into_iter()
                .filter(|dot| !dot.user_id.is_empty())
                .map(|dot| (dot.name, dot.browser_profile))
                .collect();
            Listing {
                profiles: ops.ardia_profiles(),
                dots,
            }
        });
        cx.spawn(async move |this, cx| {
            let listing = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.loading = false;
                    this.listing = Some(listing);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Ardia's profiles, or while it cannot be asked the ones saved for Monos and for Dot.
    pub fn rows(&self, cx: &App) -> Vec<ProfileRow> {
        let Some(listing) = &self.listing else {
            return Vec::new();
        };
        let monos: Vec<(String, String, String)> = self
            .monos
            .read(cx)
            .roster
            .monos
            .iter()
            .filter_map(|mono| {
                mono.browser
                    .as_ref()
                    .filter(|b| b.enabled)
                    .map(|b| (mono, b))
            })
            // A Mono is listed under every profile it may use.
            .flat_map(|(mono, browser)| {
                let label = mono.label();
                browser
                    .allowed_profiles()
                    .into_iter()
                    .map(move |p| (label.clone(), p.id, p.name))
            })
            .collect();
        let profiles = match &listing.profiles {
            Ok(profiles) => profiles.clone(),
            Err(_) => {
                let mut saved: Vec<ArdiaProfile> = Vec::new();
                for (_, id, name) in &monos {
                    if !saved.iter().any(|p| &p.id == id) {
                        saved.push(ArdiaProfile {
                            id: id.clone(),
                            name: name.clone(),
                        });
                    }
                }
                for (_, dot) in listing.dots.iter().filter(|(_, dot)| !dot.is_empty()) {
                    if pick_profile(dot, &saved).is_err() {
                        saved.push(ArdiaProfile {
                            id: dot.clone(),
                            name: String::new(),
                        });
                    }
                }
                saved
            }
        };
        let dots: Vec<(String, String)> = listing
            .dots
            .iter()
            .filter_map(|(name, dot)| Some((name.clone(), pick_profile(dot, &profiles).ok()?)))
            .collect();
        profiles
            .into_iter()
            .map(|profile| ProfileRow {
                monos: monos
                    .iter()
                    .filter(|(_, id, _)| *id == profile.id)
                    .map(|(mono, _, _)| mono.clone())
                    .collect(),
                dots: dots
                    .iter()
                    .filter(|(_, id)| *id == profile.id)
                    .map(|(name, _)| name.clone())
                    .collect(),
                name: if profile.name.is_empty() {
                    profile.id
                } else {
                    profile.name
                },
            })
            .collect()
    }

    fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ops = self.monos.read(cx).browser_ui.profile_ops();
        let dialog = cx.new(|cx| NewProfileDialog::new(ops, window, cx));
        let events = cx.subscribe(&dialog, |this, _, event: &NewProfileEvent, cx| {
            match event {
                NewProfileEvent::Created(made) => {
                    this.created = Some(made.name.clone());
                    this.dialog = None;
                    this.refresh(cx);
                }
                NewProfileEvent::Failed => this.refresh(cx),
                NewProfileEvent::Closed => this.dialog = None,
            }
            cx.notify();
        });
        self.created = None;
        self.dialog = Some((dialog, events));
        cx.notify();
    }
}

impl Render for ArdiaProfilesSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.listing.is_none() && !self.loading {
            self.refresh(cx);
        }
        let ready = self.listing.as_ref().is_some_and(|l| l.profiles.is_ok());
        let reason = self.listing.as_ref().and_then(|l| unavailable(&l.profiles));
        let button = new_profile_button("ardia-profiles-new", ready).when(ready, |d| {
            d.on_click(cx.listener(|this, _, window, cx| this.open_dialog(window, cx)))
        });
        let rows = self.rows(cx);
        let mut list = card();
        if self.listing.is_none() {
            list = list.child(div().px_3().py_2().child(note(
                "ardia-profiles-checking",
                "Checking Ardia...",
                0.6,
            )));
        } else if rows.is_empty() {
            list = list.child(div().px_3().py_2().child(note(
                "ardia-profiles-empty",
                "No profiles are known.",
                0.6,
            )));
        }
        for (index, row) in rows.into_iter().enumerate() {
            let usage = row.usage();
            list = list.child(
                div()
                    .id(("ardia-profiles-row", index))
                    .debug_selector(move || format!("ardia-profiles-row-{index}"))
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(content(0.9))
                            .child(row.name),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(content(0.5))
                            .child(usage),
                    ),
            );
        }
        div()
            .id("ardia-profiles-page")
            .debug_selector(|| "ardia-profiles-page".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(note("ardia-profiles-subtitle", SUBTITLE, 0.55))
            .child(
                div().flex().items_center().gap_2().child(button).child(
                    action("ardia-profiles-retry", "Try again")
                        .text_size(px(12.))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                ),
            )
            .children(reason.map(|why| note("ardia-profiles-reason", why, 0.6)))
            .children(self.created.as_ref().map(|name| {
                note(
                    "ardia-profiles-created",
                    format!("{name} was created in Ardia. Open Ardia to sign in."),
                    0.8,
                )
            }))
            .child(list)
            .children(self.dialog.as_ref().map(|(dialog, _)| dialog.clone()))
    }
}
