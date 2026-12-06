// The base and widgets layers live in their own crates; these re-exports keep every
// `crate::<module>::...` path in the moved modules valid. Some modules are used only in
// tests or on one platform, so a re-export can be unused.
#[allow(unused_imports)]
pub(crate) use zptah_base::{
    assets, fonts, input, modal, popover, prefs, runtime, segmented, theme,
};
#[allow(unused_imports)]
pub(crate) use zptah_widgets::{right_panel, visuals, worktree_switcher};
pub mod contributors;
