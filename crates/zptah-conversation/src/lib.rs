// The base and widgets layers live in their own crates; these re-exports keep every
// `crate::<module>::...` path in the moved modules valid. Some modules are used only in
// tests or on one platform, so a re-export can be unused.
#[cfg(test)]
pub(crate) use zptah_base::cloud_fixtures;
#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub(crate) use zptah_base::traffic_lights;
#[allow(unused_imports)]
pub(crate) use zptah_base::{
    activity, app_control, arcade, assets, avatar, beta_badge, chief_id, chrome, cloud_checks,
    cloud_dialog_ui, cloud_kit_ui, cloud_mark, cloud_presets, composer_box, composer_motion,
    context_meter, drawer, editor_analysis, editor_scrollbar, file_icons, fixtures, fonts,
    frame_log, fs_watch, git_cache, git_gate, git_graph, global_hotkey, goal_badge, gpu_trim,
    image_memory, input, markdown_model, modal, network_monitor, os_reduce_motion, pane_layout,
    pane_motion, panel_root, particle_text, patch_perf, paths, perf_switch, phase_tile, popover,
    prefs, pulse, reflow_motion, remote_cache, response_actions, reveal, runtime, segmented,
    send_morph, session_mark, sound, syntax, tab_label, tab_motion, tab_tile, template_gallery,
    theme, window_state,
};
#[allow(unused_imports)]
pub(crate) use zptah_widgets::{
    changes, cli_auth, cloud_start_view, codespace_pane, color_picker, diagram_viewer, diff_view,
    editor_syntax, explorer, file_editor, file_links, file_preview, fix_terminal,
    git_credential_panel, git_picker, git_status, history, html, image_lightbox, ink_field,
    markdown, project_background, project_search, project_settings, project_tabs, project_theme,
    questions, resource_pressure, review, right_panel, session_review, terminal, visuals,
    worktree_switcher,
};
pub mod accounts;
pub mod attachment_tray;
pub mod cloud_actions;
pub mod cloud_move_dialog;
pub mod cloud_wake;
pub mod composer_completion;
pub mod composer_runner;
pub mod conversation;
pub mod document_lightbox;
pub mod emoji_library;
pub mod inbox;
pub mod notes;
pub mod notifications;
pub mod pickers;
pub mod quick_composer;
pub mod search;
pub mod sectioned_dialog;
pub mod today;
pub mod transcript;
pub mod tui_session;
pub mod usage_footer;
pub mod workspace;
