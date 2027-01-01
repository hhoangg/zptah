// The lower layers live in their own crates (`zptah-base`, `zptah-widgets`, `zptah-conversation`);
// these re-exports keep every `crate::<module>::...` path in the moved modules valid. Some
// modules are used only in tests or on one platform, so a re-export can be unused.
#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub(crate) use zptah_base::traffic_lights;
#[allow(unused_imports)]
pub(crate) use zptah_base::ardia_profiles;
#[allow(unused_imports)]
pub(crate) use zptah_base::{
    activity, app_control, arcade, assets, avatar, beta_badge, chief_id, chrome, cloud_checks,
    cloud_dialog_ui, cloud_kit_ui, cloud_mark, cloud_presets, composer_box, composer_motion,
    context_meter, drawer, editor_analysis, editor_scrollbar, file_icons, fixtures, fonts,
    frame_log, fs_watch, git_cache, git_gate, git_graph, global_hotkey, goal_badge, gpu_trim,
    image_memory, input, markdown_model, mobile_catalog, modal, network_monitor, os_reduce_motion,
    pane_layout, pane_motion, panel_root, particle_text, patch_perf, paths, perf_switch,
    phase_tile, popover, prefs, pulse, reflow_motion, remote_cache, response_actions, reveal,
    runtime, segmented, send_morph, session_mark, settings_pages, sound, syntax, tab_label,
    tab_motion, tab_tile, template_gallery, theme, window_state,
};
#[allow(unused_imports)]
pub(crate) use zptah_conversation::{
    accounts, cloud_actions, cloud_move_dialog, cloud_wake, composer_completion, conversation,
    document_lightbox, emoji_library, inbox, notes, notifications, pickers, quick_composer, search,
    sectioned_dialog, today, transcript, usage_footer, workspace,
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
pub mod agent_dock;
pub mod monos;
pub mod workflows;
