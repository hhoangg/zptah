//! Small pieces of window chrome that low views share: the tabular-digits font feature, the
//! icon button, the spinner and the action a clicked file link dispatches.
use crate::theme::*;
use crate::popover::AnchorSlot;
use gpui::{
    AnyElement, Decorations, FontFeatures, MouseButton, Role, SharedString, Stateful, Window,
    WindowControlArea, div, prelude::*, px,
};
use std::sync::Arc;

pub fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// GitChangesPanel's `IconAction`: a 20px square, ink at 55%.
pub fn icon_action(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    path: &'static str,
    enabled: bool,
) -> Stateful<gpui::Div> {
    let id = id.into();
    let group: SharedString = format!("icon-action-{id:?}").into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .group(group.clone())
        .size(px(20.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .when(!enabled, |d| d.opacity(0.4))
        .when(enabled, |d| d.hover(|s| s.bg(content(0.1))))
        .child(
            icon(path, 14.)
                .text_color(content(0.55))
                .when(enabled, |i| {
                    i.group_hover(group, |s| s.text_color(content(1.)))
                }),
        )
}

/// The `animate-spin` Loader.
#[track_caller]
pub fn spinner(id: impl Into<gpui::ElementId>, path: &'static str, side: f32) -> AnyElement {
    use gpui::{Transformation, percentage};
    crate::pulse::looping(
        id,
        std::time::Duration::from_secs(1),
        crate::pulse::Rate::Smooth,
        move |delta| {
            icon(path, side).with_transformation(Transformation::rotate(percentage(delta)))
        },
    )
    .into_any_element()
}

/// A file link was clicked in a chat. The string is the link as bound by the chat: an absolute
/// path with an optional `:line:col`, or a link that still has to be resolved.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = file_preview, no_json)]
pub struct PreviewPath(pub String);

gpui::actions!(workspace, [DismissMenu]);

/// liveAgents.ts's formatLiveElapsed.
pub fn live_elapsed(ms: u64) -> String {
    let seconds = ((ms + 500) / 1000).max(1);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let (minutes, rest) = (seconds / 60, seconds % 60);
    if minutes < 60 {
        return if rest > 0 {
            format!("{minutes}m {rest}s")
        } else {
            format!("{minutes}m")
        };
    }
    let (hours, rest) = (minutes / 60, minutes % 60);
    if rest > 0 {
        format!("{hours}h {rest}m")
    } else {
        format!("{hours}h")
    }
}

/// Why a message to a cloud session is refused while it is being archived.
pub const CLOUD_ARCHIVING: &str =
    "This cloud session is being archived; the message would be lost. Nothing was sent.";

/// The width the client-drawn window controls take (Linux client decorations, Windows).
pub const CONTROLS_WIDTH: f32 = 106.;

/// Windows has no caption of its own (`appears_transparent`), so the app
/// draws the window controls. Test windows keep the captionless geometry
/// that Linux tests get from server decorations.
#[cfg(target_os = "windows")]
pub const WINDOWS_CONTROLS: bool = cfg!(not(test));

pub fn client_controls_width(window: &Window) -> f32 {
    #[cfg(target_os = "linux")]
    if !window.is_fullscreen()
        && matches!(
            window.window_decorations(),
            Decorations::Client { .. }
        )
    {
        return CONTROLS_WIDTH;
    }
    #[cfg(target_os = "windows")]
    if WINDOWS_CONTROLS && !window.is_fullscreen() {
        return CONTROLS_WIDTH;
    }
    let _ = window;
    0.
}

/// Client-drawn window controls that hold the corner's right end, inside the
/// bar: Windows only. Client-decorated Linux shifts the whole bar left of its
/// controls instead (`titlebar_controls_space`).
pub fn corner_controls_width(window: &Window) -> f32 {
    if cfg!(target_os = "windows") {
        client_controls_width(window)
    } else {
        0.
    }
}

/// macOS must receive button clicks as app content. Only blank titlebar
/// regions initiate native dragging or the system double-click action.
/// Client-decorated Linux windows also need explicit native drag requests.
/// Windows hit-tests the drag area as the caption, which drags, snaps and
/// maximizes on double-click natively.
pub fn titlebar_drag_area() -> gpui::Div {
    let bounds = AnchorSlot::default();
    div()
        .relative()
        .h_full()
        .child(bounds.probe())
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if (cfg!(target_os = "macos")
                || (cfg!(target_os = "linux")
                    && matches!(
                        window.window_decorations(),
                        Decorations::Client { .. }
                    )))
                && bounds.get().is_some_and(|b| b.contains(&event.position))
            {
                // Check the measured spacer as well as GPUI's cached hit test:
                // native gestures must never start over a neighboring control.
                cx.stop_propagation();
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else if event.click_count == 1 {
                    window.start_window_move();
                }
            }
        })
}
