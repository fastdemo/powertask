//! Embedded assets for PowerTask.

/// Original TinyTask 1.77 icon strip (7 cells, alpha-keyed, smoothed 4x for Retina).
pub const TOOLBAR_ICONS_4X_W: usize = 1064;
pub const TOOLBAR_ICONS_4X_H: usize = 128;
pub const TOOLBAR_ICONS_4X_RGBA: &[u8] = include_bytes!("../assets/bitmaps/toolbar_icons_4x.rgba");

/// Application icon compiled from the high-resolution layer of
/// `assets/PowerTask.icon` into a full multi-representation Apple `.icns`.
pub const APP_ICON_ICNS: &[u8] = include_bytes!("../assets/AppIcon.icns");

/// The unmodified TinyTask 1.77 executable. Used to build standalone Windows
/// `.exe` programs that are byte-compatible with the original compiler.
pub const TINYTASK_BASE_EXE: &[u8] = include_bytes!("../assets/tinytask-base.exe");
pub const TINYTASK_BASE_EXE_LEN: usize = 36352;
