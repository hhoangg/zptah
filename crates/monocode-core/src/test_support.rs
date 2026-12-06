//! Helpers for the tests of this crate and of the app crates (`test-support` feature).
use crate::provider::Kind;

/// Points every provider's CLI at a file that is not there, so a test that
/// submits a turn cannot run a real CLI (`MONOCODE_<ID>_BINARY` wins discovery).
pub struct NoClis(Vec<(String, Option<std::ffi::OsString>)>);
impl NoClis {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let saved = Kind::ALL
            .into_iter()
            .map(|kind| {
                let key = format!("MONOCODE_{}_BINARY", kind.id().to_uppercase());
                let old = std::env::var_os(&key);
                // SAFETY: each test runs alone: locally with `--test-threads=1`, on CI as its own
                // process under cargo-nextest, so no other test thread reads or writes the environment.
                unsafe { std::env::set_var(&key, "/nonexistent/monoptah-test-cli") };
                (key, old)
            })
            .collect();
        Self(saved)
    }
}
impl Drop for NoClis {
    fn drop(&mut self) {
        for (key, old) in self.0.drain(..) {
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
