//! Native light macOS toolbar UI drawn with egui.
//!
//! The window is a real macOS window with a native light title bar. Its content
//! is a compact six-button strip: the original icon artwork is preserved
//! (smoothed for Retina), while captions come from a tiny pre-rendered texture
//! strip in San Francisco with hover/pressed states and accent colors that
//! follow macOS.
//!
//! Everything drawn here is either a solid rectangle or an embedded texture —
//! no egui text is laid out at runtime, so eframe is built without its default
//! fonts and the process never holds a multi-megabyte font file in memory.

use eframe::egui::{
    self, Color32, ColorImage, Context, CornerRadius, CursorIcon, Rect, Sense, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};

use crate::assets;

pub const CELL_W: f32 = 46.0;
pub const PAD_X: f32 = 8.0;
pub const LABELED_H: f32 = 56.0;
pub const COMPACT_H: f32 = 44.0;
const LABEL_CENTER_Y: f32 = 43.5;
/// Caption cell height in points (48 px at 2x); the strip is CELL_W x 24 pt.
const CAPTION_H: f32 = 24.0;
const CAPTION_TOP_Y: f32 = LABEL_CENTER_Y - CAPTION_H / 2.0;

const BUTTON_COUNT: usize = 6;
const ICON_CELL_W: f32 = 38.0;
const ICON_CELL_H: f32 = 32.0;
const ICON_LABELED_Y: f32 = 4.0;

// Caption colors sampled from the original toolbar bitmap.
const COLOR_NEUTRAL_LABEL: Color32 = Color32::from_rgb(29, 29, 31);
const COLOR_REC_LABEL: Color32 = Color32::from_rgb(0, 102, 214);
const COLOR_PLAY_LABEL: Color32 = Color32::from_rgb(31, 122, 54);
const COLOR_RECORDING_LABEL: Color32 = Color32::from_rgb(209, 0, 21);

const BG_LIGHT: Color32 = Color32::WHITE;

pub fn content_size(show_labels: bool) -> egui::Vec2 {
    vec2(
        PAD_X * 2.0 + CELL_W * BUTTON_COUNT as f32,
        if show_labels { LABELED_H } else { COMPACT_H },
    )
}

pub struct Textures {
    /// 4x, alpha-keyed strip of the seven icon cells (no captions baked in).
    pub icons_hi: TextureHandle,
    /// 2x strip of the seven caption cells (white glyph coverage, tinted on draw).
    pub captions: TextureHandle,
}

impl Textures {
    pub fn new(ctx: &Context) -> Self {
        let icons_hi = ctx.load_texture(
            "powertask-toolbar-icons-4x",
            ColorImage::from_rgba_unmultiplied(
                [assets::TOOLBAR_ICONS_4X_W, assets::TOOLBAR_ICONS_4X_H],
                assets::TOOLBAR_ICONS_4X_RGBA,
            ),
            TextureOptions::LINEAR,
        );
        let captions = ctx.load_texture(
            "powertask-captions-2x",
            ColorImage::from_rgba_unmultiplied(
                [assets::CAPTIONS_2X_W, assets::CAPTIONS_2X_H],
                assets::CAPTIONS_2X_RGBA,
            ),
            TextureOptions::LINEAR,
        );
        Self { icons_hi, captions }
    }
}

/// Applies the app's light theme. The toolbar uses no runtime text, so there
/// are no fonts to install.
pub fn install_theme(ctx: &Context) {
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
    });
}

fn caption_uv(col: usize) -> ([f32; 2], [f32; 2]) {
    // Each caption cell is CELL_W points wide, rasterised at 2x.
    let cells = assets::CAPTIONS_2X_W as f32 / (CELL_W * 2.0);
    let c = col as f32;
    ([c / cells, 0.0], [(c + 1.0) / cells, 1.0])
}

fn icon_uv(col: usize) -> ([f32; 2], [f32; 2]) {
    let iw = assets::TOOLBAR_ICONS_4X_W as f32;
    let cell_px = ICON_CELL_W * 4.0;
    let sx = col as f32 * cell_px;
    ([sx / iw, 0.0], [(sx + cell_px) / iw, 1.0])
}

/// Draws the whole window content (the compact toolbar strip) and returns the
/// index of a clicked button, if any.
pub fn show_toolbar(
    ui: &mut Ui,
    textures: &Textures,
    show_labels: bool,
    recording: bool,
    playing: bool,
) -> Option<usize> {
    let host = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(host, CornerRadius::same(0), BG_LIGHT);

    let height = if show_labels { LABELED_H } else { COMPACT_H };
    let mut clicked = None;

    let hover_fill = Color32::from_black_alpha(16);
    let pressed_fill = Color32::from_black_alpha(30);
    let rec_idle_tint = Color32::from_rgba_unmultiplied(0, 122, 255, 24);
    let rec_active_tint = Color32::from_rgba_unmultiplied(255, 59, 48, 28);
    let play_active_tint = Color32::from_rgba_unmultiplied(52, 199, 89, 26);

    for i in 0..BUTTON_COUNT {
        let cell = Rect::from_min_size(
            pos2(host.min.x + PAD_X + i as f32 * CELL_W, host.min.y),
            vec2(CELL_W, height),
        );
        let resp = ui
            .interact(
                cell,
                ui.make_persistent_id(("powertask-toolbar-button", i)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);

        let recording_cell = i == 2 && recording;
        let tint = if recording_cell {
            Some(rec_active_tint)
        } else if i == 2 {
            Some(rec_idle_tint)
        } else if i == 3 && playing {
            Some(play_active_tint)
        } else {
            None
        };

        let bg_rect = cell.shrink2(vec2(2.0, 4.0));
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(bg_rect, CornerRadius::same(8), pressed_fill);
        } else if resp.hovered() {
            painter.rect_filled(bg_rect, CornerRadius::same(8), hover_fill);
        } else if let Some(tint) = tint {
            painter.rect_filled(bg_rect, CornerRadius::same(8), tint);
        }

        // Icon cell (smoothed 4x artwork, linear filtered). Cell 6 is the red
        // *Rec* artwork shown while recording.
        let col = if recording_cell { 6 } else { i };
        let icon_y = if show_labels {
            cell.min.y + ICON_LABELED_Y
        } else {
            cell.center().y - ICON_CELL_H / 2.0
        };
        let dest = Rect::from_min_size(
            pos2(cell.center().x - ICON_CELL_W / 2.0, icon_y),
            vec2(ICON_CELL_W, ICON_CELL_H),
        );
        let (uv_min, uv_max) = icon_uv(col);
        painter.image(
            textures.icons_hi.id(),
            dest,
            Rect::from_min_max(pos2(uv_min[0], uv_min[1]), pos2(uv_max[0], uv_max[1])),
            Color32::WHITE,
        );

        if show_labels {
            let (col, color) = if recording_cell {
                (6, COLOR_RECORDING_LABEL)
            } else {
                let color = match i {
                    2 => COLOR_REC_LABEL,
                    3 => COLOR_PLAY_LABEL,
                    _ => COLOR_NEUTRAL_LABEL,
                };
                (i, color)
            };
            let dest = Rect::from_min_size(
                pos2(cell.min.x, cell.min.y + CAPTION_TOP_Y),
                vec2(CELL_W, CAPTION_H),
            );
            let (uv_min, uv_max) = caption_uv(col);
            painter.image(
                textures.captions.id(),
                dest,
                Rect::from_min_max(pos2(uv_min[0], uv_min[1]), pos2(uv_max[0], uv_max[1])),
                color,
            );
        }

        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_uvs_cover_the_seven_cells() {
        for col in 0..7 {
            let (a, b) = caption_uv(col);
            assert!((b[0] - a[0] - 1.0 / 7.0).abs() < 1e-6, "col {col}");
            assert_eq!(a[1], 0.0);
            assert_eq!(b[1], 1.0);
        }
        assert_eq!(caption_uv(0).0[0], 0.0);
        assert_eq!(caption_uv(6).1[0], 1.0);
    }

    #[test]
    fn embedded_assets_have_expected_dimensions() {
        assert_eq!(
            assets::TOOLBAR_ICONS_4X_RGBA.len(),
            assets::TOOLBAR_ICONS_4X_W * assets::TOOLBAR_ICONS_4X_H * 4
        );
        assert_eq!(
            assets::CAPTIONS_2X_RGBA.len(),
            assets::CAPTIONS_2X_W * assets::CAPTIONS_2X_H * 4
        );
        // 7 caption cells exactly CELL_W wide at 2x.
        assert_eq!(assets::CAPTIONS_2X_W as f32, CELL_W * 7.0 * 2.0);
        // 7 icon cells exactly ICON_CELL_W * 4 wide.
        assert_eq!(assets::TOOLBAR_ICONS_4X_W as f32, ICON_CELL_W * 7.0 * 4.0);
        assert_eq!(assets::TOOLBAR_ICONS_4X_H as f32, ICON_CELL_H * 4.0);
    }

    #[test]
    fn toolbar_geometry_stays_consistent() {
        assert_eq!(content_size(true), vec2(292.0, 56.0));
        assert_eq!(content_size(false), vec2(292.0, 44.0));
        // Caption centre matches the caption baseline used by the artwork.
        assert_eq!(CAPTION_TOP_Y + CAPTION_H / 2.0, LABEL_CENTER_Y);
    }
}
