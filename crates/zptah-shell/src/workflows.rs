//! Workflows now live in `zptah-monos`. This file re-exports them as `crate::workflows` and mounts
//! the tests that drive a whole `Shell` (they stay here, at their old paths, so every test keeps
//! its name); they move with the shell in a later phase.
#[cfg(test)]
#[allow(unused_imports)]
use crate::{
    monos::{Monos, ShellHandle},
    runtime::Database,
};
#[cfg(test)]
#[allow(unused_imports)]
use gpui::{App, AppContext as _, Context, Entity, WeakEntity};
#[cfg(test)]
#[allow(unused_imports)]
use monocode_core::mono::workflows::{
    cli::{Signals, StoreHost},
    global::WorkflowsDir,
    model::{Workflow, WorkflowRun},
    models::ModelProbe,
    preflight::Preflight,
};
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Arc;
pub(crate) use zptah_monos::workflows::*;
#[cfg(test)]
pub(crate) mod schedule {
    #[allow(unused_imports)]
    use super::{
        Probes, Workflows,
        runner::{Summary, WorkflowRunner},
    };
    #[allow(unused_imports)]
    use gpui::Context;
    #[allow(unused_imports)]
    use monocode_core::mono::workflows::{
        cli::Signals,
        global::WorkflowsDir,
        model::{RunStatus, RunSummary, WorkflowRun},
        tick::{self, Found, Start, Tick},
    };
    #[allow(unused_imports)]
    use std::time::Duration;
    pub(crate) use zptah_monos::workflows::schedule::*;
    #[cfg(test)]
    mod tests;
}
#[cfg(test)]
pub(crate) mod events {
    #[allow(unused_imports)]
    use super::Workflows;
    #[allow(unused_imports)]
    use crate::runtime::{Database, locked};
    #[allow(unused_imports)]
    use gpui::{Context, Task};
    #[allow(unused_imports)]
    use monocode_core::{
        inbox::Item,
        mono::workflows::{
            event_run::{self, Claims, EventClaim, EventOutcome, Held, TestRun},
            tick::{Start, Tick},
        },
    };
    pub(crate) use zptah_monos::workflows::events::*;
    #[cfg(test)]
    mod tests;
}
#[cfg(test)]
pub(crate) mod runner {
    #[allow(unused_imports)]
    use gpui::AsyncApp;
    #[allow(unused_imports)]
    use monocode_core::cloud_sessions::CloudBackendKind;
    #[allow(unused_imports)]
    use monocode_core::mono::workflows::{
        active::{ActiveNode, find_active, record_output as record_active_output},
        cli::Signals,
        engine::{
            EngineAction, EngineEvent, apply_event, is_asking, next_actions, resume_run, run_scope,
        },
        event::work_item_of,
        model::{
            Checkout, Cwd, DEFAULT_COMMAND_TIMEOUT_MINUTES, DEFAULT_SESSION_ACCESS,
            DEFAULT_SESSION_TIMEOUT_MINUTES, Node, NodeKind, NodeRun, NodeStatus, OutputField,
            RunInstance, RunStatus, RunSummary, RunWorktree, SessionMode, SessionTarget,
            TEMPLATABLE_TARGET_OPTIONS, TargetInstance, WorkflowRun, parse_branch,
        },
        ordered::{Json, OrderedMap, js_number_text},
        output::{check_output_value, output_hint, parse_workflow_output},
        report::{compose_report, decision_prompt, parse_decision},
        run_worktree::{branch_key, slug_of},
        template::render_template,
        validate::{DecisionModelSource, decision_model_for},
    };
    #[allow(unused_imports)]
    use monocode_core::store::WorkflowStepMark;
    #[allow(unused_imports)]
    use std::{
        cell::{Cell, RefCell},
        collections::{BTreeSet, HashMap, HashSet},
        future::Future,
        pin::Pin,
        rc::Rc,
        sync::Arc,
        time::Duration,
    };
    pub(crate) use zptah_monos::workflows::runner::*;
    #[cfg(test)]
    mod tests {
        #[allow(unused_imports)]
        use super::test_support::*;
        #[allow(unused_imports)]
        use super::text::*;
        #[allow(unused_imports)]
        use super::*;
        #[allow(unused_imports)]
        use async_channel::{Receiver, Sender, unbounded};
        #[allow(unused_imports)]
        use gpui::TestAppContext;
        #[allow(unused_imports)]
        use monocode_core::mono::workflows::{
            command::CommandResult,
            engine::start_run,
            model::{CallerKind, DecisionModel, RunCaller, Workflow},
            ordered::Json,
            parse::parse_workflow,
            validate::validate_workflow,
        };
        #[allow(unused_imports)]
        use serde_json::{Value, json};
        #[allow(unused_imports)]
        use std::collections::VecDeque;
        mod real;
    }
}
