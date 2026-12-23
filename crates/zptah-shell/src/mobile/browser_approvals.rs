//! A Mono's browser approval cards on a paired device: `mono.browserApprovals` lists them and
//! `mono.answerBrowserApproval` answers one. The card model and the money rule are the core's
//! (`mono::browser::trust::remote`); this only checks the device again and turns the result into a
//! reply. The policy already ran before the call reached here: the same check is repeated so a
//! path that skipped it still fails closed.
use monocode_core::mobile::{DeviceContext, policy, policy::Failure};
use monocode_core::mono::browser::copy;
use monocode_core::mono::browser::trust::remote::{self, Refused};
use serde_json::{Value, json};

const INVALID: &str = "Invalid mobile parameters";

/// Answers either method. `enabled` is the effective remote approvals flag (gate and toggle).
pub(crate) fn dispatch_with(
    device: &DeviceContext,
    method: &str,
    params: &Value,
    enabled: bool,
) -> Result<Value, Failure> {
    let flags = policy::PolicyFlags {
        remote_approvals: enabled,
        ..policy::flags()
    };
    policy::authorize_with(device, method, params, &flags, true)
        .map_err(|denial| denial.code.failure())?;
    let mono = params["monoId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Failure::from(INVALID))?;
    match method {
        remote::LIST_METHOD => Ok(remote::cards_json(mono, copy::app_language(), enabled)),
        remote::ANSWER_METHOD => {
            if !enabled {
                return Err(policy::Code::Disabled.failure());
            }
            let (Some(card), Some(decision)) =
                (params["approvalId"].as_str(), params["decision"].as_str())
            else {
                return Err(INVALID.into());
            };
            match remote::answer(mono, card, decision) {
                Ok(()) => Ok(json!({"ok": true})),
                Err(Refused::NotFound) => Err(policy::Code::NotFound.failure()),
                Err(Refused::OnTheComputer) => Err(policy::Code::NeedsDesktop.failure()),
                Err(Refused::BadDecision) => Err(INVALID.into()),
            }
        }
        _ => Err(policy::Code::Unsupported.failure()),
    }
}

/// [`dispatch_with`] with the process-wide flag.
pub(crate) fn dispatch(
    device: &DeviceContext,
    method: &str,
    params: &Value,
) -> Result<Value, Failure> {
    dispatch_with(device, method, params, policy::approvals_enabled())
}

#[cfg(test)]
#[path = "browser_approvals_tests.rs"]
mod tests;
