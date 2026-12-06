#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

/// libmalloc keeps freed large spans dirty, so startup decodes and image churn
/// stayed in the footprint. mimalloc 2 returns them; 3 retains churn too.
#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    // Hidden guard for CI: prints every registered action name, sorted, before any app or
    // platform init. Run on the built binary so a linker that drops action registrations
    // (they use `inventory`) shows up as a diff against `actions.txt`.
    if std::env::args()
        .nth(1)
        .is_some_and(|arg| arg == "--list-actions")
    {
        let mut names: Vec<_> = gpui::generate_list_of_all_registered_actions()
            .map(|action| action.name)
            .collect();
        names.sort_unstable();
        for name in names {
            println!("{name}");
        }
        return;
    }
    monocode_gpui::run();
}
