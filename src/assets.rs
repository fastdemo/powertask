//! Embedded assets for PowerTask.

/// Toolbar icon strip (7 cells, alpha-keyed, smoothed 4x for Retina).
pub const TOOLBAR_ICONS_4X_W: usize = 1064;
pub const TOOLBAR_ICONS_4X_H: usize = 128;
pub const TOOLBAR_ICONS_4X_RGBA: &[u8] = include_bytes!("../assets/bitmaps/toolbar_icons_4x.rgba");

/// Pre-rendered 2x toolbar captions: 7 cells (46x24 pt at 2x) of white glyph
/// coverage, tinted per button when drawn. Keeping captions as a tiny texture
/// means the app never loads a multi-megabyte system font into memory.
pub const CAPTIONS_2X_W: usize = 644;
pub const CAPTIONS_2X_H: usize = 48;
pub const CAPTIONS_2X_RGBA: &[u8] = include_bytes!("../assets/bitmaps/captions_2x.rgba");

/// Application icon as a full multi-resolution Apple .icns (copied into
/// exported replay apps and into the app bundle).
pub const APP_ICON_ICNS: &[u8] = include_bytes!("../assets/AppIcon.icns");

/// 256 px application icon PNG (128 pt at 2x): used for the live Dock icon
/// passed to eframe as the viewport icon. Small, but pixel-exact for every
/// Dock and app-switcher size macOS offers.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/AppIcon-256.png");

/// Unmodified Windows base program patched by the standalone `.exe` exporter.
pub const WINDOWS_BASE_EXE: &[u8] = include_bytes!("../assets/windows-base.exe");
pub const WINDOWS_BASE_EXE_LEN: usize = 36352;
