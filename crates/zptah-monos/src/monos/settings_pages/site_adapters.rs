use crate::settings_pages::{PageHost, note};
use gpui::{AnyElement, div, prelude::*};

/// Settings > Browser > Site adapters: the choices for all Monos, drawn by the Monos manager's
/// view of them (`SiteAdaptersSettings`).
pub(super) fn site_adapters_page(host: &mut dyn PageHost) -> Vec<AnyElement> {
    match host.site_adapters() {
        Some(view) => vec![div().w_full().child(view).into_any_element()],
        None => vec![note("Site adapters are not available here.")],
    }
}
