use std::env;

// The updater (`notifications::updater`) reads these through `option_env!`. They are emitted here
// exactly as `monocode-gpui/build.rs` does, so the updater sees the same values as before the
// split. The Windows icon and the dependency guard stay there: they belong to the executable and
// to the workspace lockfile.
fn main() {
    for name in [
        "MONOCODE_NATIVE_VERSION",
        "MONOCODE_NATIVE_UPDATER_ENDPOINT",
        "MONOCODE_NATIVE_UPDATER_PUBKEY",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let version = env::var("MONOCODE_NATIVE_VERSION")
        .unwrap_or_else(|_| env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=MONOCODE_NATIVE_VERSION={version}");
}
