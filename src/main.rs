mod app;
mod assets;
mod capture;
mod input;
mod macos;
mod model;
mod recording;
mod replay;
mod settings;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use app::{AppInit, PowerTaskApp};
use capture::CaptureConfig;
use eframe::egui::{ViewportBuilder, WindowLevel, pos2};
use settings::Settings;

fn choose_saved_position(settings: &Settings, content_w: f32, content_h: f32) -> Option<eframe::egui::Pos2> {
    choose_saved_position_in(settings, content_w, content_h, &input::active_displays())
}

fn choose_saved_position_in(
    settings: &Settings,
    content_w: f32,
    content_h: f32,
    displays: &[input::DisplayBounds],
) -> Option<eframe::egui::Pos2> {
    let (x, y) = (settings.window_x?, settings.window_y?);
    let fx = x as f64;
    let fy = y as f64;
    if content_h <= 0.0 || content_w <= 0.0 {
        return None;
    }
    // Require a usable strip of the native title bar to be on a display, so a
    // window saved on a since-disconnected monitor does not reopen off-screen.
    let visible = displays.iter().any(|d| {
        let cx = fx + (content_w as f64 / 2.0);
        let cy = fy + 12.0;
        cy >= d.y && cy < d.bottom() && cx >= d.x + 40.0 && cx < d.right() - 20.0
    });
    if visible {
        Some(pos2(x as f32, y as f32))
    } else {
        None
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // A standalone .app exported from PowerTask contains Resources/recording.dat.
    // It replays hidden (LSUIElement) and quits when finished.
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("PowerTask"));
    if let Some(rec_path) = settings::compiled_recording_path(&exe) {
        if let Some(rec) = recording::load_compiled_recording(&rec_path) {
            return ExitCode::from(replay::run_compiled_replay(&rec) as u8);
        }
    }

    let capture = CaptureConfig::parse(&args);
    if capture.is_none() {
        // Hook NSApplication's delegate before winit installs it so recordings
        // opened from Finder (even at launch) reach the app.
        macos::install_open_documents_hook_early();
    }
    let initial_file = if capture.is_some() { None } else { find_file_argument(&args) };

    let ini_path = settings::default_ini_path();
    let settings = Settings::load_from(&ini_path);

    let capture_compact = capture.as_ref().is_some_and(|c| c.state == "compact");
    let show_labels = settings.hide_captions == 0 && !capture_compact;
    let content = ui::content_size(show_labels);
    let saved_pos = if capture.is_some() {
        None
    } else {
        choose_saved_position(&settings, content.x, content.y)
    };

    let level = if settings.topmost {
        WindowLevel::AlwaysOnTop
    } else {
        WindowLevel::Normal
    };
    // App icon: the embedded 256 px PNG is passed to eframe as the viewport
    // icon, which installs it as the live Dock icon (NSApp.applicationIconImage)
    // on the first frame. Passing it is essential: when `viewport.icon` is
    // unset, eframe substitutes its own default icon and overwrites the Dock
    // tile. The bundle's PowerTask.icns still provides the Finder icon.
    let app_icon = eframe::icon_data::from_png_bytes(crate::assets::APP_ICON_PNG)
        .ok()
        .map(std::sync::Arc::new);

    let mut viewport = ViewportBuilder::default()
        .with_title("PowerTask")
        .with_inner_size([content.x, content.y])
        .with_min_inner_size([content.x, ui::COMPACT_H])
        .with_max_inner_size([content.x, ui::LABELED_H])
        .with_resizable(false)
        .with_decorations(true)
        .with_has_shadow(true)
        .with_transparent(false)
        .with_active(true)
        .with_taskbar(true)
        .with_window_level(level);
    if let Some(icon) = app_icon {
        viewport = viewport.with_icon(icon);
    }
    if capture.is_some() {
        viewport = viewport.with_position(pos2(100.0, 100.0));
    } else if let Some(pos) = saved_pos {
        viewport = viewport.with_position(pos);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: capture.is_none() && saved_pos.is_none(),
        persist_window: false,
        ..Default::default()
    };

    let init = AppInit {
        ini_path,
        settings,
        initial_outer_pos: saved_pos,
        capture,
    };
    let res = eframe::run_native(
        "PowerTask",
        options,
        Box::new(move |cc| {
            let mut app = PowerTaskApp::new(cc, init);
            if let Some(path) = initial_file {
                app.load_recording_from_path_for_cli(path);
            }
            if app.capture.is_some() {
                app.setup_capture_state(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    );
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("PowerTask failed to start: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::DisplayBounds;

    fn displays() -> Vec<DisplayBounds> {
        vec![
            DisplayBounds { x: 0.0, y: 0.0, width: 1440.0, height: 900.0 },
            DisplayBounds { x: -1920.0, y: -200.0, width: 1920.0, height: 1080.0 },
        ]
    }

    fn settings_at(x: Option<i32>, y: Option<i32>) -> Settings {
        Settings { window_x: x, window_y: y, ..Settings::default() }
    }

    #[test]
    fn saved_position_requires_a_visible_title_bar() {
        let d = displays();
        // Centered on the primary display.
        assert!(choose_saved_position_in(&settings_at(Some(500), Some(300)), 292.0, 56.0, &d).is_some());
        // No saved coordinates yet.
        assert!(choose_saved_position_in(&settings_at(None, None), 292.0, 56.0, &d).is_none());
        // Only one coordinate present.
        assert!(choose_saved_position_in(&settings_at(Some(500), None), 292.0, 56.0, &d).is_none());
        // Far off-screen (e.g. monitor unplugged).
        assert!(choose_saved_position_in(&settings_at(Some(5000), Some(300)), 292.0, 56.0, &d).is_none());
        assert!(choose_saved_position_in(&settings_at(Some(500), Some(-400)), 292.0, 56.0, &d).is_none());
        // Below the primary display but inside the vertical span of the left display.
        assert!(choose_saved_position_in(&settings_at(Some(100), Some(950)), 292.0, 56.0, &d).is_none());
        // Second display with negative origin (left of primary).
        assert!(choose_saved_position_in(&settings_at(Some(-1000), Some(100)), 292.0, 56.0, &d).is_some());
        // Title bar 5 px above the top edge is still grabbable (12 px probe is inside).
        assert!(choose_saved_position_in(&settings_at(Some(500), Some(-5)), 292.0, 56.0, &d).is_some());
        // Degenerate sizes are rejected.
        assert!(choose_saved_position_in(&settings_at(Some(500), Some(300)), 0.0, 56.0, &d).is_none());
        assert!(choose_saved_position_in(&settings_at(Some(500), Some(300)), 292.0, -1.0, &d).is_none());
    }

    #[test]
    fn file_argument_parsing() {
        let dir = std::env::temp_dir().join(format!("powertask-args-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rec = dir.join("demo.rec");
        std::fs::write(&rec, vec![0u8; 40]).unwrap();
        let path = rec.to_string_lossy().to_string();
        // First existing file argument wins; flags and missing paths are skipped.
        let args = vec![
            "--capture".to_string(),
            dir.to_string_lossy().to_string(),
            "main".to_string(),
            "--unknown".to_string(),
            dir.join("missing.rec").to_string_lossy().to_string(),
            path.clone(),
        ];
        assert_eq!(find_file_argument(&args), Some(rec.clone()));
        assert_eq!(find_file_argument(&[]), None);
        assert_eq!(find_file_argument(&["--capture".into(), path.clone(), "main".into()]), None);
        // A directory is not a file argument.
        assert_eq!(find_file_argument(&[dir.to_string_lossy().to_string()]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_sizes_match_layout() {
        assert_eq!(ui::content_size(true), eframe::egui::vec2(292.0, 56.0));
        assert_eq!(ui::content_size(false), eframe::egui::vec2(292.0, 44.0));
    }
}

fn find_file_argument(args: &[String]) -> Option<PathBuf> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--capture" {
            i += 3;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        let p = PathBuf::from(a);
        if p.is_file() {
            return Some(p);
        }
        i += 1;
    }
    None
}
