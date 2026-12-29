//! Native light macOS toolbar UI drawn with egui.
//!
//! The window is a real macOS window with a native light title bar. Its content
//! is a compact six-button strip echoing TinyTask's original toolbar: the
//! original icon artwork is preserved (smoothed for Retina), while captions use
//! San Francisco, hover/pressed states and accent colors follow macOS.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use crate::assets;

pub const CELL_W: f32 = 46.0;
pub const PAD_X: f32 = 8.0;
pub const LABELED_H: f32 = 56.0;
pub const COMPACT_H: f32 = 44.0;
const LABEL_CENTER_Y: f32 = 43.5;
const LABEL_SIZE: f32 = 11.0;

const BUTTON_COUNT: usize = 6;
const ICON_CELL_W: f32 = 38.0;
const ICON_CELL_H: f32 = 32.0;
const ICON_LABELED_Y: f32 = 4.0;

// Original TinyTask caption colors, sampled from the 1.77 toolbar bitmap.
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
    /// 4x, alpha-keyed strip of the seven original icon cells (no pixel captions).
    pub icons_hi: TextureHandle,
}

impl Textures {
    pub fn new(ctx: &Context) -> Self {
        let icons_hi = ctx.load_texture(
            "powertask-original-icons-4x",
            ColorImage::from_rgba_unmultiplied(
                [assets::TOOLBAR_ICONS_4X_W, assets::TOOLBAR_ICONS_4X_H],
                assets::TOOLBAR_ICONS_4X_RGBA,
            ),
            TextureOptions::LINEAR,
        );
        Self { icons_hi }
    }
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    // San Francisco is the macOS system typeface. Load it at runtime instead of
    // redistributing Apple's font; fall back to egui's bundled face if missing.
    for path in [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("mac-system".to_owned(), Arc::new(FontData::from_owned(bytes)));
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(0, "mac-system".to_owned());
            }
            if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                family.insert(0, "mac-system".to_owned());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
    // The app is deliberately light themed, like the original TinyTask.
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
    });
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

        // Original TinyTask icon cell (smoothed 4x artwork, linear filtered).
        // Cell 6 is the original red *Rec* artwork shown while recording.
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
        let iw = assets::TOOLBAR_ICONS_4X_W as f32;
        let sx = col as f32 * ICON_CELL_W * 4.0;
        let uv = Rect::from_min_max(
            pos2(sx / iw, 0.0),
            pos2((sx + ICON_CELL_W * 4.0) / iw, 1.0),
        );
        painter.image(textures.icons_hi.id(), dest, uv, Color32::WHITE);

        if show_labels {
            let (label, color) = if recording_cell {
                ("*Rec*", COLOR_RECORDING_LABEL)
            } else {
                match i {
                    0 => ("Open", COLOR_NEUTRAL_LABEL),
                    1 => ("Save", COLOR_NEUTRAL_LABEL),
                    2 => ("Rec", COLOR_REC_LABEL),
                    3 => ("Play", COLOR_PLAY_LABEL),
                    4 => ("Export", COLOR_NEUTRAL_LABEL),
                    _ => ("Settings", COLOR_NEUTRAL_LABEL),
                }
            };
            painter.text(
                pos2(cell.center().x, cell.min.y + LABEL_CENTER_Y),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(LABEL_SIZE),
                color,
            );
        }

        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}
