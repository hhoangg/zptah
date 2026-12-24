//! `vault.*`: the zptah Vault from a paired device. The host has already checked the method's
//! class (every vault call is Control) and, for a call that carried one, the passkey ticket
//! (`ticketVerified`, set only by the host). The app checks again what it alone can resolve:
//! Control for every call, and a web device with a verified ticket for a reveal and for a change
//! that removes an entry or changes its site or value (otherwise a device could re-point an entry
//! and have a Mono type it on another site, which would make the passkey on a reveal moot). Every
//! change from a device is told to the person at the computer.
//!
//! A value goes in with `vault.add` and `vault.update` and comes out only through
//! `vault.reveal`; it is never put in an error, a log line, a notice or any other reply.
//! `vault.add` sent again under its command ID (the reply was lost) gets the first answer; the
//! receipt keeps a keyed digest of the value, never the value.
use std::hash::BuildHasher;

use super::*;
use monocode_core::mono::browser::web_setup::TICKET_VERIFIED;
use monocode_core::mono::vault::{self, Vault};

/// Opens the vault of the native store. Never on the UI thread: the store lock may be held.
fn vault_of(store: &Database) -> Result<Vault, String> {
    Vault::for_store(&*locked(store)?)
}

/// Whether `device` may read a vault value back, or remove or re-point an entry: a web device
/// with Control whose call the host marked as carrying a verified passkey ticket. A phone has no
/// passkey.
fn ticket_allowed(device: &DeviceContext, params: &Value) -> Result<(), Failure> {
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
        let needs_ticket = method == "vault.reveal"
            || monocode_core::mono::autonomy::vault_change_needs_ticket(&method, &request.params);
        if needs_ticket && let Err(failure) = ticket_allowed(&request.device, &request.params) {
            return request.reply(Err(failure));
        }
        let receipt = (method == "vault.add").then(|| self.vault_signature(&request));
        if let Some(signature) = &receipt {
            match self.mobile.receipts.get(&request.command_id) {
                Some(Receipt::Pending(seen) | Receipt::Done(seen, _)) if seen != signature => {
                    return request.reply(Err(
                        "Command ID was already used with different input".into()
                    ));
                }
                Some(Receipt::Done(_, result)) => return request.reply(result.clone()),
                Some(Receipt::Pending(_)) => {
                    return request
                        .reply(Err("Desktop is still working on this; try again".into()));
                }
                None => self.keep_pending_receipt(&request.command_id, signature.clone()),
            }
        }
        let store = self.store.clone();
        let params = request.params.clone();
        let call = method.clone();
        let work = cx.background_executor().spawn(async move {
            let vault = vault_of(&store)?;
            if call == "vault.reveal" {
                let name = params["name"].as_str().unwrap_or_default();
                let (meta, value) = vault.reveal(name)?;
                return Ok((Some(meta.name), json!({"value": value.as_str()})));
            }
            let answer = vault::call(&vault, &call, &params)?;
            let name = ["added", "updated", "removed"]
                .iter()
                .find_map(|key| answer[*key]["name"].as_str())
                .map(str::to_owned);
            Ok((name, answer))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            if let Ok((Some(name), _)) = &result {
                // The person at this computer hears what a device did to the vault, never a value.
                let device = request.device.id.clone();
                let name = name.clone();
                let (title, did) = match method.as_str() {
                    "vault.reveal" => ("Vault value revealed", "revealed"),
                    "vault.add" => ("Vault entry added", "added"),
                    "vault.update" => ("Vault entry changed", "changed"),
                    _ => ("Vault entry removed", "removed"),
                };
                let _ = this.update(cx, |this, cx| {
                    let device_name = this.mobile_device_name(&device);
                    this.remote_notice(
                        "monocode-remote-vault",
                        title,
                        &format!("{device_name} {did} the vault entry {name}."),
                        cx,
                    );
                });
            }
            let result = result.map(|(_, answer)| answer).map_err(vault_failure);
            if let Some(signature) = receipt {
                // A failed add may be sent again under the same ID.
                let _ = this.update(cx, |this, _| match &result {
                    Ok(_) => {
                        this.mobile.receipts.insert(
                            request.command_id.clone(),
                            Receipt::Done(signature, result.clone()),
                        );
                    }
                    Err(_) => {
                        this.mobile.receipts.remove(&request.command_id);
                    }
                });
            }
            request.reply(result);
        })
        .detach();
    }

    /// What a `vault.add` receipt compares: the call, with a digest in place of the value.
    fn vault_signature(&self, request: &Request) -> String {
        let mut params = request.params.clone();
        if let Some(value) = params.get_mut("value") {
            *value = json!(self.mobile.secret_digest.hash_one(value.to_string()));
        }
        json!([request.method, params]).to_string()
    }
}
