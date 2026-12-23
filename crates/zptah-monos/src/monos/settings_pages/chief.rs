use crate::settings_pages::{PageHost, note};
use gpui::{AnyElement, div, prelude::*};

/// Settings > Chief: the Chief's own page, drawn by the Monos manager's view of it.
pub(super) fn chief_page(host: &mut dyn PageHost) -> Vec<AnyElement> {
    match host.chief() {
        Some(view) => vec![div().w_full().child(view).into_any_element()],
        None => vec![note("The Chief is not available here.")],
    }
}
