//! How a low-layer module asks the app to quit. The real work (deferring a quit for
//! the updater, stopping workflow runs and child processes) lives in the crate root, which
//! installs it at startup with [`install`]. Restart has no low-layer caller, so it stays at
//! the root. A call goes straight to the installed function, so it runs at the same point as
//! a direct call and never waits for window dispatch.
use gpui::{App, Global};

/// The function the root installs: what `crate::quit` does.
pub(crate) struct AppControl {
    pub quit: fn(&mut App),
}

impl Global for AppControl {}

/// Sets the quit function for the whole app.
pub(crate) fn install(cx: &mut App, control: AppControl) {
    cx.set_global(control);
}

/// Quits like `crate::quit`. Does nothing when no control is installed.
pub(crate) fn quit(cx: &mut App) {
    if let Some(quit) = cx.try_global::<AppControl>().map(|control| control.quit) {
        quit(cx);
    }
}

/// Test support: a quit that only counts, per test thread.
#[cfg(test)]
pub(crate) mod recorder {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static QUITS: Cell<usize> = const { Cell::new(0) };
    }

    /// Installs a quit that counts instead of quitting, and resets the count.
    pub(crate) fn install(cx: &mut App) {
        QUITS.set(0);
        super::install(
            cx,
            AppControl {
                quit: |_| QUITS.set(QUITS.get() + 1),
            },
        );
    }

    pub(crate) fn quits() -> usize {
        QUITS.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn quit_runs_the_installed_function_at_once(cx: &mut TestAppContext) {
        cx.update(|cx| {
            quit(cx);
            recorder::install(cx);
            assert_eq!(recorder::quits(), 0, "nothing quit before the call");
            quit(cx);
            assert_eq!(recorder::quits(), 1, "same call, no deferral");
        });
    }

    #[gpui::test]
    fn quit_without_an_installed_control_does_nothing(cx: &mut TestAppContext) {
        cx.update(quit);
    }
}
