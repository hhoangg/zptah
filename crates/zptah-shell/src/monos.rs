//! Mono workspaces now live in `zptah-monos`. This file re-exports them as `crate::monos` and
//! mounts the tests that drive a whole `Shell` (they stay here, at their old paths, so every test
//! keeps its name); they move with the shell in a later phase.
#[cfg(test)]
#[allow(unused_imports)]
use crate::{
    conversation::{Conversation, MonoSubmitted, SessionChanged},
    input::{self, Input},
    popover::{Anchor, AnchorSlot, Menu, MenuEvent, menu_popover, popover},
    runtime::{Database, locked},
    theme::*,
};
#[cfg(test)]
#[allow(unused_imports)]
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Focusable, MouseButton, Role, SharedString,
    Subscription, WeakEntity, Window, div, prelude::*, px, rgb,
};
#[cfg(test)]
#[allow(unused_imports)]
use monocode_core::{
    agent::{AccessMode, Settings},
    mono::{
        self, Message, Mono, Roster,
        files::AgentFiles,
        habits::{self, Habit},
    },
    provider::Kind,
    store::Session,
};
#[cfg(test)]
#[allow(unused_imports)]
use panels::{OpenPicker, OverviewTab, Route, SettingsSection};
#[cfg(test)]
#[allow(unused_imports)]
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};
#[cfg(test)]
#[allow(unused_imports)]
use workflows_ui::{Scope, WfRoute};
pub(crate) use zptah_monos::monos::*;
#[cfg(test)]
mod autonomy_tests;
#[cfg(test)]
mod browser_approval_tests;
#[cfg(test)]
mod browser_tests;
#[cfg(test)]
mod channel_chat_tests;
#[cfg(test)]
mod chat_type_tests;
#[cfg(test)]
mod chief_claude_tests;
#[cfg(test)]
mod chief_command_tests;
#[cfg(test)]
mod chief_fix_tests;
#[cfg(test)]
mod chief_start_tests;
#[cfg(test)]
mod chief_tests;
#[cfg(test)]
mod chief_ui_tests;
#[cfg(test)]
mod chief_web_tests;
#[cfg(test)]
mod clone_tests;
#[cfg(test)]
pub(crate) mod cloud_tests;
#[cfg(test)]
mod dock_panel_tests;
#[cfg(test)]
mod dock_status_tests;
#[cfg(test)]
mod dock_tests;
#[cfg(test)]
mod emoji_library_tests;
#[cfg(test)]
mod emoji_tests;
#[cfg(test)]
mod habit_share_tests;
#[cfg(test)]
mod main_channel_tests;
#[cfg(test)]
mod mobile_browser_tests;
#[cfg(test)]
mod needs_input_tests;
#[cfg(test)]
mod nightly_run_tests;
#[cfg(test)]
mod peer_direct_tests;
#[cfg(test)]
mod peer_exec_tests;
#[cfg(test)]
mod peer_machines_tests;
#[cfg(test)]
mod peer_primary_tests;
#[cfg(test)]
mod peer_queue_tests;
#[cfg(test)]
mod peer_start_tests;
#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod playbook_tests;
#[cfg(test)]
mod quick_actions_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod thread_choice_tests;
#[cfg(test)]
mod thread_fix_tests;
#[cfg(test)]
mod thread_focus_tests;
#[cfg(test)]
mod thread_review_tests;
#[cfg(test)]
mod thread_tests;
#[cfg(test)]
mod thread_ui_tests;
#[cfg(test)]
pub(crate) use floating::tests as floating_tests;
#[cfg(test)]
pub(crate) mod floating {
    #[allow(unused_imports)]
    use super::chief_ui::CHIEF_ID;
    #[allow(unused_imports)]
    use super::*;
    #[allow(unused_imports)]
    use gpui::{
        Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, size,
    };
    #[allow(unused_imports)]
    pub(crate) use zptah_monos::monos::floating::*;
    #[cfg(test)]
    pub(crate) mod tests;
}
#[cfg(test)]
pub(crate) mod ask_sweep {
    #[allow(unused_imports)]
    use super::*;
    pub(crate) use zptah_monos::monos::ask_sweep::*;
    #[cfg(test)]
    mod tests;
}
#[cfg(test)]
pub(crate) mod today_bridge {
    #[allow(unused_imports)]
    use super::*;
    #[allow(unused_imports)]
    use crate::today::{HabitInfo, MonoInfo};
    #[allow(unused_imports)]
    use monocode_core::{
        mono::{bridge::Call, heartbeat},
        time::now_ms,
        today::MonoCaller,
    };
    #[allow(unused_imports)]
    use std::sync::{Arc, Mutex};
    #[allow(unused_imports)]
    pub(crate) use zptah_monos::monos::today_bridge::*;
    #[cfg(test)]
    mod tests;
}
#[cfg(test)]
pub(crate) mod workflows_ui {
    #[allow(unused_imports)]
    use super::*;
    #[allow(unused_imports)]
    use crate::popover::{Align, MenuAction};
    #[allow(unused_imports)]
    use monocode_core::mono::workflows::{
        cli::StoreHost,
        model::{Workflow, WorkflowRun},
        preflight::Preflight,
        store::{load_runs, load_workflows},
    };
    #[allow(unused_imports)]
    use std::collections::BTreeSet;
    pub(crate) use zptah_monos::monos::workflows_ui::*;
    #[cfg(test)]
    mod app_page_tests;
    #[cfg(test)]
    mod board_canvas_tests;
    #[cfg(test)]
    mod board_perf_tests;
    #[cfg(test)]
    mod board_scroll_sync_tests;
    #[cfg(test)]
    mod board_tests;
    #[cfg(test)]
    mod import_tests;
    #[cfg(test)]
    mod inspector_event_tests;
    #[cfg(test)]
    mod inspector_policy_tests;
    #[cfg(test)]
    mod inspector_tests;
    #[cfg(test)]
    mod inspector_variables_tests;
    #[cfg(test)]
    mod layout_tests;
    #[cfg(test)]
    mod page_tests;
    #[cfg(test)]
    mod review_fix_tests;
    #[cfg(test)]
    mod review_tests;
    #[cfg(test)]
    mod run_gate_tests;
    #[cfg(test)]
    mod run_session_tests;
    #[cfg(test)]
    mod run_tests;
    #[cfg(test)]
    mod run_tree_tests;
    #[cfg(test)]
    mod templates_tests;
    #[cfg(test)]
    pub(in crate::monos) mod tests;
    pub(in crate::monos) mod graph {
        pub(in crate::monos) use zptah_monos::monos::workflows_ui::graph::*;
        #[cfg(test)]
        mod scene_tests;
    }
}
