//! Helpers for the tests of this crate and of the app crates (`test-support` feature).
use crate::provider::Kind;
use std::{ffi::OsString, sync::Mutex};

/// The live `NoClis` guards and the values they replaced (taken when the first one started).
struct Guards {
    live: usize,
    replaced: Vec<(String, Option<OsString>)>,
}
static GUARDS: Mutex<Guards> = Mutex::new(Guards {
    live: 0,
    replaced: Vec::new(),
});

/// Points every provider's CLI at a file that is not there, so a test that
/// submits a turn cannot run a real CLI (`MONOCODE_<ID>_BINARY` wins discovery).
///
/// Guards may overlap and drop in any order: the CLIs stay hidden while any guard lives, and the
/// last one to drop puts back what the first one replaced.
pub struct NoClis(());
impl NoClis {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut guards = GUARDS.lock().unwrap_or_else(|e| e.into_inner());
        let keys = Kind::ALL
            .into_iter()
            .map(|kind| format!("MONOCODE_{}_BINARY", kind.id().to_uppercase()));
        if guards.live == 0 {
            guards.replaced = keys
                .clone()
                .map(|key| {
                    let old = std::env::var_os(&key);
                    (key, old)
                })
                .collect();
        }
        for key in keys {
            // SAFETY: each test runs alone: locally with `--test-threads=1`, on CI as its own
            // process under cargo-nextest, so no other test thread reads or writes the environment.
            unsafe { std::env::set_var(&key, "/nonexistent/monoptah-test-cli") };
        }
        guards.live += 1;
        Self(())
    }
}
impl Drop for NoClis {
    fn drop(&mut self) {
        let mut guards = GUARDS.lock().unwrap_or_else(|e| e.into_inner());
        guards.live -= 1;
        if guards.live > 0 {
            return;
        }
        for (key, old) in std::mem::take(&mut guards.replaced) {
            // SAFETY: as in `new`.
            unsafe {
                match old {
                    Some(value) => std::env::set_var(&key, value),
                    None => std::env::remove_var(&key),
                }
            }
        }
    }
}
