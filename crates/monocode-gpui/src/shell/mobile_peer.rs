//! A call of a peer desktop, served by this desktop as an executor: `peer.hello`,
//! `peer.roster`, `peer.status`, `peer.command.send` and `peer.command.status`. Anything else
//! is denied. The core host already checked the feature switch, the deny list, the confirmed
//! row and `policy::authorize_peer`; this checks them once more (the row may have changed
//! since), builds the answers from the roster and the sessions of this app, limited to the
//! peer's selection and sanitized (`peer_link::executor`), and hands a command to the owning
//! Mono through the manager (`Monos::peer_command_send`).
//!
//! The answers read the shell and the manager reads the shell too, so a call runs in a deferred
//! task, never inside a shell update (that would borrow the shell twice).
use super::*;
use crate::monos::{
    Monos,
    peer_exec::{self, SweepScope},
};
use crate::settings::SettingsEvent;
use gpui::Entity;
use monocode_core::mobile::{
    host::{Device, MobileHost, PeerCall, PeerStartGrant, PeerStatus},
    peer_access::PeerDenylist,
    peer_link::executor::{
        self, ExecutorData, SourceExchange, SourceMono, SourceProject, SourceSession, StaticData,
    },
    peer_wire::{
        self, CommandSend, CommandStatusRequest, DirectSend, Hello, Refusal, StartSend,
        StatusRequest,
    },
    policy::{Code, Denial, PeerFlags},
    web_link::attached_host,
};
use serde::Serialize;
use serde_json::Value;

/// What this desktop tells a peer about itself in `peer.hello`.
pub(crate) struct PeerIdentity {
    pub desktop_id: String,
    pub name: String,
    pub version: String,
}

/// One call after the host's checks: the peer's current row, the toggles and the deny list as
/// they are now.
pub(crate) struct PeerRequest {
    pub row: Device,
    pub flags: PeerFlags,
    pub deny: PeerDenylist,
    pub method: String,
    pub params: Value,
}

/// The executor's data as the live app has it: the sessions and Monos of the shell, and the text
/// of a session read from the store only when `peer.readSession` asks for it.
pub(crate) struct AppData {
    pub base: StaticData,
    pub store: crate::runtime::Database,
}

impl ExecutorData for AppData {
    fn monos(&self) -> Vec<SourceMono> {
        self.base.monos()
    }
    fn sessions(&self) -> Vec<SourceSession> {
        self.base.sessions()
    }
    fn exchanges(&self, session_id: i64, limit: usize) -> Option<Vec<SourceExchange>> {
        peer_exec::session_exchanges(&self.store, session_id, limit)
    }
    fn project_path(&self, id: &str) -> Option<SourceProject> {
        self.base.project_path(id)
    }
}

fn invalid() -> Denial {
    Denial {
        code: Code::Unsupported,
        error: "Invalid peer request".into(),
    }
}

/// A refusal of a read becomes the denial the peer sees.
fn denial_of(refusal: Refusal) -> Denial {
    match refusal {
        Refusal::NotSelected => Denial::new(Code::NotSelected),
        Refusal::Revoked | Refusal::Disabled => Denial::new(Code::Revoked),
        _ => Denial::new(Code::Forbidden),
    }
}

fn to_value(value: impl Serialize) -> Result<Value, Denial> {
    serde_json::to_value(value).map_err(|_| invalid())
}

/// Answers one call. `data` is the executor's sessions and Monos, `now_ms` the clock of the
/// clock window and the rate cap: both are parameters, so a test injects them.
pub(crate) fn serve(
    request: &PeerRequest,
    data: &dyn ExecutorData,
    identity: &PeerIdentity,
    monos: &Entity<Monos>,
    now_ms: u64,
    cx: &mut App,
) -> Result<Value, Denial> {
    let PeerRequest {
        row,
        flags,
        deny,
        method,
        params,
    } = request;
    // `peer.readSession` checks the grant and the selection itself and audits every call.
    if method == peer_wire::READ_SESSION {
        return to_value(peer_exec::peer_read_session(data, row, flags, params)?);
    }
    // The same checks the host ran, on the row as it is now. A method outside `PEER_METHODS`
    // (every browser method, every `chief.*`) is refused here.
    executor::authorize(row, method, params, flags)?;
    let peer_id = row
        .server_device_id
        .clone()
        .ok_or_else(|| Denial::new(Code::Revoked))?;
    match method.as_str() {
        peer_wire::HELLO => {
            let hello: Hello = serde_json::from_value(params.clone()).unwrap_or(Hello {
                proto: peer_wire::PROTO,
                name: String::new(),
            });
            to_value(executor::hello(
                &hello,
                &identity.desktop_id,
                &identity.name,
                &identity.version,
            ))
        }
        peer_wire::ROSTER => to_value(executor::roster(data, row, flags)),
        peer_wire::STATUS => {
            let status: StatusRequest =
                serde_json::from_value(params.clone()).map_err(|_| invalid())?;
            to_value(executor::status_with(data, row, flags, &status).map_err(denial_of)?)
        }
        peer_wire::COMMAND_SEND => {
            let send: CommandSend =
                serde_json::from_value(params.clone()).map_err(|_| invalid())?;
            let reply = monos.update(cx, |monos, cx| {
                monos.peer_command_send(&send, row, flags, deny, data, now_ms, cx)
            });
            Ok(reply.to_value())
        }
        peer_wire::START => {
            let start: StartSend = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
            // The host adds a Mono the executor created to the peer's selection (a peer request
            // never names one). The host is read here, before the manager is borrowed.
            let host = attached_host();
            let granted = std::cell::RefCell::new(None::<(String, Device)>);
            let reply = monos.update(cx, |monos, cx| {
                let mut grant =
                    |peer: &str, mono: &str, alive: &[String]| -> Result<Device, String> {
                        let row = match &host {
                            Some(host) => host.peer_grant_created_mono(
                                peer,
                                mono,
                                alive,
                                monocode_core::mono::peer_commands::MONO_CREATE_CAP,
                            )?,
                            // No host: the same pure rule on the row this call carries (the app's
                            // tests), so a created Mono is never granted by anything else.
                            None => {
                                let mut next = row.clone();
                                monocode_core::mono::peer_commands::grant_created_mono(
                                    &mut next,
                                    flags,
                                    deny,
                                    mono,
                                    alive,
                                    monocode_core::mono::peer_commands::MONO_CREATE_CAP,
                                )?;
                                next
                            }
                        };
                        *granted.borrow_mut() = Some((peer.to_owned(), row.clone()));
                        Ok(row)
                    };
                monos.peer_start_send(&start, row, flags, deny, data, now_ms, &mut grant, cx)
            });
            if host.is_none()
                && let Some((_, next)) = granted.into_inner()
            {
                peer_exec::apply_test_grant(cx, next);
            }
            Ok(reply.to_value())
        }
        peer_wire::DIRECT_SEND => {
            let send: DirectSend = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
            let reply = monos.update(cx, |monos, cx| {
                monos.peer_direct_send(&send, row, flags, deny, data, now_ms, cx)
            });
            Ok(reply.to_value())
        }
        peer_wire::COMMAND_STATUS => {
            let status: CommandStatusRequest =
                serde_json::from_value(params.clone()).map_err(|_| invalid())?;
            let answer =
                executor::command_status(&monos.read(cx).roster.peer_commands, &peer_id, &status);
            to_value(answer)
        }
        _ => Err(Denial::new(Code::Forbidden)),
    }
}

impl Shell {
    /// The sessions and Monos of this app as the executor's data source reports them. Reads the
    /// shell and the manager: never call it inside a shell update.
    pub(crate) fn peer_source_data(&self, cx: &App) -> StaticData {
        let catalog = self.chief_catalog(cx);
        let sessions = catalog
            .sessions
            .iter()
            .map(|fact| SourceSession {
                id: fact.id,
                title: fact.title.clone(),
                project_id: Shell::mobile_project_id(&fact.project),
                project: fact.project_name.clone(),
                branch: fact
                    .live
                    .as_ref()
                    .and_then(|live| live.metadata.branch.clone()),
                busy: fact.live.as_ref().is_some_and(|live| live.busy),
                updated_at: fact.updated_at,
            })
            .collect();
        let monos = self
            .monos
            .as_ref()
            .map(|monos| {
                let projects: Vec<(String, String)> = catalog.projects.clone();
                monos.read(cx).peer_source_monos(&projects, cx)
            })
            .unwrap_or_default();
        // The projects a start may name, by the id `peer.roster` lists and the folder it is here.
        let projects = catalog
            .projects
            .iter()
            .map(|(path, name)| SourceProject {
                id: Shell::mobile_project_id(path),
                path: path.clone(),
                name: name.clone(),
            })
            .collect();
        StaticData {
            monos,
            sessions,
            projects,
        }
    }

    /// A call of a confirmed peer desktop, from the host. Answered in a deferred task.
    pub(super) fn handle_peer_call(&mut self, call: PeerCall, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.clone() else {
            return call.reply(Err(Denial::new(Code::Disabled)));
        };
        let shell = cx.weak_entity();
        cx.defer(move |cx| {
            let result = peer_call_now(&call, &shell, &monos, cx);
            call.reply(result);
        });
    }
}

fn peer_call_now(
    call: &PeerCall,
    shell: &gpui::WeakEntity<Shell>,
    monos: &Entity<Monos>,
    cx: &mut App,
) -> Result<Value, Denial> {
    let peer_id = call
        .device
        .server_device_id
        .clone()
        .ok_or_else(|| Denial::new(Code::Revoked))?;
    // The peer as it is now: a revoke between the host's check and this task ends the call.
    let access = peer_exec::current(cx).ok_or_else(|| Denial::new(Code::Disabled))?;
    let row = access
        .row(&peer_id)
        .filter(|row| !access.deny.contains(&row.fingerprint))
        .ok_or_else(|| Denial::new(Code::Revoked))?;
    let (data, identity) = shell
        .read_with(cx, |shell, cx| {
            (
                AppData {
                    base: shell.peer_source_data(cx),
                    store: shell.store.clone(),
                },
                shell.peer_identity(),
            )
        })
        .map_err(|_| Denial::new(Code::Busy))?;
    let request = PeerRequest {
        row,
        flags: access.flags,
        deny: access.deny.clone(),
        method: call.method.clone(),
        params: call.params.clone(),
    };
    serve(
        &request,
        &data,
        &identity,
        monos,
        monocode_core::time::now_ms(),
        cx,
    )
}

impl Shell {
    /// Reads the Settings context again whenever a peer joins or leaves the room, so the Desktop
    /// peers page shows online or offline without polling.
    pub(super) fn watch_peer_presence(&mut self, host: &MobileHost, cx: &mut Context<Self>) {
        // The counter's value means nothing; each change is one refresh. The loop ends when the
        // host drops its sender or the shell is gone.
        let mut changes = host.peer_presence_changes();
        cx.spawn(async move |this, cx| {
            while changes.changed().await.is_ok() {
                if this.update(cx, |this, cx| this.sync_settings(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn peer_identity(&self) -> PeerIdentity {
        let status = attached_host().map(|host| host.web_status());
        PeerIdentity {
            desktop_id: status
                .as_ref()
                .and_then(|status| status.desktop_id.clone())
                .unwrap_or_default(),
            name: monocode_core::mobile::host::name(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}

// ---- Settings: the Desktop peers section ----

/// Which peer commands a sweep ends, owned so a deferred task can carry it.
enum Sweep {
    Peer {
        peer_id: String,
        fingerprint: String,
    },
    All,
}

impl Shell {
    /// What Settings shows of the desktop peers feature, `None` without a mobile host.
    pub(super) fn peer_status(&self) -> Option<PeerStatus> {
        attached_host().map(|host| host.peer_status())
    }

    /// Runs the revoke sweep in a deferred task (it reads the shell, so never inside a shell
    /// update): the unsent commands of the peer (or of every peer) fail with `revoked`, and
    /// their outbox and follow-up entries go.
    fn peer_sweep(&mut self, sweep: Sweep, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.clone() else {
            return;
        };
        cx.defer(move |cx| {
            monos.update(cx, |monos, cx| {
                let scope = match &sweep {
                    Sweep::Peer {
                        peer_id,
                        fingerprint,
                    } => SweepScope::Peer {
                        peer_id,
                        fingerprint,
                    },
                    Sweep::All => SweepScope::All,
                };
                monos.peer_revoke_sweep(scope, cx);
            });
        });
    }

    /// Ends the commands of every peer this desktop no longer serves (a revoke seen through the
    /// grants refresh, a feature switch, a lost permission). Run on the host's timer.
    pub(super) fn peer_housekeeping(&mut self, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.clone() else {
            return;
        };
        // The sessions are read here, in the shell, then handed to the manager. The catalog is
        // not built while nothing can be pushed to (feature off or no confirmed peer).
        let data = if peer_exec::current(cx).is_some_and(|access| access.has_pushable()) {
            self.peer_source_data(cx)
        } else {
            StaticData::default()
        };
        cx.defer(move |cx| {
            monos.update(cx, |monos, cx| {
                monos.peer_sweep_unadmitted(cx);
                monos.peer_push_flips(&data, monocode_core::time::now_ms(), cx);
            });
        });
    }

    /// Runs a blocking host call off the UI thread, then reads the settings again. `done` runs
    /// on the UI thread with the call's value, and an error is shown on the Web app page.
    fn peer_action<T: Send + 'static>(
        &mut self,
        label: &'static str,
        cx: &mut Context<Self>,
        work: impl FnOnce(MobileHost) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(host) = attached_host() else {
            self.set_peer_notice(Some("Desktop peers are not available.".into()), cx);
            return;
        };
        let task = cx.background_executor().spawn(async move { work(host) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(value) => {
                    done(this, value, cx);
                    this.set_peer_notice(None, cx);
                }
                Err(error) => {
                    this.set_peer_notice(Some(format!("Desktop peers: {label}: {error}")), cx)
                }
            });
        })
        .detach();
    }

    /// Routes the Desktop peers events of the Settings page.
    pub(super) fn peer_settings_event(&mut self, event: &SettingsEvent, cx: &mut Context<Self>) {
        match event {
            SettingsEvent::PeerSetEnabled(on) => {
                let on = *on;
                self.peer_action(
                    "Switch",
                    cx,
                    move |host| {
                        host.set_desktop_peers(on)?;
                        if !on {
                            // The live peers get a BYE; their rows stay for switching it on again.
                            host.peer_close_all();
                        }
                        Ok(())
                    },
                    move |this, (), cx| {
                        if !on {
                            this.peer_sweep(Sweep::All, cx);
                        }
                    },
                );
            }
            SettingsEvent::PeerSetAcceptCommands(on) => {
                let on = *on;
                self.peer_action(
                    "Accept commands",
                    cx,
                    move |host| host.set_accept_peer_commands(on),
                    |this, (), cx| this.peer_housekeeping(cx),
                );
            }
            SettingsEvent::PeerSetAcceptStarts(on) => {
                let on = *on;
                // Turning it off ends the starts that waited for it, at once.
                self.peer_action(
                    "Accept session starts",
                    cx,
                    move |host| host.set_accept_peer_starts(on),
                    |this, (), cx| this.peer_housekeeping(cx),
                );
            }
            SettingsEvent::PeerSetAcceptDirect(on) => {
                let on = *on;
                // Turning it off ends the direct sends that waited for it, at once.
                self.peer_action(
                    "Accept direct sends",
                    cx,
                    move |host| host.set_accept_peer_direct(on),
                    |this, (), cx| this.peer_housekeeping(cx),
                );
            }
            SettingsEvent::PeerConfirm {
                fingerprint,
                permission,
                projects,
                monos,
                accept_commands,
                accept_starts,
                accept_mono_create,
                accept_direct,
            } => {
                let (fingerprint, permission) = (fingerprint.clone(), *permission);
                let (projects, monos, accept) = (projects.clone(), monos.clone(), *accept_commands);
                let starts = PeerStartGrant {
                    accept_starts: *accept_starts,
                    accept_mono_create: *accept_mono_create,
                    accept_direct: *accept_direct,
                };
                self.peer_action(
                    "Confirm",
                    cx,
                    move |host| {
                        host.peer_confirm_with(
                            &fingerprint,
                            permission,
                            projects,
                            monos,
                            accept,
                            starts,
                        )
                        .map(|_| ())
                    },
                    |_, (), _| {},
                );
            }
            SettingsEvent::PeerSetAccess {
                device_id,
                permission,
                projects,
                monos,
                accept_commands,
                accept_starts,
                accept_mono_create,
                read_sessions,
                accept_direct,
            } => {
                let (device_id, permission) = (device_id.clone(), *permission);
                let (projects, monos, accept) = (projects.clone(), monos.clone(), *accept_commands);
                let reads = *read_sessions;
                let starts = PeerStartGrant {
                    accept_starts: *accept_starts,
                    accept_mono_create: *accept_mono_create,
                    accept_direct: *accept_direct,
                };
                self.peer_action(
                    "Change",
                    cx,
                    move |host| {
                        host.peer_set_access_with(
                            &device_id,
                            permission,
                            projects,
                            monos,
                            accept,
                            reads,
                            Some(starts),
                        )
                        .map(|_| ())
                    },
                    // A lost permission ends the commands and starts that waited for it.
                    |this, (), cx| this.peer_housekeeping(cx),
                );
            }
            SettingsEvent::PeerDeny(fingerprint) => {
                let fingerprint = fingerprint.clone();
                self.peer_action(
                    "Deny",
                    cx,
                    move |host| host.peer_deny_pending(&fingerprint),
                    |_, (), _| {},
                );
            }
            SettingsEvent::PeerRevoke(device_id) => {
                let device_id = device_id.clone();
                self.peer_action(
                    "Revoke",
                    cx,
                    move |host| host.peer_revoke(&device_id),
                    |this, row, cx| {
                        if let Some(peer_id) = row.server_device_id {
                            this.peer_sweep(
                                Sweep::Peer {
                                    peer_id,
                                    fingerprint: row.fingerprint,
                                },
                                cx,
                            );
                        }
                    },
                );
            }
            SettingsEvent::PeerAllowAgain(fingerprint) => {
                let fingerprint = fingerprint.clone();
                self.peer_action(
                    "Allow again",
                    cx,
                    move |host| host.allow_peer_again(&fingerprint).map(|_| ()),
                    |_, (), _| {},
                );
            }
            _ => {}
        }
    }

    /// Shows an error of a Desktop peers action on the Web app page, and reads the status again.
    fn set_peer_notice(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        self.web_set_notice_pub(notice, cx);
    }
}
