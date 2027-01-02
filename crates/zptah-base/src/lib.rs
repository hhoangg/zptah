// Items are `pub` so the crates above can use them. These lints are about library API
// style and fire on every such item; the code keeps its original shape.
#![allow(
    clippy::new_without_default,
    clippy::len_without_is_empty,
    clippy::result_unit_err
)]
pub mod activity;
pub mod app_control;
pub mod arcade;
pub mod ardia_profiles;
pub mod assets;
pub mod avatar;
pub mod beta_badge;
pub mod chief_id;
pub mod chrome;
pub mod cloud_checks;
pub mod cloud_dialog_ui;
#[cfg(any(test, feature = "test-support"))]
pub mod cloud_fixtures;
pub mod cloud_kit_ui;
pub mod cloud_mark;
pub mod cloud_presets;
pub mod composer_box;
pub mod composer_motion;
pub mod context_meter;
pub mod drawer;
pub mod editor_analysis;
pub mod editor_scrollbar;
pub mod file_icons;
pub mod fixtures;
pub mod fonts;
pub mod frame_log;
pub mod fs_watch;
pub mod git_cache;
pub mod git_gate;
pub mod git_graph;
pub mod global_hotkey;
pub mod goal_badge;
pub mod gpu_trim;
pub mod image_memory;
pub mod input;
pub mod markdown_model;
pub mod mobile_catalog;
pub mod modal;
pub mod network_monitor;
pub mod os_reduce_motion;
pub mod pane_layout;
pub mod pane_motion;
pub mod panel_root;
pub mod particle_text;
pub mod patch_perf;
pub mod paths;
pub mod perf_switch;
pub mod phase_tile;
pub mod popover;
pub mod prefs;
pub mod pulse;
pub mod reflow_motion;
pub mod remote_cache;
pub mod response_actions;
pub mod reveal;
pub mod runtime;
pub mod segmented;
pub mod send_morph;
pub mod session_mark;
pub mod settings_pages;
pub mod sound;
pub mod syntax;
pub mod tab_label;
pub mod tab_motion;
pub mod tab_tile;
pub mod template_gallery;
pub mod theme;
#[cfg(target_os = "macos")]
pub mod traffic_lights;
pub mod window_state;
