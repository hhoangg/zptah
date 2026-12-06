// Items are `pub` so the crates above can use them. These lints are about library API
// style and fire on every such item; the code keeps its original shape.
#![allow(
    clippy::new_without_default,
    clippy::len_without_is_empty,
    clippy::result_unit_err
)]
// The base layer lives in the `zptah-base` crate; these re-exports keep every
// `crate::<module>::...` path in the moved modules valid. Some modules are used only on
// macOS or outside tests, so a re-export can be unused on one platform.
#[cfg(target_os = "macos")]
pub(crate) use zptah_base::traffic_lights;
#[allow(unused_imports)]
pub(crate) use zptah_base::{
    activity, chrome, cloud_dialog_ui, editor_analysis, editor_scrollbar, file_icons, fonts,
    fs_watch, git_cache, git_gate, git_graph, image_memory, input, markdown_model, modal,
    pane_motion, panel_root, paths, popover, prefs, pulse, remote_cache, reveal, runtime,
    session_mark, syntax, tab_motion, tab_tile, theme,
};
pub mod changes;
pub mod cli_auth;
pub mod cloud_start_view;
pub mod codespace_pane;
pub mod color_picker;
pub mod diagram_viewer;
pub mod diff_view;
pub mod editor_syntax;
pub mod explorer;
pub mod file_editor;
pub mod file_links;
pub mod file_preview;
pub mod fix_terminal;
pub mod git_credential_panel;
pub mod git_picker;
pub mod git_status;
pub mod history;
pub mod html;
pub mod image_lightbox;
pub mod ink_field;
pub mod markdown;
pub mod project_background;
pub mod project_search;
pub mod project_settings;
pub mod project_tabs;
pub mod project_theme;
pub mod questions;
pub mod resource_pressure;
pub mod review;
pub mod right_panel;
pub mod session_review;
pub mod terminal;
pub mod visuals;
pub mod worktree_switcher;
