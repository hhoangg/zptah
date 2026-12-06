// Items are `pub` so the crates above can use them. These lints are about library API
// style and fire on every such item; the code keeps its original shape.
#![allow(
    clippy::new_without_default,
    clippy::len_without_is_empty,
    clippy::result_unit_err
)]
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
