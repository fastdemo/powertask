pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;


/// The exact 20-byte on-disk event record used by `.rec` files and compiled
/// Windows executables.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub msg: u32,
    pub wparam: u32,
    pub lparam: u32,
    pub time: u32,
    pub hwnd: u32,
}

impl Event {
    pub const SIZE: usize = 20;

    pub fn new(msg: u32, wparam: u32, lparam: u32, time: u32, hwnd: u32) -> Self {
        Self {
            msg,
            wparam,
            lparam,
            time,
            hwnd,
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::SIZE {
            return None;
        }
        let g = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        Some(Self {
            msg: g(0),
            wparam: g(4),
            lparam: g(8),
            time: g(12),
            hwnd: g(16),
        })
    }

    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        out[0..4].copy_from_slice(&self.msg.to_le_bytes());
        out[4..8].copy_from_slice(&self.wparam.to_le_bytes());
        out[8..12].copy_from_slice(&self.lparam.to_le_bytes());
        out[12..16].copy_from_slice(&self.time.to_le_bytes());
        out[16..20].copy_from_slice(&self.hwnd.to_le_bytes());
        out
    }

    pub fn mouse_x(&self) -> i32 {
        self.wparam as i32
    }

    pub fn mouse_y(&self) -> i32 {
        self.lparam as i32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Recording,
    Playing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyChoice {
    DefaultCombo,
    PrintScreen,
    F8,
    F12,
}

impl HotkeyChoice {
    pub fn from_ini_byte(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::DefaultCombo),
            1 => Some(Self::PrintScreen),
            8 => Some(Self::F8),
            12 => Some(Self::F12),
            _ => None,
        }
    }

}

/// C `atoi` semantics (wrapping 32-bit arithmetic), used for numeric prompt input.
pub fn parse_atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let neg = if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        let n = b[i] == b'-';
        i += 1;
        n
    } else {
        false
    };
    let mut v: i32 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((b[i] - b'0') as i32);
        i += 1;
    }
    if neg { v.wrapping_neg() } else { v }
}

/// Text shown in the compilation report and About box for a speed value.
pub fn speed_report_parts(speed: i32) -> (i32, &'static str) {
    if speed == 1 { (1, "/2") } else if speed == 0 { (1, "") } else { (speed, "") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atoi_matches_c() {
        assert_eq!(parse_atoi("  8"), 8);
        assert_eq!(parse_atoi("-3x"), -3);
        assert_eq!(parse_atoi("+12 "), 12);
        assert_eq!(parse_atoi("abc"), 0);
        assert_eq!(parse_atoi("$$$$$"), 0);
        assert_eq!(parse_atoi("99999999999999999999"), 1661992959);
    }

    #[test]
    fn event_roundtrip_is_20_bytes() {
        let e = Event::new(WM_LBUTTONDOWN, 123, 456, 789, 1);
        let b = e.to_bytes();
        assert_eq!(b.len(), 20);
        assert_eq!(Event::from_bytes(&b), Some(e));
    }
}
