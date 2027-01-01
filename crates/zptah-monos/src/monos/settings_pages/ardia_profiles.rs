use crate::settings_pages::{PageHost, note};
use gpui::{AnyElement, div, prelude::*};

/// Settings > Browser > Ardia profiles, drawn by the Monos manager's view of them
/// (`ArdiaProfilesSettings`).
pub(super) fn ardia_profiles_page(host: &mut dyn PageHost) -> Vec<AnyElement> {
    match host.ardia_profiles() {
        Some(view) => vec![div().w_full().child(view).into_any_element()],
        None => vec![note("Ardia profiles are not available here.")],
    }
}
