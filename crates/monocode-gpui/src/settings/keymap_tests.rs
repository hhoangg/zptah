//! The image lightbox's zoom shortcut follows a custom keybinding (lives here because applying
//! keybindings is a Settings job and the lightbox layer cannot name it).
use gpui::TestAppContext;

#[gpui::test]
fn lightbox_handles_keyboard_pinch_wheel_drag_double_click_and_resize(cx: &mut TestAppContext) {
    crate::image_lightbox::tests::lightbox_handles_keyboard_pinch_wheel_drag_double_click_and_resize(
        cx,
        super::apply_keybindings,
    );
}
