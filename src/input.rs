//! macOS global input capture and synthesis via Quartz Event Services.
//!
//! TinyTask on Windows polls `GetAsyncKeyState`/`GetCursorPos` every 10 ms for
//! recording, and replays with `keybd_event`/`mouse_event`. We use the direct
//! Quartz equivalents: `CGEventSourceKeyState`/`CGEventSourceButtonState` and
//! `CGEventCreate*Event` + `CGEventPost` at the HID tap.

#![allow(non_upper_case_globals)]

use std::ffi::c_void;

use crate::model::{
    Event, HotkeyChoice, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

type CGEventSourceRef = *mut c_void;
type CGEventRef = *mut c_void;
type CFTypeRef = *const c_void;
type CGDirectDisplayID = u32;
type CGKeyCode = u16;
type CGEventFlags = u64;
type CGMouseButton = u32;
type CGEventType = u32;
type CGEventTapLocation = u32;
type CGEventSourceStateID = i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CGRect {
    pub origin: CGPointPub,
    pub size: CGSizePub,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CGPointPub {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CGSizePub {
    pub width: f64,
    pub height: f64,
}

const kCGEventSourceStateCombinedSessionState: CGEventSourceStateID = 0;
const kCGHIDEventTap: CGEventTapLocation = 0;

const kCGEventLeftMouseDown: CGEventType = 1;
const kCGEventLeftMouseUp: CGEventType = 2;
const kCGEventRightMouseDown: CGEventType = 3;
const kCGEventRightMouseUp: CGEventType = 4;
const kCGEventMouseMoved: CGEventType = 5;
const kCGEventLeftMouseDragged: CGEventType = 6;
const kCGEventRightMouseDragged: CGEventType = 7;

const kCGMouseButtonLeft: CGMouseButton = 0;
const kCGMouseButtonRight: CGMouseButton = 1;
const kCGMouseButtonCenter: CGMouseButton = 2;

const kCGEventFlagMaskShift: CGEventFlags = 0x0002_0000;
const kCGEventFlagMaskControl: CGEventFlags = 0x0004_0000;
const kCGEventFlagMaskAlternate: CGEventFlags = 0x0008_0000;
const kCGEventFlagMaskCommand: CGEventFlags = 0x0010_0000;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceCreate(state: CGEventSourceStateID) -> CGEventSourceRef;
    fn CGEventSourceKeyState(state: CGEventSourceStateID, key: CGKeyCode) -> bool;
    fn CGEventSourceButtonState(state: CGEventSourceStateID, button: CGMouseButton) -> bool;
    fn CGEventCreate(source: CGEventSourceRef) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: CGKeyCode,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventCreateMouseEvent(
        source: CGEventSourceRef,
        mouse_type: CGEventType,
        mouse_cursor_position: CGPoint,
        mouse_button: CGMouseButton,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
    fn CGEventPost(tap: CGEventTapLocation, event: CGEventRef);
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
    fn CGWarpMouseCursorPosition(new_cursor_position: CGPoint) -> i32;
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl DisplayBounds {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

pub fn active_displays() -> Vec<DisplayBounds> {
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    let mut out = Vec::new();
    unsafe {
        let err = CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count);
        if err == 0 {
            for &id in ids.iter().take(count as usize) {
                let r = CGDisplayBounds(id);
                out.push(DisplayBounds {
                    x: r.origin.x,
                    y: r.origin.y,
                    width: r.size.width,
                    height: r.size.height,
                });
            }
        }
        if out.is_empty() {
            let r = CGDisplayBounds(CGMainDisplayID());
            out.push(DisplayBounds {
                x: r.origin.x,
                y: r.origin.y,
                width: r.size.width,
                height: r.size.height,
            });
        }
    }
    out
}

pub fn main_display_bounds() -> DisplayBounds {
    unsafe {
        let r = CGDisplayBounds(CGMainDisplayID());
        DisplayBounds {
            x: r.origin.x,
            y: r.origin.y,
            width: r.size.width,
            height: r.size.height,
        }
    }
}

pub fn cursor_position() -> (f64, f64) {
    unsafe {
        let ev = CGEventCreate(std::ptr::null_mut());
        if ev.is_null() {
            return (0.0, 0.0);
        }
        let p = CGEventGetLocation(ev);
        CFRelease(ev as CFTypeRef);
        (p.x, p.y)
    }
}

pub fn key_down(mac_keycode: u16) -> bool {
    unsafe { CGEventSourceKeyState(kCGEventSourceStateCombinedSessionState, mac_keycode) }
}

pub fn left_button_down() -> bool {
    unsafe {
        CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState, kCGMouseButtonLeft)
    }
}

pub fn right_button_down() -> bool {
    unsafe {
        CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState, kCGMouseButtonRight)
    }
}

pub fn middle_button_down() -> bool {
    unsafe {
        CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState, kCGMouseButtonCenter)
    }
}

pub fn post_access() -> bool {
    unsafe { CGPreflightPostEventAccess() }
}

pub fn listen_access() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

/// Requests the two macOS privacy grants TinyTask needs: Accessibility (to post
/// synthetic input) and Input Monitoring (to read global key state).
/// Returns `(post_access, listen_access)` after attempting the requests.
pub fn request_permissions(prompt: bool) -> (bool, bool) {
    let mut post = post_access();
    let mut listen = listen_access();
    if prompt {
        if !post {
            post = unsafe { CGRequestPostEventAccess() };
        }
        if !listen {
            listen = unsafe { CGRequestListenEventAccess() };
        }
    }
    post = post || post_access();
    listen = listen || listen_access();
    (post, listen)
}

/// Mac virtual key code -> Windows virtual-key code, for `.rec` compatibility.
/// Values follow the US layout, matching what TinyTask records from Windows
/// virtual keys. Retained as the canonical table for the reverse lookup and
/// checked for completeness by unit tests.
#[allow(dead_code)]
pub const MAC_TO_VK: &[(u16, u16)] = &[
    (0x00, 0x41), // A
    (0x01, 0x53), // S
    (0x02, 0x44), // D
    (0x03, 0x46), // F
    (0x04, 0x48), // H
    (0x05, 0x47), // G
    (0x06, 0x5A), // Z
    (0x07, 0x58), // X
    (0x08, 0x43), // C
    (0x09, 0x56), // V
    (0x0A, 0xE2), // ISO section
    (0x0B, 0x42), // B
    (0x0C, 0x51), // Q
    (0x0D, 0x57), // W
    (0x0E, 0x45), // E
    (0x0F, 0x52), // R
    (0x10, 0x59), // Y
    (0x11, 0x54), // T
    (0x12, 0x31), // 1
    (0x13, 0x32), // 2
    (0x14, 0x33), // 3
    (0x15, 0x34), // 4
    (0x16, 0x36), // 6
    (0x17, 0x35), // 5
    (0x18, 0xBB), // =
    (0x19, 0x39), // 9
    (0x1A, 0x37), // 7
    (0x1B, 0xBD), // -
    (0x1C, 0x38), // 8
    (0x1D, 0x30), // 0
    (0x1E, 0xDD), // ]
    (0x1F, 0x4F), // O
    (0x20, 0x55), // U
    (0x21, 0xDB), // [
    (0x22, 0x49), // I
    (0x23, 0x50), // P
    (0x24, 0x0D), // Return
    (0x25, 0x4C), // L
    (0x26, 0x4A), // J
    (0x27, 0xDE), // '
    (0x28, 0x4B), // K
    (0x29, 0xBA), // ;
    (0x2A, 0xDC), // backslash
    (0x2B, 0xBC), // ,
    (0x2C, 0xBF), // /
    (0x2D, 0x4E), // N
    (0x2E, 0x4D), // M
    (0x2F, 0xBE), // .
    (0x30, 0x09), // Tab
    (0x31, 0x20), // Space
    (0x32, 0xC0), // `
    (0x33, 0x08), // Delete (backspace)
    (0x35, 0x1B), // Escape
    (0x36, 0x5C), // Right Command
    (0x37, 0x5B), // Left Command
    (0x38, 0x10), // Left Shift
    (0x39, 0x14), // Caps Lock
    (0x3A, 0x12), // Left Option
    (0x3B, 0x11), // Left Control
    (0x3C, 0x10), // Right Shift
    (0x3D, 0x12), // Right Option
    (0x3E, 0x11), // Right Control
    (0x40, 0x80), // F17
    (0x41, 0x6E), // Keypad .
    (0x43, 0x6A), // Keypad *
    (0x45, 0x6B), // Keypad +
    (0x47, 0x90), // Keypad Clear / Num Lock
    (0x48, 0xAF), // Volume Up
    (0x49, 0xAE), // Volume Down
    (0x4A, 0xAD), // Mute
    (0x4B, 0x6F), // Keypad /
    (0x4C, 0x0D), // Keypad Enter
    (0x4E, 0x6D), // Keypad -
    (0x4F, 0x81), // F18
    (0x50, 0x82), // F19
    (0x51, 0x92), // Keypad =
    (0x52, 0x60), // Keypad 0
    (0x53, 0x61), // Keypad 1
    (0x54, 0x62), // Keypad 2
    (0x55, 0x63), // Keypad 3
    (0x56, 0x64), // Keypad 4
    (0x57, 0x65), // Keypad 5
    (0x58, 0x66), // Keypad 6
    (0x59, 0x67), // Keypad 7
    (0x5A, 0x83), // F20
    (0x5B, 0x68), // Keypad 8
    (0x5C, 0x69), // Keypad 9
    (0x60, 0x74), // F5
    (0x61, 0x75), // F6
    (0x62, 0x76), // F7
    (0x63, 0x72), // F3
    (0x64, 0x77), // F8
    (0x65, 0x78), // F9
    (0x67, 0x7A), // F11
    (0x69, 0x7C), // F13 (Print Screen on PC keyboards)
    (0x6A, 0x7F), // F16
    (0x6B, 0x7D), // F14 (Scroll Lock on PC keyboards)
    (0x6D, 0x79), // F10
    (0x6F, 0x7B), // F12
    (0x71, 0x7E), // F15 (Pause on PC keyboards)
    (0x72, 0x2D), // Help / Insert
    (0x73, 0x24), // Home
    (0x74, 0x21), // Page Up
    (0x75, 0x2E), // Forward Delete
    (0x76, 0x73), // F4
    (0x77, 0x23), // End
    (0x78, 0x71), // F2
    (0x79, 0x22), // Page Down
    (0x7A, 0x70), // F1
    (0x7B, 0x25), // Left
    (0x7C, 0x27), // Right
    (0x7D, 0x28), // Down
    (0x7E, 0x26), // Up
];

#[allow(dead_code)]
pub fn mac_to_vk(mac_keycode: u16) -> Option<u16> {
    MAC_TO_VK
        .iter()
        .find(|(mac, _)| *mac == mac_keycode)
        .map(|(_, vk)| *vk)
}

pub fn vk_to_mac(vk: u16) -> Option<u16> {
    Some(match vk {
        0x08 => 0x33,
        0x09 => 0x30,
        0x0D => 0x24,
        0x10 | 0xA0 => 0x38,
        0xA1 => 0x3C,
        0x11 | 0xA2 => 0x3B,
        0xA3 => 0x3E,
        0x12 | 0xA4 => 0x3A,
        0xA5 => 0x3D,
        0x13 => 0x71, // Pause -> F15/Pause key on Mac keyboards
        0x14 => 0x39,
        0x1B => 0x35,
        0x20 => 0x31,
        0x21 => 0x74,
        0x22 => 0x79,
        0x23 => 0x77,
        0x24 => 0x73,
        0x25 => 0x7B,
        0x26 => 0x7E,
        0x27 => 0x7C,
        0x28 => 0x7D,
        0x2C => 0x69, // Print Screen -> F13 key code
        0x2D => 0x72,
        0x2E => 0x75,
        0x30 => 0x1D,
        0x31 => 0x12,
        0x32 => 0x13,
        0x33 => 0x14,
        0x34 => 0x15,
        0x35 => 0x17,
        0x36 => 0x16,
        0x37 => 0x1A,
        0x38 => 0x1C,
        0x39 => 0x19,
        0x41 => 0x00,
        0x42 => 0x0B,
        0x43 => 0x08,
        0x44 => 0x02,
        0x45 => 0x0E,
        0x46 => 0x03,
        0x47 => 0x05,
        0x48 => 0x04,
        0x49 => 0x22,
        0x4A => 0x26,
        0x4B => 0x28,
        0x4C => 0x25,
        0x4D => 0x2E,
        0x4E => 0x2D,
        0x4F => 0x1F,
        0x50 => 0x23,
        0x51 => 0x0C,
        0x52 => 0x0F,
        0x53 => 0x01,
        0x54 => 0x11,
        0x55 => 0x20,
        0x56 => 0x09,
        0x57 => 0x0D,
        0x58 => 0x07,
        0x59 => 0x10,
        0x5A => 0x06,
        0x5B => 0x37,
        0x5C => 0x36,
        0x60 => 0x52,
        0x61 => 0x53,
        0x62 => 0x54,
        0x63 => 0x55,
        0x64 => 0x56,
        0x65 => 0x57,
        0x66 => 0x58,
        0x67 => 0x59,
        0x68 => 0x5B,
        0x69 => 0x5C,
        0x6A => 0x43,
        0x6B => 0x45,
        0x6D => 0x4E,
        0x6E => 0x41,
        0x6F => 0x4B,
        0x70 => 0x7A,
        0x71 => 0x78,
        0x72 => 0x63,
        0x73 => 0x76,
        0x74 => 0x60,
        0x75 => 0x61,
        0x76 => 0x62,
        0x77 => 0x64,
        0x78 => 0x65,
        0x79 => 0x6D,
        0x7A => 0x67,
        0x7B => 0x6F,
        0x7C => 0x69,
        0x7D => 0x6B,
        0x7E => 0x71,
        0x7F => 0x6A,
        0x80 => 0x40,
        0x81 => 0x4F,
        0x82 => 0x50,
        0x83 => 0x5A,
        0x90 => 0x47,
        0x91 => 0x6B, // Scroll Lock -> F14 key code
        0x92 => 0x51,
        0xAD => 0x4A,
        0xAE => 0x49,
        0xAF => 0x48,
        0xBA => 0x29,
        0xBB => 0x18,
        0xBC => 0x2B,
        0xBD => 0x1B,
        0xBE => 0x2F,
        0xBF => 0x2C,
        0xC0 => 0x32,
        0xDB => 0x21,
        0xDC => 0x2A,
        0xDD => 0x1E,
        0xDE => 0x27,
        0xE2 => 0x0A,
        _ => return None,
    })
}

/// Windows PS/2 Set-1 scan code for a virtual key, matching `MapVirtualKeyA(vk, 0)`
/// on a US layout. TinyTask 1.77 encodes key events on disk as
/// `wparam = (scan << 8) | vk` and `lparam = scan`; `0` means no scan code.
pub fn vk_scan_code(vk: u16) -> u8 {
    match vk {
        0x08 => 0x0E,
        0x09 => 0x0F,
        0x0D => 0x1C,
        0x10 | 0xA0 => 0x2A,
        0xA1 => 0x36,
        0x11 | 0xA2 | 0xA3 => 0x1D,
        0x12 | 0xA4 | 0xA5 => 0x38,
        0x13 | 0x90 => 0x45,
        0x14 => 0x3A,
        0x1B => 0x01,
        0x20 => 0x39,
        0x21 => 0x49,
        0x22 => 0x51,
        0x23 => 0x4F,
        0x24 => 0x47,
        0x25 => 0x4B,
        0x26 => 0x48,
        0x27 => 0x4D,
        0x28 => 0x50,
        0x2C => 0x37,
        0x2D => 0x52,
        0x2E => 0x53,
        0x30 => 0x0B,
        0x31 => 0x02,
        0x32 => 0x03,
        0x33 => 0x04,
        0x34 => 0x05,
        0x35 => 0x06,
        0x36 => 0x07,
        0x37 => 0x08,
        0x38 => 0x09,
        0x39 => 0x0A,
        0x41 => 0x1E,
        0x42 => 0x30,
        0x43 => 0x2E,
        0x44 => 0x20,
        0x45 => 0x12,
        0x46 => 0x21,
        0x47 => 0x22,
        0x48 => 0x23,
        0x49 => 0x17,
        0x4A => 0x24,
        0x4B => 0x25,
        0x4C => 0x26,
        0x4D => 0x32,
        0x4E => 0x31,
        0x4F => 0x18,
        0x50 => 0x19,
        0x51 => 0x10,
        0x52 => 0x13,
        0x53 => 0x1F,
        0x54 => 0x14,
        0x55 => 0x16,
        0x56 => 0x2F,
        0x57 => 0x11,
        0x58 => 0x2D,
        0x59 => 0x15,
        0x5A => 0x2C,
        0x5B => 0x5B,
        0x5C => 0x5C,
        0x5D => 0x5D,
        0x60 => 0x52,
        0x61 => 0x4F,
        0x62 => 0x50,
        0x63 => 0x51,
        0x64 => 0x4B,
        0x65 => 0x4C,
        0x66 => 0x4D,
        0x67 => 0x47,
        0x68 => 0x48,
        0x69 => 0x49,
        0x6A => 0x37,
        0x6B => 0x4E,
        0x6D => 0x4A,
        0x6E => 0x53,
        0x6F => 0x35,
        0x70 => 0x3B,
        0x71 => 0x3C,
        0x72 => 0x3D,
        0x73 => 0x3E,
        0x74 => 0x3F,
        0x75 => 0x40,
        0x76 => 0x41,
        0x77 => 0x42,
        0x78 => 0x43,
        0x79 => 0x44,
        0x7A => 0x57,
        0x7B => 0x58,
        0x7C => 0x64,
        0x7D => 0x65,
        0x7E => 0x66,
        0x7F => 0x67,
        0x80 => 0x68,
        0x81 => 0x69,
        0x82 => 0x6A,
        0x83 => 0x6B,
        0x84 => 0x6C,
        0x85 => 0x6D,
        0x86 => 0x6E,
        0x87 => 0x76,
        0x91 => 0x46,
        0x92 => 0x59,
        0xAD => 0x20,
        0xAE => 0x2E,
        0xAF => 0x30,
        0xBA => 0x27,
        0xBB => 0x0D,
        0xBC => 0x33,
        0xBD => 0x0C,
        0xBE => 0x34,
        0xBF => 0x35,
        0xC0 => 0x29,
        0xDB => 0x1A,
        0xDC => 0x2B,
        0xDD => 0x1B,
        0xDE => 0x28,
        0xE2 => 0x56,
        _ => 0,
    }
}

/// Encodes a key event the way TinyTask 1.77 stores it in `.rec` files:
/// `wparam = (scan << 8) | vk` and `lparam = scan`.
pub fn key_event_words(vk: u16) -> (u32, u32) {
    let scan = vk_scan_code(vk) as u32;
    ((scan << 8) | (vk as u32 & 0xff), scan)
}

/// Equivalent of `GetAsyncKeyState(vk) & 0x8000` for one Windows virtual key.
pub fn vk_is_down(vk: u16) -> bool {
    match vk {
        0x01 => left_button_down(),
        0x02 => right_button_down(),
        0x04 => middle_button_down(),
        _ => vk_to_mac(vk).is_some_and(key_down),
    }
}

fn any_key_down(codes: &[u16]) -> bool {
    codes.iter().any(|c| key_down(*c))
}

/// The four selectable recording/playback hotkeys.
pub fn hotkey_is_down(choice: Option<HotkeyChoice>, is_playback: bool) -> bool {
    match choice {
        Some(HotkeyChoice::DefaultCombo) => {
            let letter = if is_playback { 0x23 } else { 0x0F }; // P / R
            any_key_down(&[0x3B, 0x3E]) // Control
                && any_key_down(&[0x38, 0x3C]) // Shift
                && any_key_down(&[0x3A, 0x3D]) // Option (Alt)
                && key_down(letter)
        }
        Some(HotkeyChoice::PrintScreen) => key_down(0x69), // F13 = PC Print Screen
        Some(HotkeyChoice::F8) => key_down(0x64),
        Some(HotkeyChoice::F12) => key_down(0x6F),
        None => false,
    }
}

// TinyTask stops playback on the PC {PAUSE} (VK 0x13 -> F15, Mac 0x71) and
// {ScrollLock} (VK 0x91 -> F14, Mac 0x6B) keys. On Mac keyboards Escape is the
// universal, always-available stand-in for those missing keys.
const KEY_ESCAPE: u16 = 0x35;

/// True when the user asked to stop playback. A synthetic Escape that is part
/// of the macro being replayed must not stop the playback, so Escape is only
/// honored while PowerTask itself is not holding Escape down; F14/F15 (Pause /
/// Scroll Lock equivalents from TinyTask) always stop.
pub fn stop_key_pressed(synthetic_escape_held: bool) -> bool {
    (key_down(KEY_ESCAPE) && !synthetic_escape_held) || key_down(0x71) || key_down(0x6B)
}

fn modifier_mask(mac: u16) -> Option<CGEventFlags> {
    match mac {
        0x38 | 0x3C => Some(kCGEventFlagMaskShift),
        0x3B | 0x3E => Some(kCGEventFlagMaskControl),
        0x3A | 0x3D => Some(kCGEventFlagMaskAlternate),
        0x36 | 0x37 => Some(kCGEventFlagMaskCommand),
        _ => None,
    }
}

pub struct SynthState {
    source: CGEventSourceRef,
    flags: CGEventFlags,
    left_down: bool,
    right_down: bool,
    last_cursor: CGPoint,
    /// Mac key codes PowerTask has posted a key-down for and not yet released.
    keys_down: [bool; 256],
}

impl SynthState {
    pub fn new() -> Self {
        let source = unsafe { CGEventSourceCreate(kCGEventSourceStateCombinedSessionState) };
        Self {
            source,
            flags: 0,
            left_down: false,
            right_down: false,
            last_cursor: CGPoint::default(),
            keys_down: [false; 256],
        }
    }

    /// Whether PowerTask itself is currently holding the given Mac key down.
    pub fn synthetic_key_down(&self, mac: u16) -> bool {
        self.keys_down.get(mac as usize).copied().unwrap_or(false)
    }

    fn post_key_code(&mut self, mac: u16, down: bool) {
        if let Some(slot) = self.keys_down.get_mut(mac as usize) {
            *slot = down;
        }
        if let Some(m) = modifier_mask(mac) {
            if down {
                self.flags |= m;
            } else {
                self.flags &= !m;
            }
        }
        unsafe {
            let ev = CGEventCreateKeyboardEvent(self.source, mac, down);
            if !ev.is_null() {
                CGEventSetFlags(ev, self.flags);
                CGEventPost(kCGHIDEventTap, ev);
                CFRelease(ev as CFTypeRef);
            }
        }
    }

    pub fn post_key_vk(&mut self, vk: u16, down: bool) {
        if let Some(mac) = vk_to_mac(vk) {
            self.post_key_code(mac, down);
        }
    }

    fn post_mouse(&mut self, ev_type: CGEventType, button: CGMouseButton, x: f64, y: f64) {
        let pt = CGPoint { x, y };
        self.last_cursor = pt;
        unsafe {
            let ev = CGEventCreateMouseEvent(self.source, ev_type, pt, button);
            if !ev.is_null() {
                CGEventSetFlags(ev, self.flags);
                CGEventPost(kCGHIDEventTap, ev);
                CFRelease(ev as CFTypeRef);
            }
            // SetCursorPos equivalent, guaranteeing the pointer reaches the exact
            // recorded point even if the absolute event was rounded by the display.
            CGWarpMouseCursorPosition(pt);
        }
    }

    pub fn post_mouse_move(&mut self, x: f64, y: f64) {
        let (ty, button) = if self.left_down {
            (kCGEventLeftMouseDragged, kCGMouseButtonLeft)
        } else if self.right_down {
            (kCGEventRightMouseDragged, kCGMouseButtonRight)
        } else {
            (kCGEventMouseMoved, kCGMouseButtonLeft)
        };
        self.post_mouse(ty, button, x, y);
    }

    /// Replays one recorded mouse event (0x201/202/204/205) or returns false
    /// when the message isn't a supported button event.
    pub fn post_mouse_button_event(&mut self, msg: u32, x: f64, y: f64) -> bool {
        match msg {
            WM_LBUTTONDOWN => {
                self.left_down = true;
                self.post_mouse(kCGEventLeftMouseDown, kCGMouseButtonLeft, x, y);
                true
            }
            WM_LBUTTONUP => {
                self.left_down = false;
                self.post_mouse(kCGEventLeftMouseUp, kCGMouseButtonLeft, x, y);
                true
            }
            WM_RBUTTONDOWN => {
                self.right_down = true;
                self.post_mouse(kCGEventRightMouseDown, kCGMouseButtonRight, x, y);
                true
            }
            WM_RBUTTONUP => {
                self.right_down = false;
                self.post_mouse(kCGEventRightMouseUp, kCGMouseButtonRight, x, y);
                true
            }
            _ => false,
        }
    }

    /// Mirrors the key/mouse release pass TinyTask runs before starting or
    /// stopping playback. We only release synthetic state we posted so we never
    /// corrupt a physically held key.
    pub fn release_synthetic(&mut self) {
        // Regular keys first (e.g. a letter still held when playback is
        // stopped mid-macro or the app quits), then the modifier flags.
        for mac in 0..=255u16 {
            if self.keys_down[mac as usize] && modifier_mask(mac).is_none() {
                self.post_key_code(mac, false);
            }
        }
        let mods = [
            (kCGEventFlagMaskShift, 0x38),
            (kCGEventFlagMaskControl, 0x3B),
            (kCGEventFlagMaskAlternate, 0x3A),
            (kCGEventFlagMaskCommand, 0x37),
        ];
        for (mask, mac) in mods {
            if self.flags & mask != 0 {
                self.post_key_code(mac, false);
            }
        }
        if self.right_down {
            self.right_down = false;
            let p = self.last_cursor;
            self.post_mouse(kCGEventRightMouseUp, kCGMouseButtonRight, p.x, p.y);
        }
        if self.left_down {
            self.left_down = false;
            let p = self.last_cursor;
            self.post_mouse(kCGEventLeftMouseUp, kCGMouseButtonLeft, p.x, p.y);
        }
        self.keys_down = [false; 256];
        self.flags = 0;
    }

    /// Replays one recorded event using the exact message semantics of
    /// `FUN_004034c6`. Returns `true` for a left-button event (used for the
    /// double-click cooldown at the end of a loops pass).
    pub fn replay_event(&mut self, ev: &Event) -> bool {
        match ev.msg {
            WM_KEYDOWN | WM_KEYUP => {
                let vk = (ev.wparam & 0xff) as u16;
                // The original skips VK_LMENU (0xA0) at playback.
                if vk != 0xA0 {
                    self.post_key_vk(vk, ev.msg == WM_KEYDOWN);
                }
                false
            }
            WM_MOUSEMOVE => {
                self.post_mouse_move(ev.wparam as i32 as f64, ev.lparam as i32 as f64);
                false
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let x = ev.wparam as i32 as f64;
                let y = ev.lparam as i32 as f64;
                self.post_mouse_button_event(ev.msg, x, y);
                true
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP => {
                let x = ev.wparam as i32 as f64;
                let y = ev.lparam as i32 as f64;
                self.post_mouse_button_event(ev.msg, x, y);
                false
            }
            _ => false,
        }
    }
}

impl Drop for SynthState {
    fn drop(&mut self) {
        if !self.source.is_null() {
            unsafe { CFRelease(self.source as CFTypeRef) };
        }
    }
}

/// Monotonic millisecond clock. Using an app-relative origin gives the same
/// wrapping difference semantics as `GetTickCount` for recordings.
pub fn tick_now(origin: std::time::Instant) -> u32 {
    origin.elapsed().as_millis() as u32
}

/// Applies TinyTask's speed math to the gap before the next event:
/// 1 = half speed, 0 = 1x, >1 = divide, 100+ = fast-forward path (handled by caller).
pub fn adjusted_delay_ms(delta_ms: u32, speed: i32) -> u32 {
    if speed >= 100 {
        return 1;
    }
    let mut d = delta_ms;
    if speed == 1 {
        d = d.saturating_mul(2);
    } else if speed > 1 {
        d /= speed as u32;
    }
    d.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_math() {
        assert_eq!(adjusted_delay_ms(10, 0), 10);
        assert_eq!(adjusted_delay_ms(10, 1), 20);
        assert_eq!(adjusted_delay_ms(10, 2), 5);
        assert_eq!(adjusted_delay_ms(10, 8), 1);
        assert_eq!(adjusted_delay_ms(10, 100), 1);
        // TinyTask's timer never fires instantly; zero gaps clamp to 1 ms.
        assert_eq!(adjusted_delay_ms(0, 0), 1);
        assert_eq!(adjusted_delay_ms(1, 1), 2);
        assert_eq!(adjusted_delay_ms(u32::MAX, 1), u32::MAX);
        assert_eq!(adjusted_delay_ms(1_000_000, 50), 20_000);
        // Anything at or above the fast-forward threshold clamps to 1 ms.
        assert_eq!(adjusted_delay_ms(1_000_000, 1000), 1);
        assert_eq!(adjusted_delay_ms(15, -3), 15);
    }

    #[test]
    fn key_tables_have_core_keys() {
        assert_eq!(mac_to_vk(0x0F), Some(0x52)); // R
        assert_eq!(mac_to_vk(0x23), Some(0x50)); // P
        assert_eq!(vk_to_mac(0x52), Some(0x0F));
        for &(mac, vk) in MAC_TO_VK {
            assert!(vk_to_mac(vk).is_some(), "mac {mac:#x} -> vk {vk:#x} has no reverse");
            assert_ne!(vk_scan_code(vk), 0, "vk {vk:#x} has no scan code");
        }
    }

    #[test]
    fn modifier_keys_are_recognized_for_release() {
        assert_eq!(modifier_mask(0x38), Some(kCGEventFlagMaskShift));
        assert_eq!(modifier_mask(0x3C), Some(kCGEventFlagMaskShift));
        assert_eq!(modifier_mask(0x3B), Some(kCGEventFlagMaskControl));
        assert_eq!(modifier_mask(0x3E), Some(kCGEventFlagMaskControl));
        assert_eq!(modifier_mask(0x3A), Some(kCGEventFlagMaskAlternate));
        assert_eq!(modifier_mask(0x3D), Some(kCGEventFlagMaskAlternate));
        assert_eq!(modifier_mask(0x37), Some(kCGEventFlagMaskCommand));
        assert_eq!(modifier_mask(0x36), Some(kCGEventFlagMaskCommand));
        // Regular keys (including Escape and letters) are not flag modifiers.
        assert_eq!(modifier_mask(KEY_ESCAPE), None);
        assert_eq!(modifier_mask(0x00), None);
        assert_eq!(modifier_mask(0x31), None);
        assert_eq!(modifier_mask(0xFF), None);
        // Stop keys are Escape (0x35), F15 (0x71) and F14 (0x6B) only.
        assert_eq!(vk_to_mac(0x13), Some(0x71));
        assert_eq!(vk_to_mac(0x91), Some(0x6B));
        assert_eq!(mac_to_vk(0x35), Some(0x1B));
    }

    #[test]
    fn key_events_use_tinytask_scan_code_encoding() {
        // 'A' (VK 0x41): scan 0x1E -> wparam 0x1E41, lparam 0x1E.
        assert_eq!(key_event_words(0x41), (0x1E41, 0x1E));
        // Return: scan 0x1C.
        assert_eq!(key_event_words(0x0D), (0x1C0D, 0x1C));
        // Left shift (skipped by TinyTask): scan 0x2A.
        assert_eq!(key_event_words(0xA0), (0x2AA0, 0x2A));
        // Unknown VKs still keep their low byte as the virtual key.
        assert_eq!(key_event_words(0xFE), (0x00FE, 0));
    }
}
