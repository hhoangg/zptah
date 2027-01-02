// The lower layers live in their own crates (`zptah-base`, `zptah-widgets`, `zptah-conversation`);
// these re-exports keep every `crate::<module>::...` path in the moved modules
// valid. Some modules are used only in tests, so a re-export can be unused.
#[allow(unused_imports)]
pub(crate) use zptah_base::ardia_profiles;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use zptah_base::cloud_fixtures;
#[allow(unused_imports)]
pub(crate) use zptah_base::{
    beta_badge, chrome, cloud_checks, cloud_dialog_ui, cloud_kit_ui, cloud_mark, cloud_presets,
    drawer, fonts, fs_watch, image_memory, input, markdown_model, modal, popover, prefs, runtime,
    segmented, settings_pages, theme,
};
#[allow(unused_imports)]
pub(crate) use zptah_conversation::{
    accounts, cloud_actions, emoji_library, notifications, usage_footer,
};
#[allow(unused_imports)]
pub(crate) use zptah_widgets::{
    cli_auth, fix_terminal, git_credential_panel, image_lightbox, markdown, terminal,
};
pub mod cloud_settings;
pub mod cloud_workspaces_dialog;
pub mod git_identity_settings;
pub mod settings;
