//! Test-only call counters for the board's hot paths, so a test can assert what a drag, a pan or
//! a scroll does NOT do (validate, persist, rebuild the inspector, read the catalog).
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) enum Counter {
    /// `problems_of` and the warnings: the whole-workflow validation.
    Validate,
    /// A host task: anything that reads or writes the workflow files.
    HostTask,
    /// `board_inspector` built the form of a node.
    InspectorBuild,
    /// `available_variables` ran for a node.
    VariablesCompute,
    /// `GraphCanvas::render` ran.
    CanvasRender,
    /// A whole `Scene::build` (layout and routing of every card and edge).
    SceneBuild,
    /// One card or frame was built into elements.
    CardBuild,
}

const COUNT: usize = 7;

thread_local! {
    static COUNTS: [Cell<usize>; COUNT] = const { [const { Cell::new(0) }; COUNT] };
}

pub(super) fn bump(counter: Counter) {
    COUNTS.with(|c| c[counter as usize].set(c[counter as usize].get() + 1));
}

pub(super) fn get(counter: Counter) -> usize {
    COUNTS.with(|c| c[counter as usize].get())
}

pub(super) fn reset() {
    COUNTS.with(|c| c.iter().for_each(|x| x.set(0)));
}
