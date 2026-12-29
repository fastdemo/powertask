//! Hidden development capture harness (`--capture <dir> <state>`). Launching
//! with this flag renders one toolbar state to a PNG and quits.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, ColorImage, ScreenshotCallback, ViewportCommand, ViewportId};

use crate::app::PowerTaskApp;

#[derive(Clone)]
pub struct CaptureConfig {
    pub dir: PathBuf,
    pub state: String,
    pub frames: u32,
    pub requested: bool,
    pub done: Arc<AtomicBool>,
}

impl CaptureConfig {
    pub fn parse(args: &[String]) -> Option<Self> {
        let pos = args.iter().position(|a| a == "--capture")?;
        let dir = PathBuf::from(args.get(pos + 1)?);
        let state = args.get(pos + 2).cloned().unwrap_or_else(|| "main".to_string());
        Some(Self {
            dir,
            state,
            frames: 0,
            requested: false,
            done: Arc::new(AtomicBool::new(false)),
        })
    }
}

pub fn capture_tick(app: &mut PowerTaskApp, ctx: &egui::Context) {
    if app.capture.is_none() {
        return;
    }
    if app.capture.as_ref().unwrap().done.load(Ordering::SeqCst) {
        app.end_capture(ctx);
        return;
    }
    let frames = {
        let cap = app.capture.as_mut().unwrap();
        cap.frames += 1;
        cap.frames
    };
    if frames < 4 {
        ctx.request_repaint();
        return;
    }
    if !app.capture.as_ref().unwrap().requested {
        app.capture.as_mut().unwrap().requested = true;
        let dir = app.capture.as_ref().unwrap().dir.clone();
        let state = app.capture.as_ref().unwrap().state.clone();
        let done = app.capture.as_ref().unwrap().done.clone();
        let callback = ScreenshotCallback::new(move |image: Arc<ColorImage>| {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{state}.png"));
            save_color_image(&path, &image);
            done.store(true, Ordering::SeqCst);
        });
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Screenshot(callback));
    }
    if frames < 300 {
        ctx.request_repaint_after(std::time::Duration::from_millis(20));
    }
}

fn save_color_image(path: &std::path::Path, image: &ColorImage) {
    let size = image.resolution();
    let w = size[0] as u32;
    let h = size[1] as u32;
    let pixels = image.pixels();
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for p in pixels {
        let a = p.a();
        if a == 0 {
            rgba.extend_from_slice(&[255, 255, 255, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
        } else {
            let r = ((p.r() as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            let g = ((p.g() as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            let b = ((p.b() as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    if let Some(buf) = image::RgbaImage::from_raw(w, h, rgba) {
        let _ = buf.save(path);
    }
}
