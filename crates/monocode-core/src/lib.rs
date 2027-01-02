//! UI-independent services shared by the native migration and Tauri.
pub mod accounts;
pub mod agent;
pub mod app_access;
pub mod app_update;
pub mod approval_risk;
pub mod attachment;
pub mod brand;
pub mod bug_report;
pub mod catalog;
pub mod checkpoint;
pub mod cloud_sessions;
pub mod codespaces;
pub mod context;
pub mod contributors;
pub(crate) mod credential_guard;
pub mod desktop_preferences;
pub mod diagram;
pub mod diff;
pub mod docker_accounts;
pub mod external_editor;
pub mod files;
pub mod follow_up;
pub mod git;
pub mod git_credentials;
pub mod git_identity;
pub mod github_star;
pub mod goal;
pub mod harness_updates;
pub mod host_health;
pub mod inbox;
pub mod mobile;
pub mod mono;
pub mod node_tool;
pub mod notes;
pub mod process;
pub mod project_add;
pub mod project_appearance;
pub mod provider;
pub mod provider_cleanup;
pub mod remote;
pub mod resources;
pub mod response;
pub mod sandboxes;
pub mod scm;
pub mod session_filters;
pub mod session_groups;
pub mod session_title;
pub mod session_worktree;
pub mod store;
pub mod time;
pub mod today;
pub mod tool;
pub mod transcript;
pub mod usage;
pub mod usage_stats;
pub mod user_links;
pub mod visual;
pub mod visual_bridge;

pub mod claude_hooks;
pub mod composer;
pub mod contributions;
pub mod orchestration;
pub mod skills;
pub mod slack;
pub mod slash_commands;

pub mod search;

pub mod cli;
pub mod mcp;

pub mod worktree_management;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
