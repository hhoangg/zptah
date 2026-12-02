//! `mono.browserSettings` and `mono.browserUpdate`: a Mono's browser settings from a paired web
//! device. The host has already checked Control, the device's Mono selection and, for a call that
//! carried one, the passkey ticket (`ticketVerified`). The rules themselves are in
//! `monocode_core::mono::browser::web_setup`; every applied change is audited and shown to the
//! person at this computer.
use super::*;
use monocode_core::mono::browser::web_setup::{Grant, TICKET_VERIFIED};

impl Shell {
    /// `mono.browserSettings`: reads Ardia's profile list on a worker first (ids and names
    /// only), so a Mono made on the phone can choose one right away.
    pub(super) fn mobile_browser_settings(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let profiles = monos.update(cx, |monos, cx| monos.mobile_browser_profiles(cx));
        cx.spawn(async move |_, cx| {
            let profiles = profiles.await;
            let result = monos.update(cx, |monos, _| {
                if let Ok(profiles) = profiles {
                    monos.remember_browser_profiles(profiles);
                }
                monos.mobile_browser_settings(&id)
            });
            request.reply(result.map_err(Failure::from));
        })
        .detach();
    }

    /// `mono.browserUpdate`: applies a change the rules allow. Only a web device's call can carry
    /// a verified ticket (the host sets the flag and drops a device's own copy), so a phone can
    /// only lower.
    pub(super) fn mobile_browser_update(&mut self, request: Request, cx: &mut Context<Self>) {
        let id = string(&request.params, "monoId").unwrap_or_default();
        if !in_selection(&request.device.monos, &id) {
            return request.reply(Err(not_selected()));
        }
        if request.device.permission != policy::Permission::Control {
            return request.reply(Err(policy::Code::ReadOnly.failure()));
        }
        let Some(monos) = self.monos.clone() else {
            return request.reply(Err("Mono is no longer available".into()));
        };
        let grant = Grant {
            setup_allowed: policy::flags().remote_browser_setup,
            ticket: request.device.kind == DeviceKind::Web
                && request.params[TICKET_VERIFIED].as_bool() == Some(true),
        };
        let device_name = self.mobile_device_name(&request.device.id);
        let result = monos.update(cx, |monos, cx| {
            monos.mobile_browser_update(&id, &request.params, grant, &device_name, cx)
        });
        let fingerprint = self
            .mobile
            .host
            .as_ref()
            .and_then(|host| {
                host.status()
                    .devices
                    .into_iter()
                    .find(|device| device.id == request.device.id)
            })
            .map(|device| device.fingerprint)
            .unwrap_or_default();
        let changed = match result {
            Ok(changed) => changed,
            Err(refusal) => {
                // A raise a Control device tried and the rules refused is worth a row too: the
                // text is the stable refusal message, never the request.
                if refusal.code().is_some() {
                    audit::record_lifecycle(
                        audit::Lifecycle::MonoBrowserTicketRefused,
                        &request.device.id,
                        &fingerprint,
                        request.device.kind.into(),
                        Some(&format!("{} mono={id}", refusal.message())),
                    );
                }
                let failure = match refusal.code() {
                    Some(code) => code.failure(),
                    None => Failure::from(refusal.message()),
                };
                return request.reply(Err(failure));
            }
        };
        if changed.summary != "no change" {
            audit::record_lifecycle(
                audit::Lifecycle::MonoBrowserChanged,
                &request.device.id,
                &fingerprint,
                request.device.kind.into(),
                Some(&format!(
                    "mono={id} {} {}",
                    if changed.raised { "raised" } else { "lowered" },
                    changed.summary
                )),
            );
            self.remote_notice(
                "monocode-remote-browser",
                "Remote browser change",
                &format!(
                    "Browser for {} changed from {device_name}: {}.",
                    changed.mono, changed.summary
                ),
                cx,
            );
            self.publish_mobile_catalog(cx);
        }
        let reply = monos.read(cx).mobile_browser_settings(&id);
        request.reply(reply.map_err(Failure::from));
    }
}
