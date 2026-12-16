//! `vault.*`: the zptah Vault from a paired device. The host has already checked the method's
//! class (every vault call is Control) and, for a `vault.reveal` that carried one, the passkey
//! ticket (`ticketVerified`, set only by the host). The app checks again what it alone can
//! resolve: Control for every call, and for a reveal a web device with a verified ticket.
//!
//! A value goes in with `vault.add` and `vault.update` and comes out only through
//! `vault.reveal`; it is never put in an error, a log line, a notice or any other reply.
use super::*;
use monocode_core::mono::browser::web_setup::TICKET_VERIFIED;
use monocode_core::mono::vault::{self, Vault};

/// Opens the vault of the native store. Never on the UI thread: the store lock may be held.
fn vault_of(store: &Database) -> Result<Vault, String> {
    Vault::for_store(&*locked(store)?)
}

/// Whether `device` may read a vault value back: a web device with Control whose call the host
/// marked as carrying a verified passkey ticket. A phone has no passkey.
fn reveal_allowed(device: &DeviceContext, params: &Value) -> Result<(), Failure> {
    if device.permission != policy::Permission::Control {
        return Err(policy::Code::ReadOnly.failure());
    }
    if device.kind != DeviceKind::Web {
        return Err(policy::Code::Forbidden.failure());
    }
    if params[TICKET_VERIFIED] != true {
        return Err(policy::Code::FreshRequired.failure());
    }
    Ok(())
}

/// A vault error for the device: a missing entry carries `not_found`, the rest the core's text
/// (which never holds a value).
fn vault_failure(error: String) -> Failure {
    if error == NOT_FOUND {
        Failure::coded(policy::Code::NotFound.as_str(), error)
    } else {
        Failure::from(error)
    }
}

/// The core's text for a missing entry (`mono::vault`).
const NOT_FOUND: &str = "No vault entry has that name or id.";

impl Shell {
    /// `vault.list`, `vault.add`, `vault.update`, `vault.remove` and `vault.reveal`.
    pub(super) fn mobile_vault(&mut self, request: Request, cx: &mut Context<Self>) {
        if request.device.permission != policy::Permission::Control {
            return request.reply(Err(policy::Code::ReadOnly.failure()));
        }
        let method = request.method.clone();
        let reveal = method == "vault.reveal";
        if reveal && let Err(failure) = reveal_allowed(&request.device, &request.params) {
            return request.reply(Err(failure));
        }
        let store = self.store.clone();
        let params = request.params.clone();
        let work = cx.background_executor().spawn(async move {
            let vault = vault_of(&store)?;
            if method == "vault.reveal" {
                let name = params["name"].as_str().unwrap_or_default();
                let (meta, value) = vault.reveal(name)?;
                return Ok((Some(meta.name), json!({"value": value.as_str()})));
            }
            vault::call(&vault, &method, &params).map(|answer| (None, answer))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            if let Ok((Some(name), _)) = &result {
                // The person at this computer hears that a value left it, never the value.
                let device = request.device.id.clone();
                let name = name.clone();
                let _ = this.update(cx, |this, cx| {
                    let device_name = this.mobile_device_name(&device);
                    this.remote_notice(
                        "monocode-remote-vault",
                        "Vault value revealed",
                        &format!("{device_name} revealed the vault entry {name}."),
                        cx,
                    );
                });
            }
            request.reply(result.map(|(_, answer)| answer).map_err(vault_failure));
        })
        .detach();
    }
}
