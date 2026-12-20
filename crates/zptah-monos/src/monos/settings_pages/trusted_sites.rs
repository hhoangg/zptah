use crate::settings_pages::{PageHost, note};
use gpui::{AnyElement, div, prelude::*};

/// Settings > Browser > Trusted sites: the fully automatic sites for all Monos, drawn by the Monos
/// manager's view of them (`TrustedSitesSettings`).
pub(super) fn trusted_sites_page(host: &mut dyn PageHost) -> Vec<AnyElement> {
    match host.trusted_sites() {
        Some(view) => vec![div().w_full().child(view).into_any_element()],
        None => vec![note("Trusted sites are not available here.")],
    }
}
