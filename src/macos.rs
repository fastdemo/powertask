//! Native macOS AppKit integration for PowerTask.
//!
//! Everything here is non-blocking from the UI loop's point of view: alerts
//! are sheets completed via a callback, and the Settings NSMenu is dispatched
//! to the main queue after the current egui frame returns. File panels use
//! rfd's sheet-based future backend. This avoids re-entering winit/eframe while
//! an AppKit modal loop is running (the cause of the earlier freezes).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Imp, NSObject, Sel};
use objc2::{AllocAnyThread, ClassType, DefinedClass, define_class, ffi, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSAppearance,
    NSAppearanceNameAqua, NSApplication, NSColor, NSControlStateValueOff, NSControlStateValueOn,
    NSEvent, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSModalResponse, NSTextField,
    NSTitlebarSeparatorStyle,
};
use objc2_foundation::{MainThreadMarker, NSData, NSInteger, NSPoint, NSRect, NSSize, NSString};

// ---------------------------------------------------------------------------
// Target/action bridge
// ---------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PowerTaskMenuTarget"]
    #[ivars = Sender<u16>]
    pub struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(menuItemSelected:))]
        fn menu_item_selected(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            if (0..=u16::MAX as NSInteger).contains(&tag) {
                let _ = self.ivars().send(tag as u16);
            }
        }
    }
);

impl MenuTarget {
    fn new(sender: Sender<u16>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(sender);
        unsafe { msg_send![super(this), init] }
    }
}

pub struct NativeMenu {
    pub target: Retained<MenuTarget>,
    pub rx: Receiver<u16>,
}

impl NativeMenu {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let target = MenuTarget::new(tx);
        Self { target, rx }
    }

    pub fn drain(&self) -> Vec<u16> {
        let mut out = Vec::new();
        while let Ok(cmd) = self.rx.try_recv() {
            out.push(cmd);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Appearance / window setup
// ---------------------------------------------------------------------------

/// Forces the whole app (native title bar, menus and alerts) to Aqua/light.
pub fn force_light_appearance() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    if let Some(aqua) = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameAqua) } {
        app.setAppearance(Some(&aqua));
    }
}

/// Sets the multi-resolution PowerTask icon as the Dock / application icon.
///
/// A bundled `PowerTask.app` already picks up `Contents/Resources/PowerTask.icns`
/// through `CFBundleIconFile`; installing the same embedded `.icns` at runtime
/// also gives dev builds (`cargo run`, raw binaries, `cargo test` harnesses)
/// the real high-resolution Dock icon instead of the generic executable icon.
pub fn install_app_icon() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let data = NSData::with_bytes(crate::assets::APP_ICON_ICNS);
    // NSImage decodes every representation in the .icns (16..1024 px), so the
    // Dock can pick the exact bitmap it needs on Retina and non-Retina displays.
    if let Some(image) = NSImage::initWithData(mtm.alloc(), &data) {
        // Safety: called on the main thread (MainThreadMarker) as AppKit requires.
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

/// Half of the user's configured double-click interval, matching TinyTask's
/// `GetDoubleClickTime() / 2` pause after a pass that replayed a left click.
pub fn double_click_cooldown() -> std::time::Duration {
    let secs = NSEvent::doubleClickInterval();
    let ms = if secs.is_finite() && secs > 0.0 {
        (secs * 1000.0 / 2.0).round() as u64
    } else {
        250
    };
    std::time::Duration::from_millis(ms.clamp(50, 2000))
}

/// Removes the hairline under the native title bar and blends the light title
/// bar into the white app background.
pub fn configure_main_window() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let windows = app.windows();
    for window in windows.iter() {
        window.setTitlebarAppearsTransparent(true);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        window.setBackgroundColor(Some(&NSColor::whiteColor()));
    }
}

pub fn app_is_active() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    NSApplication::sharedApplication(mtm).isActive()
}

// ---------------------------------------------------------------------------
// Non-blocking NSAlert sheets
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum AlertResponse {
    /// Zero-based index of the clicked button.
    Button(usize),
    /// Sheet dismissed without a button (Esc / window closed).
    Dismissed,
    /// Input alert: `Some(text)` when OK was pressed, `None` on cancel/Esc.
    Input(Option<String>),
}

pub struct AlertHandle {
    rx: Receiver<AlertResponse>,
}

impl AlertHandle {
    pub fn poll(&self) -> Option<AlertResponse> {
        self.rx.try_recv().ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertTone {
    Info,
    Warning,
    Error,
    Input,
}

fn present_parent_window(mtm: MainThreadMarker) -> Option<Retained<objc2_app_kit::NSWindow>> {
    let app = NSApplication::sharedApplication(mtm);
    if let Some(w) = app.keyWindow().or_else(|| app.mainWindow()) {
        return Some(w);
    }
    // Sheets must hang off the real PowerTask window, never off an invisible
    // helper/IME window that AppKit happens to list first.
    let windows = app.windows();
    for w in windows.iter() {
        if w.isVisible() && w.canBecomeMainWindow() {
            return Some(w);
        }
    }
    windows.firstObject()
}

/// Presents a native NSAlert as a window sheet and returns immediately.
/// Poll the returned handle from the app loop.
pub fn start_alert_sheet(
    title: &str,
    body: &str,
    tone: AlertTone,
    buttons: &[&str],
    input_initial: Option<&str>,
) -> AlertHandle {
    let (tx, rx) = channel();
    let handle = AlertHandle { rx };
    let Some(mtm) = MainThreadMarker::new() else {
        let _ = tx.send(AlertResponse::Dismissed);
        return handle;
    };
    let Some(parent) = present_parent_window(mtm) else {
        let _ = tx.send(AlertResponse::Dismissed);
        return handle;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.activate();

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(body));
    let style = match tone {
        AlertTone::Error => NSAlertStyle::Critical,
        AlertTone::Warning => NSAlertStyle::Warning,
        AlertTone::Info | AlertTone::Input => NSAlertStyle::Informational,
    };
    alert.setAlertStyle(style);
    let labels: Vec<String> = if buttons.is_empty() {
        vec!["OK".to_string()]
    } else {
        buttons.iter().map(|s| s.to_string()).collect()
    };
    for label in &labels {
        alert.addButtonWithTitle(&NSString::from_str(label));
    }

    let mut input_field: Option<Retained<NSTextField>> = None;
    if let Some(initial) = input_initial {
        let field = NSTextField::initWithFrame(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 24.0)),
        );
        field.setStringValue(&NSString::from_str(initial));
        alert.setAccessoryView(Some(&field));
        alert.window().setInitialFirstResponder(Some(&field));
        unsafe { field.selectText(None) };
        input_field = Some(field);
    }

    let alert_keep = alert.clone();
    let is_input = input_field.is_some();
    let block = RcBlock::new(move |response: NSModalResponse| {
        let _ = &alert_keep; // keep the alert alive until the sheet finishes
        let result = if is_input {
            if response == NSAlertFirstButtonReturn {
                AlertResponse::Input(
                    input_field
                        .as_ref()
                        .map(|f| f.stringValue().to_string()),
                )
            } else {
                AlertResponse::Input(None)
            }
        } else if response == NSAlertFirstButtonReturn {
            AlertResponse::Button(0)
        } else if response == NSAlertSecondButtonReturn {
            AlertResponse::Button(1)
        } else {
            AlertResponse::Dismissed
        };
        let _ = tx.send(result);
    });
    alert.beginSheetModalForWindow_completionHandler(&parent, Some(&block));
    handle
}

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct MacMenuState {
    pub speed: i32,
    pub speed_custom: i32,
    pub continuous: bool,
    pub loops: u32,
    pub record_key: u8,
    pub play_key: u8,
    pub topmost: bool,
    pub show_labels: bool,
    pub mode: u8, // 0 idle, 1 recording, 2 playing
}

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
const CMD_REC_KEY_BASE: u16 = 0x800f;
const CMD_PLAY_KEY_BASE: u16 = 0x8013;
const CMD_TOPMOST: u16 = 0x8017;
const CMD_SHOW_LABELS: u16 = 0x8018;
const CMD_SET_CUSTOM_SPEED: u16 = 0x8019;
const CMD_EXPORT_MAC: u16 = 0x801c;

pub const CMD_QUIT: u16 = 0x9000;
pub const CMD_CLOSE_WINDOW: u16 = 0x9004;
pub const CMD_MINIMIZE: u16 = 0x9005;

fn make_item(
    mtm: MainThreadMarker,
    target: &MenuTarget,
    title: &str,
    cmd: u16,
    checked: bool,
    enabled: bool,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            Some(sel!(menuItemSelected:)),
            &NSString::from_str(""),
        )
    };
    unsafe { item.setTarget(Some(target.as_ref())) };
    item.setTag(cmd as NSInteger);
    item.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
    item.setEnabled(enabled);
    item
}

fn make_key_item(
    mtm: MainThreadMarker,
    target: &MenuTarget,
    title: &str,
    cmd: u16,
    key: &str,
    modifiers: NSEventModifierFlags,
    checked: bool,
) -> Retained<NSMenuItem> {
    let item = make_item(mtm, target, title, cmd, checked, true);
    item.setKeyEquivalent(&NSString::from_str(key));
    item.setKeyEquivalentModifierMask(modifiers);
    item
}

fn add_item(menu: &NSMenu, target: &MenuTarget, mtm: MainThreadMarker, title: &str, cmd: u16, checked: bool) {
    let item = make_item(mtm, target, title, cmd, checked, true);
    menu.addItem(&item);
}

fn add_submenu(
    parent: &NSMenu,
    mtm: MainThreadMarker,
    title: &str,
) -> Retained<NSMenu> {
    let sub = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str(title));
    sub.setAutoenablesItems(false);
    let parent_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            None,
            &NSString::from_str(""),
        )
    };
    parent_item.setSubmenu(Some(&sub));
    parent.addItem(&parent_item);
    sub
}

fn add_separator(menu: &NSMenu, mtm: MainThreadMarker) {
    menu.addItem(&NSMenuItem::separatorItem(mtm));
}

fn add_system_item(
    menu: &NSMenu,
    mtm: MainThreadMarker,
    title: &str,
    action: objc2::runtime::Sel,
    key: &str,
    modifiers: NSEventModifierFlags,
) {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    item.setKeyEquivalentModifierMask(modifiers);
    menu.addItem(&item);
}

fn add_speed_items(menu: &NSMenu, target: &MenuTarget, mtm: MainThreadMarker, s: &MacMenuState) {
    add_item(menu, target, mtm, "Play Speed:  \u{00bd}\u{00d7}", CMD_SPEED_HALF, s.speed == 1);
    add_item(menu, target, mtm, "Play Speed:  1\u{00d7}", CMD_SPEED_ONE, s.speed == 0);
    add_item(menu, target, mtm, "Play Speed:  2\u{00d7}", CMD_SPEED_TWO, s.speed == 2);
    add_item(menu, target, mtm, "Play Speed:  100\u{00d7}", CMD_SPEED_HUNDRED, s.speed == 100);
    let std = matches!(s.speed, 0 | 1 | 2 | 100);
    add_item(
        menu,
        target,
        mtm,
        &format!("Play Custom Speed:  {}\u{00d7}", s.speed_custom),
        CMD_SPEED_CUSTOM,
        !std,
    );
    add_item(menu, target, mtm, "Set Custom Speed\u{2026}", CMD_SET_CUSTOM_SPEED, false);
}

fn add_hotkey_menu(
    parent: &NSMenu,
    target: &MenuTarget,
    mtm: MainThreadMarker,
    is_playback: bool,
    code: u8,
) {
    let title = if is_playback { "Playback Hotkey" } else { "Recording Hotkey" };
    let base = if is_playback { CMD_PLAY_KEY_BASE } else { CMD_REC_KEY_BASE };
    let letter = if is_playback { "P" } else { "R" };
    let sub = add_submenu(parent, mtm, title);
    add_item(
        &sub,
        target,
        mtm,
        &format!("Control + Shift + Option + {letter}"),
        base,
        code == 0,
    );
    add_item(&sub, target, mtm, "F13 (Print Screen)", base + 1, code == 1);
    add_item(&sub, target, mtm, "F8", base + 2, code == 8);
    add_item(&sub, target, mtm, "F12", base + 3, code == 12);
    if is_playback {
        add_separator(&sub, mtm);
        let hint = make_item(
            mtm,
            target,
            "\u{2022} Press Esc or F14/F15 to stop playback",
            0,
            false,
            false,
        );
        sub.addItem(&hint);
    }
}

fn build_preferences_menu(mtm: MainThreadMarker, target: &MenuTarget, s: &MacMenuState) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("Settings"));
    menu.setAutoenablesItems(false);

    add_speed_items(&menu, target, mtm, s);
    add_separator(&menu, mtm);
    add_item(&menu, target, mtm, "Continuous Playback", CMD_CONTINUOUS, s.continuous);
    add_item(
        &menu,
        target,
        mtm,
        &format!("Set Playback Loops\u{2026}  ({})", s.loops.max(1)),
        CMD_LOOPS,
        false,
    );
    add_separator(&menu, mtm);
    add_hotkey_menu(&menu, target, mtm, false, s.record_key);
    add_hotkey_menu(&menu, target, mtm, true, s.play_key);
    add_separator(&menu, mtm);
    add_item(&menu, target, mtm, "Always on Top", CMD_TOPMOST, s.topmost);
    add_item(&menu, target, mtm, "Show Button Labels", CMD_SHOW_LABELS, s.show_labels);
    add_separator(&menu, mtm);
    add_item(&menu, target, mtm, "Original TinyTask Website", CMD_WEBSITE, false);
    add_item(&menu, target, mtm, "About PowerTask 1.77", CMD_ABOUT, false);
    menu
}

fn build_application_menu_into(main: &NSMenu, mtm: MainThreadMarker, target: &MenuTarget) {
    let app_menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("PowerTask"));
    app_menu.setAutoenablesItems(false);
    add_item(&app_menu, target, mtm, "About PowerTask", CMD_ABOUT, false);
    add_separator(&app_menu, mtm);
    let prefs = make_key_item(
        mtm,
        target,
        "Settings\u{2026}",
        CMD_SETTINGS,
        ",",
        NSEventModifierFlags::Command,
        false,
    );
    app_menu.addItem(&prefs);
    add_separator(&app_menu, mtm);
    add_system_item(
        &app_menu,
        mtm,
        "Hide PowerTask",
        sel!(hide:),
        "h",
        NSEventModifierFlags::Command,
    );
    add_system_item(
        &app_menu,
        mtm,
        "Hide Others",
        sel!(hideOtherApplications:),
        "h",
        NSEventModifierFlags::Command | NSEventModifierFlags::Option,
    );
    add_system_item(
        &app_menu,
        mtm,
        "Show All",
        sel!(unhideAllApplications:),
        "",
        NSEventModifierFlags::empty(),
    );
    add_separator(&app_menu, mtm);
    let quit = make_key_item(
        mtm,
        target,
        "Quit PowerTask",
        CMD_QUIT,
        "q",
        NSEventModifierFlags::Command,
        false,
    );
    app_menu.addItem(&quit);
    let root = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str("PowerTask"),
            None,
            &NSString::from_str(""),
        )
    };
    root.setSubmenu(Some(&app_menu));
    main.addItem(&root);
}

/// Installs the native macOS menu bar. Call on the main thread.
pub fn install_main_menu(target: &MenuTarget, s: &MacMenuState) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let main = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("MainMenu"));
    main.setAutoenablesItems(false);
    build_application_menu_into(&main, mtm, target);

    // Edit: standard responder-chain actions. Without these, Cmd+C / Cmd+V /
    // Cmd+A do nothing in the text field of the loop/speed prompts.
    let edit = add_submenu(&main, mtm, "Edit");
    add_system_item(&edit, mtm, "Undo", sel!(undo:), "z", NSEventModifierFlags::Command);
    add_system_item(
        &edit,
        mtm,
        "Redo",
        sel!(redo:),
        "z",
        NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
    );
    add_separator(&edit, mtm);
    add_system_item(&edit, mtm, "Cut", sel!(cut:), "x", NSEventModifierFlags::Command);
    add_system_item(&edit, mtm, "Copy", sel!(copy:), "c", NSEventModifierFlags::Command);
    add_system_item(&edit, mtm, "Paste", sel!(paste:), "v", NSEventModifierFlags::Command);
    add_system_item(&edit, mtm, "Delete", sel!(delete:), "", NSEventModifierFlags::empty());
    add_system_item(&edit, mtm, "Select All", sel!(selectAll:), "a", NSEventModifierFlags::Command);

    // File
    let file = add_submenu(&main, mtm, "File");
    file.addItem(&make_key_item(
        mtm,
        target,
        "Open\u{2026}",
        CMD_OPEN,
        "o",
        NSEventModifierFlags::Command,
        false,
    ));
    file.addItem(&make_key_item(
        mtm,
        target,
        "Save",
        CMD_SAVE,
        "s",
        NSEventModifierFlags::Command,
        false,
    ));
    add_separator(&file, mtm);
    file.addItem(&make_key_item(
        mtm,
        target,
        "Export TinyTask Program (.exe)\u{2026}",
        CMD_EXPORT_EXE,
        "e",
        NSEventModifierFlags::Command,
        false,
    ));
    file.addItem(&make_key_item(
        mtm,
        target,
        "Export as Mac App\u{2026}",
        CMD_EXPORT_MAC,
        "e",
        NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
        false,
    ));
    add_separator(&file, mtm);
    file.addItem(&make_key_item(
        mtm,
        target,
        "Close Window",
        CMD_CLOSE_WINDOW,
        "w",
        NSEventModifierFlags::Command,
        false,
    ));

    // Macro
    let macro_menu = add_submenu(&main, mtm, "Macro");
    let rec_label = if s.mode == 1 { "Stop Recording" } else { "Start Recording" };
    let play_label = if s.mode == 2 { "Stop Playback" } else { "Start Playback" };
    add_item(&macro_menu, target, mtm, rec_label, CMD_REC, false);
    add_item(&macro_menu, target, mtm, play_label, CMD_PLAY, false);
    add_separator(&macro_menu, mtm);
    let speed_sub = add_submenu(&macro_menu, mtm, "Playback Speed");
    add_speed_items(&speed_sub, target, mtm, s);
    add_item(&macro_menu, target, mtm, "Continuous Playback", CMD_CONTINUOUS, s.continuous);
    add_item(
        &macro_menu,
        target,
        mtm,
        &format!("Set Playback Loops\u{2026}  ({})", s.loops.max(1)),
        CMD_LOOPS,
        false,
    );
    add_separator(&macro_menu, mtm);
    add_item(&macro_menu, target, mtm, "Always on Top", CMD_TOPMOST, s.topmost);
    add_item(&macro_menu, target, mtm, "Show Button Labels", CMD_SHOW_LABELS, s.show_labels);

    // Window
    let window = add_submenu(&main, mtm, "Window");
    window.addItem(&make_key_item(
        mtm,
        target,
        "Minimize",
        CMD_MINIMIZE,
        "m",
        NSEventModifierFlags::Command,
        false,
    ));
    add_system_item(&window, mtm, "Zoom", sel!(performZoom:), "", NSEventModifierFlags::empty());
    add_separator(&window, mtm);
    add_system_item(
        &window,
        mtm,
        "Bring All to Front",
        sel!(arrangeInFront:),
        "",
        NSEventModifierFlags::empty(),
    );

    // Help
    let help = add_submenu(&main, mtm, "Help");
    add_item(&help, target, mtm, "Original TinyTask Website", CMD_WEBSITE, false);
    add_item(&help, target, mtm, "About PowerTask 1.77", CMD_ABOUT, false);

    app.setMainMenu(Some(&main));
}

// ---------------------------------------------------------------------------
// "Open With" / drag-onto-Dock recordings (Apple Event kAEOpenDocuments)
// ---------------------------------------------------------------------------
//
// winit installs its own NSApplicationDelegate and never forwards
// `application:openFiles:`, so Finder-opened documents would otherwise be
// ignored. AppKit turns kAEOpenDocuments Apple Events into
// `application:openFiles:` calls on the delegate, so PowerTask adds that one
// method to winit's delegate class at runtime and queues the file paths for
// the egui loop to load. `setDelegate:` is swizzled early (before `run_native`)
// so the method is present even for documents opened during launch.

static OPENED_FILES: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// `- (void)application:(NSApplication *)sender openFiles:(NSArray<NSString *> *)filenames`
///
/// Added to winit's existing application delegate class at runtime. AppKit's
/// kAEOpenDocuments handling calls this for files opened from Finder ("Open
/// With", dragged onto the Dock icon, `open -a PowerTask file.rec`).
extern "C" fn application_open_files(
    _this: &NSObject,
    _cmd: Sel,
    _sender: *mut NSObject,
    files: *mut NSObject,
) {
    let debug = std::env::var_os("POWERTASK_DEBUG").is_some();
    if files.is_null() {
        return;
    }
    // Safety: AppKit passes an NSArray of NSString paths for openFiles:.
    unsafe {
        let count: usize = msg_send![files, count];
        if debug {
            eprintln!("powertask: openFiles received {count} file(s)");
        }
        for index in 0..count {
            let path: *mut NSString = msg_send![files, objectAtIndex: index];
            if path.is_null() {
                continue;
            }
            let path = PathBuf::from((*path).to_string());
            if debug {
                eprintln!("powertask: openFiles -> {}", path.display());
            }
            if let Ok(mut queue) = OPENED_FILES.lock() {
                queue.push(path);
            }
        }
    }
}

/// Adds `application:openFiles:` to a delegate's class (once). Returns true
/// when that delegate class handles openFiles:.
unsafe fn hook_delegate_class(delegate: *mut NSObject) -> bool {
    if delegate.is_null() {
        return false;
    }
    // Safety: class_addMethod is only called when the method is missing, so an
    // existing (winit or custom) implementation is never replaced.
    unsafe {
        let cls = (*delegate).class();
        let sel = sel!(application:openFiles:);
        if cls.instance_method(sel).is_some() {
            return true;
        }
        let types = c"v@:@";
        let imp: Imp = std::mem::transmute::<*const (), Imp>(application_open_files as *const ());
        ffi::class_addMethod(
            cls as *const AnyClass as *mut AnyClass,
            sel,
            imp,
            types.as_ptr(),
        )
        .as_bool()
    }
}

static ORIGINAL_SET_DELEGATE: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();

/// Replacement for `-[NSApplication setDelegate:]` that decorates the incoming
/// delegate class before forwarding to the original implementation.
extern "C" fn hooked_set_delegate(this: &NSObject, cmd: Sel, delegate: *mut NSObject) {
    // Safety: same ABI as -[NSApplication setDelegate:].
    unsafe {
        let _ = hook_delegate_class(delegate);
        if let Some(original) = ORIGINAL_SET_DELEGATE.get() {
            let original: unsafe extern "C-unwind" fn(&NSObject, Sel, *mut NSObject) =
                std::mem::transmute(*original);
            original(this, cmd, delegate);
        }
    }
}

/// Installs the open-documents hook on winit's application delegate. Must run
/// on the main thread once the NSApplication delegate exists (i.e. from the
/// eframe app creator, not before `run_native`).
pub fn install_open_documents_handler() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(mtm);
    // Safety: querying the current delegate and adding one missing method.
    let ok = unsafe {
        let delegate: *mut NSObject = msg_send![&*app, delegate];
        hook_delegate_class(delegate)
    };
    if std::env::var_os("POWERTASK_DEBUG").is_some() {
        eprintln!("powertask: application:openFiles: hook installed={ok}");
    }
    ok
}

/// Called once at startup before `run_native`. winit replaces the
/// NSApplication delegate inside `EventLoop::new`, which happens before the
/// eframe app creator runs; a file opened at launch (Finder double-click) is
/// delivered during `finishLaunching`, so the delegate class must already
/// handle `application:openFiles:` at that moment. Swizzling `setDelegate:`
/// lets us decorate winit's delegate the instant winit installs it.
pub fn install_open_documents_hook_early() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(mtm);
    let mut ok = false;
    // Safety: standard Objective-C runtime method swizzle; the original
    // implementation is kept and always forwarded to.
    unsafe {
        let delegate: *mut NSObject = msg_send![&*app, delegate];
        if !delegate.is_null() {
            ok = hook_delegate_class(delegate);
        }
        if ORIGINAL_SET_DELEGATE.get().is_none() {
            let method = ffi::class_getInstanceMethod(
                NSApplication::class() as *const AnyClass,
                sel!(setDelegate:),
            );
            if !method.is_null() {
                let imp: Imp =
                    std::mem::transmute::<*const (), Imp>(hooked_set_delegate as *const ());
                if let Some(original) = ffi::method_setImplementation(method, imp) {
                    let _ = ORIGINAL_SET_DELEGATE.set(original);
                }
            }
        }
    }
    if std::env::var_os("POWERTASK_DEBUG").is_some() {
        eprintln!(
            "powertask: early open-documents hook ready={} delegate_hooked={ok}",
            ORIGINAL_SET_DELEGATE.get().is_some()
        );
    }
    ORIGINAL_SET_DELEGATE.get().is_some()
}

/// Drains recording paths delivered by Finder since the last call.
pub fn take_opened_files() -> Vec<std::path::PathBuf> {
    OPENED_FILES
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

struct PopupContext {
    target: Retained<MenuTarget>,
    state: MacMenuState,
    pos: Option<(f64, f64)>,
    screen_h: f64,
}

fn show_popup_now(ctx: PopupContext) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let menu = build_preferences_menu(mtm, &ctx.target, &ctx.state);
    // Quartz/egui coordinates are top-left based; Cocoa screen coordinates use
    // a bottom-left origin on the main display.
    let (x, y_top) = ctx.pos.unwrap_or_else(|| crate::input::cursor_position());
    let point = NSPoint::new(x, ctx.screen_h - y_top);
    let _ = menu.popUpMenuPositioningItem_atLocation_inView(None, point, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opened_file_queue_drains_in_order() {
        let _ = take_opened_files();
        OPENED_FILES.lock().unwrap().push(PathBuf::from("/tmp/one.rec"));
        OPENED_FILES.lock().unwrap().push(PathBuf::from("/tmp/two.rec"));
        assert_eq!(
            take_opened_files(),
            vec![PathBuf::from("/tmp/one.rec"), PathBuf::from("/tmp/two.rec")]
        );
        assert!(take_opened_files().is_empty());
    }
}

/// Schedules the native Settings menu to open on the main queue after the
/// current egui frame has returned. Selection commands arrive through `target`.
pub fn schedule_preferences_popup(
    target: Retained<MenuTarget>,
    state: MacMenuState,
    pos: Option<(f64, f64)>,
    screen_h: f64,
) {
    struct SendContext(PopupContext);
    // Safety: the closure is dispatched exclusively onto the main queue.
    unsafe impl Send for SendContext {}

    let ctx = SendContext(PopupContext {
        target,
        state,
        pos,
        screen_h,
    });
    DispatchQueue::main().exec_async(move || show_popup_now(ctx.0));
}
