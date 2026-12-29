use std::collections::VecDeque;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::mpsc::{Receiver, channel};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Ui, ViewportCommand, ViewportId, WindowLevel, pos2};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle,
};

use crate::input::{self, SynthState};
use crate::macos::{
    self, AlertHandle, AlertResponse, AlertTone, CMD_CLOSE_WINDOW, CMD_MINIMIZE, CMD_QUIT,
    MacMenuState, NativeMenu,
};
use crate::model::{
    Event, HotkeyChoice, Mode, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONDOWN, WM_RBUTTONUP, parse_atoi, speed_report_parts,
};
use crate::recording;
use crate::settings::Settings;
use crate::ui;

const TIMER_STATUS_MS: u64 = 50;
const TIMER_RECORD_MS: u64 = 10;
const TIMER_PLAYBACK_START_MS: u64 = 25;

const CMD_OPEN: u16 = 0x8000;
const CMD_SAVE: u16 = 0x8001;
const CMD_REC: u16 = 0x8002;
const CMD_PLAY: u16 = 0x8003;
const CMD_EXPORT_EXE: u16 = 0x8004;
const CMD_SETTINGS: u16 = 0x8005;
const CMD_SPEED_HALF: u16 = 0x8006;
const CMD_SPEED_ONE: u16 = 0x8007;
const CMD_SPEED_TWO: u16 = 0x8008;
const CMD_SPEED_CUSTOM: u16 = 0x8009;
const CMD_SPEED_HUNDRED: u16 = 0x800a;
const CMD_CONTINUOUS: u16 = 0x800b;
const CMD_LOOPS: u16 = 0x800c;
const CMD_WEBSITE: u16 = 0x800d;
const CMD_ABOUT: u16 = 0x800e;
const CMD_TOPMOST: u16 = 0x8017;
const CMD_SHOW_LABELS: u16 = 0x8018;
const CMD_SET_CUSTOM_SPEED: u16 = 0x8019;
const CMD_EXPORT_MAC: u16 = 0x801c;

pub struct AppInit {
    pub ini_path: PathBuf,
    pub settings: Settings,
    pub initial_outer_pos: Option<Pos2>,
    pub capture: Option<crate::capture::CaptureConfig>,
}

// ---------------------------------------------------------------- async work

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilePurpose {
    Open,
    SaveRec,
    ExportExe,
    ExportMac,
}

struct PendingFile {
    purpose: FilePurpose,
    fut: Pin<Box<dyn Future<Output = Option<PathBuf>>>>,
}

struct AlertRequest {
    purpose: AlertPurpose,
    title: String,
    body: String,
    tone: AlertTone,
    buttons: Vec<String>,
    input_initial: Option<String>,
}

enum AlertPurpose {
    None,
    InvalidRecording {
        path: PathBuf,
        events: Vec<Event>,
        title: String,
    },
    PermissionHelp,
    InputLoops,
    InputCustomSpeed,
}

struct MacExportJob {
    rx: Receiver<Result<recording::CompileInfo, (PathBuf, String)>>,
    target: PathBuf,
}

/// Copyable parent-window handle used to attach rfd panels as sheets to our
/// actual NSWindow (never falling back to a blocking app-modal panel).
#[derive(Clone, Copy)]
struct DialogParent {
    window: RawWindowHandle,
    display: RawDisplayHandle,
}

impl HasWindowHandle for DialogParent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // Safety: the handle comes from the live eframe window. rfd only copies
        // the raw handle while the window is alive.
        unsafe { Ok(WindowHandle::borrow_raw(self.window)) }
    }
}

impl HasDisplayHandle for DialogParent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // Safety: same as above, for the live display connection.
        unsafe { Ok(DisplayHandle::borrow_raw(self.display)) }
    }
}

pub struct PowerTaskApp {
    ini_path: PathBuf,
    settings: Settings,
    events: Vec<Event>,
    current_path: Option<PathBuf>,
    display_title: String,
    mode: Mode,

    speed: i32,
    speed_custom: i32,
    loops: u32,
    continuous: bool,
    record_hotkey: u8,
    play_hotkey: u8,
    topmost: bool,
    show_labels: bool,
    window_outer_pos: Option<Pos2>,
    /// Content-area rectangle in screen points (egui/winit top-left coordinates).
    window_inner_rect: Option<egui::Rect>,

    clock_origin: Instant,
    next_status_tick: Instant,

    rec_start: Instant,
    rec_poll_due: Instant,
    rec_keys: [bool; 256],
    rec_mouse_sum: u8,

    play_start: Instant,
    play_index: usize,
    play_loops_done: u32,
    play_due: Option<Instant>,
    play_cycle_end_due: Option<Instant>,
    play_left_click_seen: bool,
    play_last_button_left_down: bool,
    synth: SynthState,

    rec_hotkey_was_down: bool,
    play_hotkey_was_down: bool,

    textures: ui::Textures,
    window_configured: bool,
    menu: NativeMenu,
    last_title: String,
    closing: bool,
    pub capture: Option<crate::capture::CaptureConfig>,

    alerts: VecDeque<AlertRequest>,
    active_alert: Option<(AlertPurpose, AlertHandle)>,
    pending_file: Option<PendingFile>,
    export_job: Option<MacExportJob>,
    dialog_parent: Option<DialogParent>,
}

impl PowerTaskApp {
    pub fn new(cc: &eframe::CreationContext<'_>, init: AppInit) -> Self {
        ui::install_fonts(&cc.egui_ctx);
        macos::force_light_appearance();
        macos::install_app_icon();
        // Finder "Open With" / drag-to-icon deliver .rec files via the app
        // delegate; hook it once the NSApplication delegate exists.
        macos::install_open_documents_handler();
        let textures = ui::Textures::new(&cc.egui_ctx);
        let now = Instant::now();
        let menu = NativeMenu::new();
        let show_labels = init.settings.hide_captions == 0;
        let app = Self {
            ini_path: init.ini_path,
            speed: init.settings.speed,
            speed_custom: init.settings.speed_custom,
            record_hotkey: init.settings.record_key,
            play_hotkey: init.settings.play_key,
            topmost: init.settings.topmost,
            show_labels,
            window_outer_pos: init.initial_outer_pos,
            window_inner_rect: None,
            settings: init.settings,
            events: Vec::new(),
            current_path: None,
            display_title: String::new(),
            mode: Mode::Idle,
            loops: 1,
            continuous: false,
            clock_origin: now,
            next_status_tick: now,
            rec_start: now,
            rec_poll_due: now,
            rec_keys: [false; 256],
            rec_mouse_sum: 0,
            play_start: now,
            play_index: 0,
            play_loops_done: 0,
            play_due: None,
            play_cycle_end_due: None,
            play_left_click_seen: false,
            play_last_button_left_down: false,
            synth: SynthState::new(),
            rec_hotkey_was_down: false,
            play_hotkey_was_down: false,
            textures,
            window_configured: false,
            menu,
            last_title: "PowerTask".to_string(),
            closing: false,
            capture: init.capture,
            alerts: VecDeque::new(),
            active_alert: None,
            pending_file: None,
            export_job: None,
            dialog_parent: None,
        };
        if std::env::var_os("POWERTASK_DEBUG").is_some() {
            eprintln!(
                "powertask: exe={:?} post_access={} listen_access={}",
                std::env::current_exe().ok(),
                input::post_access(),
                input::listen_access()
            );
        }
        app.refresh_main_menu();
        app
    }

    fn now_tick(&self) -> u32 {
        input::tick_now(self.clock_origin)
    }

    fn menu_state(&self) -> MacMenuState {
        MacMenuState {
            speed: self.speed,
            speed_custom: self.speed_custom,
            continuous: self.continuous,
            loops: self.loops,
            record_key: self.record_hotkey,
            play_key: self.play_hotkey,
            topmost: self.topmost,
            show_labels: self.show_labels,
            mode: match self.mode {
                Mode::Idle => 0,
                Mode::Recording => 1,
                Mode::Playing => 2,
            },
        }
    }

    fn refresh_main_menu(&self) {
        macos::install_main_menu(&self.menu.target, &self.menu_state());
    }

    fn window_title(&self) -> String {
        match self.mode {
            Mode::Recording => {
                let s = self.rec_start.elapsed().as_secs();
                format!("REC {:02}:{:02}", s / 60, s % 60)
            }
            Mode::Playing => {
                let s = self.play_start.elapsed().as_secs();
                let total = if self.continuous { 0 } else { self.loops };
                format!(
                    "{:02}:{:02} ({}/{}{})",
                    s / 60,
                    s % 60,
                    self.play_loops_done + 1,
                    total,
                    if self.continuous { "*" } else { "" }
                )
            }
            Mode::Idle => {
                if self.display_title.is_empty() {
                    "PowerTask".to_string()
                } else {
                    self.display_title.clone()
                }
            }
        }
    }

    fn notify_repaint(&self, ctx: &egui::Context) {
        let now = Instant::now();
        let mut next: Option<Instant> = Some(self.next_status_tick);
        let consider = |slot: &mut Option<Instant>, t: Instant| {
            if slot.is_none_or(|cur| t < cur) {
                *slot = Some(t);
            }
        };
        if self.mode == Mode::Recording {
            consider(&mut next, self.rec_poll_due);
        }
        if self.mode == Mode::Playing {
            if let Some(t) = self.play_due {
                consider(&mut next, t);
            }
            if let Some(t) = self.play_cycle_end_due {
                consider(&mut next, t);
            }
        }
        if let Some(t) = next {
            ctx.request_repaint_after(t.saturating_duration_since(now));
        }
    }

    fn save_settings(&mut self) {
        self.settings.window_x = self.window_outer_pos.map(|p| p.x.round() as i32);
        self.settings.window_y = self.window_outer_pos.map(|p| p.y.round() as i32);
        self.settings.speed = self.speed;
        self.settings.speed_custom = self.speed_custom;
        self.settings.topmost = self.topmost;
        self.settings.record_key = self.record_hotkey;
        self.settings.play_key = self.play_hotkey;
        self.settings.hide_captions = if self.show_labels { 0 } else { 12 };
        let _ = self.settings.save_to(&self.ini_path);
    }

    fn request_quit(&mut self, ctx: &egui::Context) {
        // Never leave synthetic keys or mouse buttons held down after quitting
        // mid-playback.
        self.synth.release_synthetic();
        if self.mode == Mode::Playing {
            self.finish_playback_stop();
        }
        if self.capture.is_none() {
            self.save_settings();
        }
        self.closing = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }

    fn show_content_size(&self) -> egui::Vec2 {
        ui::content_size(self.show_labels)
    }

    fn notify_content_resize(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::InnerSize(self.show_content_size()));
        ctx.request_repaint();
    }

    fn has_modal_work(&self) -> bool {
        self.active_alert.is_some()
            || !self.alerts.is_empty()
            || self.pending_file.is_some()
            || self.export_job.is_some()
    }

    // ------------------------------------------------------------------ alerts

    fn queue_alert(
        &mut self,
        purpose: AlertPurpose,
        title: impl Into<String>,
        body: impl Into<String>,
        tone: AlertTone,
        buttons: &[&str],
        input_initial: Option<String>,
    ) {
        self.alerts.push_back(AlertRequest {
            purpose,
            title: title.into(),
            body: body.into(),
            tone,
            buttons: buttons.iter().map(|s| s.to_string()).collect(),
            input_initial,
        });
        // Wake the loop promptly so the sheet appears without waiting for the 50 ms timer.
        // (The egui context is requested in App::ui after this call.)
    }

    fn alert_info(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.queue_alert(AlertPurpose::None, title, body, AlertTone::Info, &["OK"], None);
    }

    fn alert_error(&mut self, title: impl Into<String>, body: impl Into<String>) {
        self.queue_alert(AlertPurpose::None, title, body, AlertTone::Error, &["OK"], None);
    }

    fn alert_confirm(
        &mut self,
        purpose: AlertPurpose,
        title: impl Into<String>,
        body: impl Into<String>,
        primary: &str,
        secondary: &str,
        tone: AlertTone,
    ) {
        self.queue_alert(purpose, title, body, tone, &[primary, secondary], None);
    }

    fn alert_input(&mut self, purpose: AlertPurpose, title: impl Into<String>, prompt: impl Into<String>, initial: String) {
        self.queue_alert(purpose, title, prompt, AlertTone::Input, &["OK", "Cancel"], Some(initial));
    }

    fn alert_nothing_recorded(&mut self) {
        self.alert_info(
            "Nothing Recorded",
            "Press the blue Rec button to start a new recording.",
        );
    }

    fn poll_alerts(&mut self, ctx: &egui::Context) {
        loop {
            if self.active_alert.is_none() {
                let Some(req) = self.alerts.pop_front() else { break };
                let button_refs: Vec<&str> = req.buttons.iter().map(String::as_str).collect();
                let handle = macos::start_alert_sheet(
                    &req.title,
                    &req.body,
                    req.tone,
                    &button_refs,
                    req.input_initial.as_deref(),
                );
                self.active_alert = Some((req.purpose, handle));
            }
            let response = match self.active_alert.as_ref() {
                Some((_, handle)) => handle.poll(),
                None => break,
            };
            let Some(response) = response else { break };
            let (purpose, _) = self.active_alert.take().unwrap();
            self.handle_alert_response(ctx, purpose, response);
        }
    }

    fn handle_alert_response(&mut self, ctx: &egui::Context, purpose: AlertPurpose, response: AlertResponse) {
        match purpose {
            AlertPurpose::None => {}
            AlertPurpose::InvalidRecording { path, events, title } => {
                if matches!(response, AlertResponse::Button(0)) {
                    self.events = events;
                    self.current_path = Some(path);
                    self.display_title = title;
                    ctx.request_repaint();
                }
            }
            AlertPurpose::PermissionHelp => {
                if matches!(response, AlertResponse::Button(0)) {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                        .spawn();
                }
            }
            AlertPurpose::InputLoops => {
                if let AlertResponse::Input(Some(text)) = response {
                    let v = parse_atoi(&text);
                    self.loops = if v < 2 { 1 } else { v as u32 };
                    self.continuous = false;
                    self.refresh_main_menu();
                    ctx.request_repaint();
                }
            }
            AlertPurpose::InputCustomSpeed => {
                if let AlertResponse::Input(Some(text)) = response {
                    let v = parse_atoi(&text);
                    self.speed_custom = if v < 1 { 1 } else if v <= 1000 { v } else { 1000 };
                    self.speed = self.speed_custom;
                    self.refresh_main_menu();
                    ctx.request_repaint();
                }
            }
        }
    }

    // ------------------------------------------------------------ permissions

    fn permissions_available(&mut self, need_listen: bool) -> bool {
        if std::env::var_os("POWERTASK_SKIP_PERMISSIONS").is_some()
            || std::env::var_os("TINYTASK_SKIP_PERMISSIONS").is_some()
            || self.capture.is_some()
        {
            return true;
        }
        let post = input::post_access();
        let listen = input::listen_access();
        if post && (!need_listen || listen) {
            return true;
        }
        let (post, listen) = input::request_permissions(true);
        if post && (!need_listen || listen) {
            return true;
        }
        let body = if need_listen && !listen {
            "PowerTask needs Accessibility and Input Monitoring permission to record input.\n\nEnable PowerTask in System Settings > Privacy & Security, then try again."
        } else {
            "PowerTask needs Accessibility permission to replay input.\n\nEnable PowerTask in System Settings > Privacy & Security > Accessibility, then try again."
        };
        self.alert_confirm(
            AlertPurpose::PermissionHelp,
            "Permission Needed",
            body,
            "Open System Settings",
            "Not Now",
            AlertTone::Warning,
        );
        false
    }

    // ------------------------------------------------------------------- files

    pub fn load_recording_from_path_for_cli(&mut self, path: PathBuf) {
        self.load_recording_from_path(path);
    }

    fn load_recording_from_path(&mut self, path: PathBuf) {
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(_) => {
                self.alert_error(
                    "Unable to Read File",
                    format!("Unable to read file \u{201c}{}\u{201d}.", path.display()),
                );
                return;
            }
        };
        let title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());

        // Import a recording embedded in a compiled TinyTask 1.77 .exe.
        if let Some(events) = recording::extract_compiled_tinytask_events(&data) {
            self.events = events;
            self.current_path = Some(path);
            self.display_title = title;
            return;
        }

        let invalid = recording::recording_looks_invalid(&data);
        let events = recording::parse_recording(&data);
        // TinyTask frees the old recording before validating the new one.
        self.events.clear();
        if invalid {
            self.alert_confirm(
                AlertPurpose::InvalidRecording {
                    path: path.clone(),
                    events,
                    title: title.clone(),
                },
                "Invalid Recording",
                "This file does not appear to be a valid recording.\n\nLoad anyway?",
                "Load Anyway",
                "Cancel",
                AlertTone::Warning,
            );
            return;
        }
        self.events = events;
        self.current_path = Some(path);
        self.display_title = title;
    }

    fn start_file_dialog<F>(&mut self, purpose: FilePurpose, fut: F)
    where
        F: Future<Output = Option<PathBuf>> + 'static,
    {
        self.pending_file = Some(PendingFile {
            purpose,
            fut: Box::pin(fut),
        });
    }

    fn base_save_name(&self, ext: &str, fallback: &str) -> String {
        if let Some(cur) = &self.current_path {
            let stem = cur
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty());
            if let Some(stem) = stem {
                return format!("{stem}.{ext}");
            }
        }
        fallback.to_string()
    }

    fn new_file_dialog(&self) -> rfd::AsyncFileDialog {
        let dlg = rfd::AsyncFileDialog::new();
        match self.dialog_parent.as_ref() {
            Some(parent) => dlg.set_parent(parent),
            None => dlg,
        }
    }

    fn command_open(&mut self) {
        if self.mode != Mode::Idle || self.has_modal_work() {
            return;
        }
        let mut dlg = self.new_file_dialog()
            .add_filter("TinyTask Recording (*.rec; *.exe)", &["rec", "exe"])
            .add_filter("All Files", &["*"]);
        if let Some(parent) = self.current_path.as_ref().and_then(|p| p.parent()) {
            if parent.is_dir() {
                dlg = dlg.set_directory(parent);
            }
        }
        let fut = async move { dlg.pick_file().await.map(|f| f.path().to_path_buf()) };
        self.start_file_dialog(FilePurpose::Open, fut);
    }

    fn command_save(&mut self) {
        if self.mode != Mode::Idle || self.has_modal_work() {
            return;
        }
        if self.events.is_empty() {
            self.alert_nothing_recorded();
            return;
        }
        let mut dlg = self.new_file_dialog()
            .add_filter("PowerTask Recording (*.rec)", &["rec"])
            .add_filter("All Files", &["*"])
            .set_file_name(self.base_save_name("rec", "Untitled.rec"));
        if let Some(parent) = self.current_path.as_ref().and_then(|p| p.parent()) {
            if parent.is_dir() {
                dlg = dlg.set_directory(parent);
            }
        }
        let fut = async move { dlg.save_file().await.map(|f| f.path().to_path_buf()) };
        self.start_file_dialog(FilePurpose::SaveRec, fut);
    }

    fn command_export_exe(&mut self) {
        if self.mode != Mode::Idle || self.has_modal_work() {
            return;
        }
        if self.events.is_empty() {
            self.alert_nothing_recorded();
            return;
        }
        let mut dlg = self.new_file_dialog()
            .add_filter("TinyTask Program (*.exe)", &["exe"])
            .add_filter("All Files", &["*"])
            .set_file_name(self.base_save_name("exe", "PowerTask Recording.exe"));
        if let Some(parent) = self.current_path.as_ref().and_then(|p| p.parent()) {
            if parent.is_dir() {
                dlg = dlg.set_directory(parent);
            }
        }
        let fut = async move { dlg.save_file().await.map(|f| f.path().to_path_buf()) };
        self.start_file_dialog(FilePurpose::ExportExe, fut);
    }

    fn command_export_mac(&mut self) {
        if self.mode != Mode::Idle || self.has_modal_work() {
            return;
        }
        if self.events.is_empty() {
            self.alert_nothing_recorded();
            return;
        }
        let mut dlg = self.new_file_dialog()
            .add_filter("macOS Application (*.app)", &["app"])
            .add_filter("All Files", &["*"])
            .set_file_name(self.base_save_name("app", "PowerTask Recording.app"));
        if let Some(parent) = self.current_path.as_ref().and_then(|p| p.parent()) {
            if parent.is_dir() {
                dlg = dlg.set_directory(parent);
            }
        }
        let fut = async move { dlg.save_file().await.map(|f| f.path().to_path_buf()) };
        self.start_file_dialog(FilePurpose::ExportMac, fut);
    }

    fn export_report_body(path: &Path, total_bytes: u64, speed: i32, loops: u32) -> String {
        let (divisor, unit) = if total_bytes < 0x100001 {
            (1024u64, "KB")
        } else {
            (0x100000u64, " MB")
        };
        let size = total_bytes / divisor;
        let (spd, suffix) = speed_report_parts(speed);
        format!(
            "\u{201c}{}\u{201d}   ({} {})\n\nProgram attributes:\n----------------------------------\nExecution Speed:   {}{}\u{00d7}\nRepeat Loops:      {}",
            path.display(),
            size,
            unit,
            spd,
            suffix,
            loops.max(1)
        )
    }

    fn finish_export_exe(&mut self, mut target: PathBuf) {
        if !has_extension_ci(&target, "exe") {
            append_extension(&mut target, "exe");
        }
        let loops = self.loops.max(1);
        match recording::write_compiled_tinytask_exe(&target, &self.events, self.speed, loops) {
            Ok(info) => {
                // Only adopt the exported file as the current document once it
                // was actually written.
                self.current_path = Some(target.clone());
                self.display_title = target
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let body = Self::export_report_body(&info.path, info.total_bytes, info.speed, info.loops);
                self.alert_info("Export successful", body);
            }
            Err(err) => {
                self.alert_error(
                    "Export failed",
                    format!("Unable to export \u{201c}{}\u{201d}.\n\n{}", target.display(), err),
                );
            }
        }
    }

    fn finish_export_mac(&mut self, mut target: PathBuf) {
        if !has_extension_ci(&target, "app") {
            append_extension(&mut target, "app");
        }
        let events = self.events.clone();
        let speed = self.speed;
        let loops = self.loops.max(1);
        let t2 = target.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let result = recording::compile_standalone_app(&t2, &events, speed, loops)
                .map_err(|e| (t2.clone(), e));
            let _ = tx.send(result);
        });
        self.export_job = Some(MacExportJob { rx, target });
    }

    fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let Some(pf) = self.pending_file.as_mut() else { return };
        let mut cx = Context::from_waker(Waker::noop());
        let ready = match pf.fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => Some(v),
            Poll::Pending => None,
        };
        let Some(path) = ready else { return };
        let Some(pf) = self.pending_file.take() else { return };
        match pf.purpose {
            FilePurpose::Open => {
                if let Some(path) = path {
                    self.load_recording_from_path(path);
                }
            }
            FilePurpose::SaveRec => {
                if let Some(mut target) = path {
                    if !has_extension_ci(&target, "rec") {
                        append_extension(&mut target, "rec");
                    }
                    match std::fs::write(&target, recording::encode_recording(&self.events)) {
                        Ok(()) => {
                            self.current_path = Some(target.clone());
                            self.display_title = target
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                        }
                        Err(e) => self.alert_error(
                            "Unable to Save",
                            format!("Unable to write \u{201c}{}\u{201d}.\n\n{}", target.display(), e),
                        ),
                    }
                }
            }
            FilePurpose::ExportExe => {
                if let Some(target) = path {
                    self.finish_export_exe(target);
                }
            }
            FilePurpose::ExportMac => {
                if let Some(target) = path {
                    self.finish_export_mac(target);
                }
            }
        }
        ctx.request_repaint();
    }

    fn poll_export_job(&mut self, ctx: &egui::Context) {
        let Some(job) = self.export_job.as_ref() else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err((
                job.target.clone(),
                "export worker stopped unexpectedly".to_string(),
            )),
        };
        let _job = self.export_job.take();
        match result {
            Ok(info) => {
                self.current_path = Some(info.app_path.clone());
                self.display_title = info
                    .app_path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let body = Self::export_report_body(&info.app_path, info.reported_bytes, info.speed, info.loops);
                self.alert_info("Export successful", body);
            }
            Err((target, err)) => {
                self.alert_error(
                    "Export failed",
                    format!("Unable to export \u{201c}{}\u{201d}.\n\n{}", target.display(), err),
                );
            }
        }
        ctx.request_repaint();
    }

    // ------------------------------------------------------------------- modes

    fn start_recording(&mut self, now: Instant) {
        self.events.clear();
        self.mode = Mode::Recording;
        self.play_due = None;
        self.play_cycle_end_due = None;
        self.play_loops_done = 0;
        let (cx, cy) = input::cursor_position();
        self.rec_mouse_sum = ((cx.round() as i32) as u8).wrapping_add((cy.round() as i32) as u8);
        self.rec_keys = [false; 256];
        for vk in 1..=254u16 {
            self.rec_keys[vk as usize] = input::vk_is_down(vk);
        }
        self.rec_start = now;
        self.rec_poll_due = now + Duration::from_millis(TIMER_RECORD_MS);
        self.refresh_main_menu();
    }

    fn stop_recording(&mut self) {
        self.mode = Mode::Idle;
        recording::trim_recording_end(&mut self.events, 1);
        self.refresh_main_menu();
    }

    fn begin_playback_loop(&mut self, now: Instant) {
        self.synth.release_synthetic();
        self.play_start = now;
        self.play_index = 0;
        self.play_cycle_end_due = None;
        self.play_due = Some(now + Duration::from_millis(TIMER_PLAYBACK_START_MS));
    }

    fn finish_playback_stop(&mut self) {
        self.synth.release_synthetic();
        self.mode = Mode::Idle;
        self.play_loops_done = 0;
        self.play_due = None;
        self.play_cycle_end_due = None;
        self.refresh_main_menu();
    }

    fn start_playback(&mut self, now: Instant) -> bool {
        if self.events.is_empty() {
            self.alert_nothing_recorded();
            return false;
        }
        if !self.permissions_available(false) {
            return false;
        }
        self.loops = self.loops.max(1);
        self.play_loops_done = 0;
        self.mode = Mode::Playing;
        self.begin_playback_loop(now);
        self.refresh_main_menu();
        true
    }

    fn finish_playback_cycle(&mut self, now: Instant) {
        self.play_loops_done = self.play_loops_done.wrapping_add(1);
        if (self.play_loops_done < self.loops || self.continuous)
            && !input::stop_key_pressed(self.synth.synthetic_key_down(0x35))
        {
            self.begin_playback_loop(now);
        } else {
            self.finish_playback_stop();
        }
    }

    fn command_rec(&mut self, now: Instant) {
        if self.has_modal_work() {
            return;
        }
        match self.mode {
            Mode::Recording => self.stop_recording(),
            Mode::Playing => self.finish_playback_stop(),
            Mode::Idle => {
                if self.permissions_available(true) {
                    self.start_recording(now);
                }
            }
        }
    }

    fn command_play(&mut self, now: Instant) {
        if self.has_modal_work() {
            return;
        }
        match self.mode {
            Mode::Idle => {
                self.start_playback(now);
            }
            Mode::Playing => self.finish_playback_stop(),
            Mode::Recording => {}
        }
    }

    // ------------------------------------------------------------------- clock

    fn tick(&mut self, ctx: &egui::Context, now: Instant) {
        if now >= self.next_status_tick {
            self.next_status_tick = now + Duration::from_millis(TIMER_STATUS_MS);
            if !self.has_modal_work() {
                let rec_choice = HotkeyChoice::from_ini_byte(self.record_hotkey);
                let play_choice = HotkeyChoice::from_ini_byte(self.play_hotkey);
                let rec_down = input::hotkey_is_down(rec_choice, false);
                let play_down = input::hotkey_is_down(play_choice, true);
                let rec_edge = rec_down && !self.rec_hotkey_was_down;
                let play_edge = play_down && !self.play_hotkey_was_down;
                self.rec_hotkey_was_down = rec_down;
                self.play_hotkey_was_down = play_down;
                if rec_edge {
                    self.command_rec(now);
                } else if play_edge {
                    self.command_play(now);
                }
            }
            if self.mode == Mode::Playing
                && input::stop_key_pressed(self.synth.synthetic_key_down(0x35))
            {
                self.finish_playback_stop();
            }
        }

        if self.mode == Mode::Recording && now >= self.rec_poll_due {
            self.rec_poll_due = now + Duration::from_millis(TIMER_RECORD_MS);
            self.record_poll();
        }

        if self.mode == Mode::Playing {
            if let Some(end) = self.play_cycle_end_due {
                if now >= end {
                    self.play_cycle_end_due = None;
                    self.finish_playback_cycle(now);
                }
            }
            if self.mode == Mode::Playing {
                if let Some(due) = self.play_due {
                    if now >= due {
                        self.playback_tick(ctx, now);
                    }
                }
            }
        }
    }

    fn record_poll(&mut self) {
        let (fx, fy) = input::cursor_position();
        let cx = fx.round() as i32;
        let cy = fy.round() as i32;
        let hwnd_tag = if macos::app_is_active() { 1 } else { 0 };
        let mut out: Option<(u32, u32, u32)> = None;

        for vk in 1..=254u16 {
            let down = input::vk_is_down(vk);
            if down != self.rec_keys[vk as usize] {
                self.rec_keys[vk as usize] = down;
                match vk {
                    0xA0 => {}
                    1 => {
                        let msg = if down { WM_LBUTTONDOWN } else { WM_LBUTTONUP };
                        out = Some((msg, cx as u32, cy as u32));
                    }
                    2 => {
                        let msg = if down { WM_RBUTTONDOWN } else { WM_RBUTTONUP };
                        out = Some((msg, cx as u32, cy as u32));
                    }
                    _ => {
                        let msg = if down { WM_KEYDOWN } else { WM_KEYUP };
                        // Same encoding as TinyTask: wparam = (scan << 8) | vk,
                        // lparam = scan code from MapVirtualKeyA(vk, 0).
                        let (wparam, lparam) = input::key_event_words(vk);
                        out = Some((msg, wparam, lparam));
                    }
                }
                break;
            }
        }

        if out.is_none() && cx != 0 && cy != 0 {
            let sum = (cx as u8).wrapping_add(cy as u8);
            if sum != self.rec_mouse_sum {
                self.rec_mouse_sum = sum;
                out = Some((WM_MOUSEMOVE, cx as u32, cy as u32));
            }
        }

        if let Some((msg, wparam, lparam)) = out {
            let t = self.now_tick();
            self.events.push(Event::new(msg, wparam, lparam, t, hwnd_tag));
        }
    }

    fn playback_tick(&mut self, ctx: &egui::Context, now: Instant) {
        if self.mode != Mode::Playing {
            return;
        }
        let len = self.events.len();
        let mut left_event = false;
        if self.play_index < len {
            let ev = self.events[self.play_index];
            left_event = self.synth.replay_event(&ev);
            match ev.msg {
                WM_LBUTTONDOWN => self.play_last_button_left_down = true,
                WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
                    self.play_last_button_left_down = false
                }
                _ => {}
            }
        }
        if left_event {
            self.play_left_click_seen = true;
        }
        self.play_index += 1;

        if self.play_index < len && self.events[self.play_index].msg != 0 {
            let delay_ms: u32;
            if self.speed < 100 {
                let cur_tick = if self.play_index > 0 {
                    self.events[self.play_index - 1].time
                } else {
                    0
                };
                let next_tick = self.events[self.play_index].time;
                let delta = next_tick.wrapping_sub(cur_tick);
                delay_ms = input::adjusted_delay_ms(delta, self.speed);
            } else {
                let mut moved = false;
                while !self.play_last_button_left_down
                    && self.play_index < len
                    && self.events[self.play_index].msg == WM_MOUSEMOVE
                {
                    let ev = self.events[self.play_index];
                    let next_is_move = self
                        .events
                        .get(self.play_index + 1)
                        .map(|e| e.msg == WM_MOUSEMOVE)
                        .unwrap_or(false);
                    if self.play_index % 6 == 0 || !next_is_move {
                        self.synth
                            .post_mouse_move(ev.mouse_x() as f64, ev.mouse_y() as f64);
                        moved = true;
                    }
                    self.play_index += 1;
                }
                delay_ms = if moved { 75 } else { 1 };
            }
            self.play_due = Some(now + Duration::from_millis(delay_ms as u64));
            ctx.request_repaint_after(Duration::from_millis(delay_ms as u64));
            return;
        }

        // End of this pass. The original waits half the double-click time when a
        // left click was replayed; do that asynchronously so the UI never blocks.
        self.play_due = None;
        let wait = if self.play_left_click_seen {
            macos::double_click_cooldown()
        } else {
            Duration::ZERO
        };
        if wait.is_zero() {
            self.finish_playback_cycle(now);
        } else {
            self.play_cycle_end_due = Some(now + wait);
            ctx.request_repaint_after(wait);
        }
    }

    // ---------------------------------------------------------------- commands

    fn handle_toolbar_button(&mut self, ctx: &egui::Context, idx: usize, now: Instant) {
        match idx {
            0 => self.command_open(),
            1 => self.command_save(),
            2 => self.command_rec(now),
            3 => self.command_play(now),
            4 => self.command_export_exe(),
            5 => self.open_settings_popup(ctx),
            _ => {}
        }
    }

    fn open_settings_popup(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Idle || self.has_modal_work() {
            return;
        }
        let (cx, cy) = input::cursor_position();
        let screen_h = input::main_display_bounds().height;
        // A toolbar click already has the cursor on the Settings button. When
        // the popup is invoked from the app menu or with Cmd+, the cursor can
        // be anywhere (often up in the menu bar), so anchor it under the button.
        let on_toolbar = self
            .window_inner_rect
            .is_some_and(|r| r.expand(4.0).contains(pos2(cx as f32, cy as f32)));
        let pos = if on_toolbar {
            Some((cx, cy))
        } else {
            self.window_inner_rect.map(|r| {
                (
                    r.min.x as f64 + (ui::PAD_X + 5.0 * ui::CELL_W + ui::CELL_W / 2.0) as f64,
                    r.max.y as f64 + 4.0,
                )
            })
        };
        let _ = self.menu.drain();
        // Dispatching to the main queue means the NSMenu tracking loop starts
        // only after this egui frame has returned. No re-entrant modal loop.
        macos::schedule_preferences_popup(
            self.menu.target.clone(),
            self.menu_state(),
            pos,
            screen_h,
        );
        ctx.request_repaint();
    }

    fn handle_command(&mut self, ctx: &egui::Context, cmd: u16, now: Instant) {
        match cmd {
            CMD_QUIT | CMD_CLOSE_WINDOW => {
                self.request_quit(ctx);
                return;
            }
            CMD_MINIMIZE => {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(true));
                return;
            }
            _ => {}
        }
        if self.has_modal_work() {
            // Sheets/file panels already own the foreground; ignore other actions.
            if cmd == CMD_SETTINGS {
                return;
            }
        }
        match cmd {
            CMD_OPEN => self.command_open(),
            CMD_SAVE => self.command_save(),
            CMD_EXPORT_EXE => self.command_export_exe(),
            CMD_EXPORT_MAC => self.command_export_mac(),
            CMD_REC => {
                if !self.has_modal_work() {
                    self.command_rec(now)
                }
            }
            CMD_PLAY => {
                if !self.has_modal_work() {
                    self.command_play(now)
                }
            }
            CMD_SETTINGS => self.open_settings_popup(ctx),
            CMD_SPEED_HALF => {
                self.speed = 1;
                self.refresh_main_menu();
            }
            CMD_SPEED_ONE => {
                self.speed = 0;
                self.refresh_main_menu();
            }
            CMD_SPEED_TWO => {
                self.speed = 2;
                self.refresh_main_menu();
            }
            CMD_SPEED_CUSTOM => {
                self.speed = self.speed_custom;
                self.refresh_main_menu();
            }
            CMD_SPEED_HUNDRED => {
                self.speed = 100;
                self.refresh_main_menu();
            }
            CMD_CONTINUOUS => {
                self.continuous = !self.continuous;
                self.refresh_main_menu();
            }
            CMD_LOOPS => {
                if !self.has_modal_work() {
                    self.alert_input(
                        AlertPurpose::InputLoops,
                        "Set Playback Loops",
                        "Set the number of playback loops:",
                        self.loops.max(1).to_string(),
                    );
                }
            }
            CMD_SET_CUSTOM_SPEED => {
                if !self.has_modal_work() {
                    self.alert_input(
                        AlertPurpose::InputCustomSpeed,
                        "Set Custom Speed",
                        "Playback speed multiplier (1\u{2013}100):",
                        self.speed_custom.to_string(),
                    );
                }
            }
            CMD_TOPMOST => {
                self.topmost = !self.topmost;
                let level = if self.topmost { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal };
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::WindowLevel(level));
                self.refresh_main_menu();
                ctx.request_repaint();
            }
            CMD_SHOW_LABELS => {
                self.show_labels = !self.show_labels;
                self.settings.hide_captions = if self.show_labels { 0 } else { 12 };
                self.notify_content_resize(ctx);
                self.refresh_main_menu();
            }
            CMD_WEBSITE => {
                let ok = std::process::Command::new("/usr/bin/open")
                    .arg("https://www.tinytask.net")
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !ok {
                    self.alert_error(
                        "Unable to Open Website",
                        "Unable to connect to \u{201c}www.tinytask.net\u{201d}.",
                    );
                }
            }
            CMD_ABOUT => {
                self.alert_info(
                    "PowerTask 1.77",
                    "A native macOS fork of TinyTask 1.77.\n\nOriginal TinyTask \u{00a9} 2019, All Rights Reserved.\nBuild Date:  Nov 4 2019 @ 03:40:02\n\nhttps://www.tinytask.net\n\nRebuilt for macOS in Rust.",
                );
            }
            0x800f => {
                self.record_hotkey = 0;
                self.refresh_main_menu();
            }
            0x8010 => self.try_record_hotkey(1),
            0x8011 => self.try_record_hotkey(8),
            0x8012 => self.try_record_hotkey(12),
            0x8013 => {
                self.play_hotkey = 0;
                self.refresh_main_menu();
            }
            0x8014 => self.try_play_hotkey(1),
            0x8015 => self.try_play_hotkey(8),
            0x8016 => self.try_play_hotkey(12),
            _ => {}
        }
    }

    fn try_record_hotkey(&mut self, code: u8) {
        if self.play_hotkey != code {
            self.record_hotkey = code;
            self.refresh_main_menu();
        } else {
            self.alert_info(
                "Hotkey Conflict",
                "That key is already assigned to the other action. Choose a different hotkey.",
            );
        }
    }

    fn try_play_hotkey(&mut self, code: u8) {
        if self.record_hotkey != code {
            self.play_hotkey = code;
            self.refresh_main_menu();
        } else {
            self.alert_info(
                "Hotkey Conflict",
                "That key is already assigned to the other action. Choose a different hotkey.",
            );
        }
    }

    // ----------------------------------------------------------------- capture

    pub fn setup_capture_state(&mut self, ctx: &egui::Context) {
        let Some(cap) = self.capture.as_ref() else { return };
        let state = cap.state.clone();
        let now = Instant::now();
        match state.as_str() {
            "recording" => {
                self.mode = Mode::Recording;
                self.rec_start = now.checked_sub(Duration::from_secs(5)).unwrap_or(now);
            }
            "playing" => {
                self.mode = Mode::Playing;
                self.loops = 1;
                self.continuous = false;
                self.play_loops_done = 0;
                self.play_start = now.checked_sub(Duration::from_secs(6)).unwrap_or(now);
                self.play_due = None;
            }
            "compact" => {
                self.show_labels = false;
            }
            _ => {}
        }
        ctx.request_repaint();
    }

    pub fn end_capture(&mut self, ctx: &egui::Context) {
        self.closing = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }

    fn capture_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let _ = ui::show_toolbar(
            ui,
            &self.textures,
            self.show_labels,
            self.mode == Mode::Recording,
            self.mode == Mode::Playing,
        );
        crate::capture::capture_tick(self, ctx);
    }
}

impl eframe::App for PowerTaskApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [1.0, 1.0, 1.0, 1.0]
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();

        if let (Ok(window), Ok(display)) = (frame.window_handle(), frame.display_handle()) {
            self.dialog_parent = Some(DialogParent {
                window: window.as_raw(),
                display: display.as_raw(),
            });
        }

        if !self.window_configured {
            macos::configure_main_window();
            self.window_configured = true;
        }

        let vp = ctx.input(|i| i.viewport().clone());
        if let Some(r) = vp.outer_rect {
            self.window_outer_pos = Some(r.min);
        }
        self.window_inner_rect = vp.inner_rect;
        if vp.close_requested() && !self.closing {
            if self.capture.is_none() {
                self.save_settings();
            }
            self.closing = true;
        }

        if self.capture.is_some() {
            self.capture_ui(ui, &ctx);
            return;
        }

        let wanted = self.show_content_size();
        let host = ui.max_rect();
        if (host.size() - wanted).length() > 0.6 && !self.closing {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::InnerSize(wanted));
        }

        if !self.closing {
            // Always drain asynchronous native work first; none of these calls block.
            self.poll_file_dialog(&ctx);
            self.poll_export_job(&ctx);
            self.poll_alerts(&ctx);
            for path in macos::take_opened_files() {
                if self.mode == Mode::Idle && !self.has_modal_work() {
                    self.load_recording_from_path(path);
                }
            }

            self.tick(&ctx, now);

            let clicked = ui::show_toolbar(
                ui,
                &self.textures,
                self.show_labels,
                self.mode == Mode::Recording,
                self.mode == Mode::Playing,
            );
            if let Some(idx) = clicked {
                self.handle_toolbar_button(&ctx, idx, now);
            }

            // Commands from the native menu bar, global shortcuts or the Settings popup.
            let commands = self.menu.drain();
            for cmd in commands {
                if self.closing {
                    break;
                }
                self.handle_command(&ctx, cmd, now);
            }

            // A response may have queued a sheet; present it on this same frame.
            self.poll_alerts(&ctx);

            let title = self.window_title();
            if title != self.last_title {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Title(title.clone()));
                self.last_title = title;
            }
        }

        self.notify_repaint(&ctx);
    }
}

impl Drop for PowerTaskApp {
    fn drop(&mut self) {
        // Releasing here covers window-close, Cmd+Q and Dock "Quit" while a
        // playback holds synthetic keys or mouse buttons down.
        self.synth.release_synthetic();
        if self.capture.is_none() {
            self.save_settings();
        }
    }
}

pub fn has_extension_ci(path: &Path, ext: &str) -> bool {
    path.file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{ext}")))
        .unwrap_or(false)
}

pub fn append_extension(path: &mut PathBuf, ext: &str) {
    let mut os = path.clone().into_os_string();
    os.push(format!(".{ext}"));
    *path = PathBuf::from(os);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_helpers_are_case_insensitive() {
        assert!(has_extension_ci(Path::new("/tmp/Macro.REC"), "rec"));
        assert!(has_extension_ci(Path::new("Macro.rec"), "rec"));
        assert!(!has_extension_ci(Path::new("Macro.rec.bak"), "rec"));
        assert!(!has_extension_ci(Path::new("rec"), "rec"));
        assert!(!has_extension_ci(Path::new("/tmp/rec/"), "rec"));
        let mut p = PathBuf::from("/tmp/My Macro");
        append_extension(&mut p, "app");
        assert_eq!(p, PathBuf::from("/tmp/My Macro.app"));
        // Dotted names (other than the wanted extension) still get the suffix.
        let mut p = PathBuf::from("/tmp/My.Macro");
        append_extension(&mut p, "exe");
        assert_eq!(p, PathBuf::from("/tmp/My.Macro.exe"));
    }

    #[test]
    fn export_report_uses_kb_and_mb_like_tinytask() {
        let body = PowerTaskApp::export_report_body(Path::new("/tmp/Macro.exe"), 39_932, 0, 1);
        assert!(body.contains("\u{201c}/tmp/Macro.exe\u{201d}   (38 KB)"), "{body}");
        assert!(body.contains("Execution Speed:   1\u{00d7}"), "{body}");
        assert!(body.contains("Repeat Loops:      1"), "{body}");

        // 0x100001 bytes is the first size reported in MB (bytes / 1048576).
        let body = PowerTaskApp::export_report_body(Path::new("/tmp/Big.exe"), 0x100001, 1, 3);
        assert!(body.contains("(1  MB)"), "{body}");
        assert!(body.contains("Execution Speed:   1/2\u{00d7}"), "{body}");
        assert!(body.contains("Repeat Loops:      3"), "{body}");

        let body = PowerTaskApp::export_report_body(Path::new("x"), 2 * 0x100000, 8, 0);
        assert!(body.contains("(2  MB)"), "{body}");
        assert!(body.contains("Execution Speed:   8\u{00d7}"), "{body}");
        assert!(body.contains("Repeat Loops:      1"), "{body}");
    }
}
