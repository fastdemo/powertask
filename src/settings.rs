use std::path::{Path, PathBuf};

use crate::model::parse_atoi;

#[derive(Clone, Debug)]
pub struct Settings {
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    /// 0 = 1x, 1 = 1/2x, 2..=99 = faster, 100 = fast-forward.
    pub speed: i32,
    pub speed_custom: i32,
    pub topmost: bool,
    /// 0 = button labels visible; non-zero = hidden (`12` when toggled in the app).
    /// Kept compatible with preferences imported from TinyTask.
    pub hide_captions: i32,
    pub record_key: u8,
    pub play_key: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window_x: None,
            window_y: None,
            speed: 0,
            speed_custom: 8,
            topmost: false,
            hide_captions: 0,
            record_key: 0,
            play_key: 0,
        }
    }
}

fn parse_ini_i32(raw: &str, default: i32) -> i32 {
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if digits_start == i {
        return default;
    }
    parse_atoi(&raw[start..i])
}

fn read_pairs(text: &str) -> Vec<(String, String, String)> {
    let mut section = String::new();
    let mut out = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if let Some(end) = line.find(']') {
                section = line[1..end].trim().to_ascii_lowercase();
            }
            continue;
        }
        if let Some(eq) = line.find('=') {
            let k = line[..eq].trim().to_ascii_lowercase();
            let v = line[eq + 1..].trim().to_string();
            out.push((section.clone(), k, v));
        }
    }
    out
}

impl Settings {
    pub fn load_from(path: &Path) -> Self {
        let mut s = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else {
            return s;
        };
        let pairs = read_pairs(&text);
        let get = |key: &str| -> Option<String> {
            pairs
                .iter()
                .rev()
                .find(|(sec, k, _)| (sec == "powertask" || sec == "tinytask") && k == key)
                .map(|(_, _, v)| v.clone())
        };
        if let Some(v) = get("window_x") {
            s.window_x = Some(parse_ini_i32(&v, 0));
        }
        if let Some(v) = get("window_y") {
            s.window_y = Some(parse_ini_i32(&v, 0));
        }
        if let Some(v) = get("speed") {
            // Keep hand-edited/imported INIs inside the range the UI and the
            // playback math understand (0 = 1x, 1 = 1/2x, 2..=1000 faster).
            s.speed = parse_ini_i32(&v, 0).clamp(0, 1000);
        }
        if let Some(v) = get("speed_custom") {
            s.speed_custom = parse_ini_i32(&v, 8).clamp(1, 1000);
        }
        if let Some(v) = get("topmost") {
            s.topmost = parse_ini_i32(&v, 0) != 0;
        }
        if let Some(v) = get("hide_captions") {
            let raw = parse_ini_i32(&v, 0);
            s.hide_captions = if raw == 0 { 0 } else { 12 };
        }
        if let Some(v) = get("record_key") {
            s.record_key = parse_ini_i32(&v, 0) as u8;
        }
        if let Some(v) = get("play_key") {
            s.play_key = parse_ini_i32(&v, 0) as u8;
        }
        s
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::from("[PowerTask]\r\n");
        if let Some(x) = self.window_x {
            out.push_str(&format!("window_x={x}\r\n"));
        }
        if let Some(y) = self.window_y {
            out.push_str(&format!("window_y={y}\r\n"));
        }
        out.push_str(&format!("speed={}\r\n", self.speed));
        out.push_str(&format!("speed_custom={}\r\n", self.speed_custom));
        out.push_str(&format!("record_key={}\r\n", self.record_key));
        out.push_str(&format!("play_key={}\r\n", self.play_key));
        out.push_str(&format!("topmost={}\r\n", i32::from(self.topmost)));
        out.push_str(&format!("hide_captions={}\r\n", self.hide_captions));
        // Write-then-rename so a crash or concurrent instance can never leave a
        // half-written PowerTask.ini behind.
        let mut tmp_name = path.as_os_str().to_os_string();
        tmp_name.push(".tmp");
        let tmp = PathBuf::from(tmp_name);
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }
}

/// True when the running executable lives at `Something.app/Contents/MacOS/...`.
pub fn bundle_contents_dir(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()? != "Contents" {
        return None;
    }
    Some(contents.to_path_buf())
}

/// Resolves PowerTask.ini.
///
/// Keeps portable behavior when a `PowerTask.ini` sits beside the executable;
/// otherwise a bundled app stores its preferences in
/// `~/Library/Application Support/PowerTask/PowerTask.ini`. `POWERTASK_INI` wins.
pub fn default_ini_path() -> PathBuf {
    if let Some(p) = std::env::var_os("POWERTASK_INI").or_else(|| std::env::var_os("TINYTASK_INI")) {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("PowerTask"));
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let portable = dir.join("PowerTask.ini");
    if bundle_contents_dir(&exe).is_some() {
        if portable.exists() {
            return portable;
        }
        if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("PowerTask")
                .join("PowerTask.ini");
        }
        return portable;
    }
    portable
}

/// Returns the path to a recording embedded in a compiled standalone app.
pub fn compiled_recording_path(exe: &Path) -> Option<PathBuf> {
    if let Some(contents) = bundle_contents_dir(exe) {
        let p = contents.join("Resources").join("recording.dat");
        if p.is_file() {
            return Some(p);
        }
    }
    let sibling = exe.with_file_name("recording.dat");
    if sibling.is_file() {
        Some(sibling)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_roundtrip_and_case_insensitivity() {
        let dir = std::env::temp_dir().join(format!("powertask-test-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("PowerTask.ini");
        std::fs::write(
            &p,
            "[powertask]\nSPEED=2\nspeed_custom=15\ntopmost=1\nrecord_key=8\nplay_key=12\nhide_captions=12\nwindow_x=12\nwindow_y=34\ntoolbar_image=C:\\x.bmp\n",
        )
        .unwrap();
        let s = Settings::load_from(&p);
        assert_eq!(s.speed, 2);
        assert_eq!(s.speed_custom, 15);
        assert!(s.topmost);
        assert_eq!(s.record_key, 8);
        assert_eq!(s.play_key, 12);
        assert_eq!(s.hide_captions, 12);
        assert_eq!(s.window_x, Some(12));
        assert_eq!(s.window_y, Some(34));
        s.save_to(&p).unwrap();
        let s2 = Settings::load_from(&p);
        assert_eq!(s2.speed, 2);
        assert_eq!(s2.window_x, Some(12));
        assert_eq!(s2.hide_captions, 12);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ini_clamps_out_of_range_values_and_handles_junk() {
        let dir = std::env::temp_dir().join(format!("powertask-test-clamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("PowerTask.ini");
        std::fs::write(
            &p,
            "[TinyTask]\r\nspeed=-7\r\nspeed_custom=0\r\nrecord_key=abc\r\nwindow_x=\r\n[Other]\r\nspeed=50\r\n",
        )
        .unwrap();
        let s = Settings::load_from(&p);
        assert_eq!(s.speed, 0, "negative speed behaves like 1x and is normalized");
        assert_eq!(s.speed_custom, 1, "custom speed is clamped to at least 1x");
        assert_eq!(s.record_key, 0, "non-numeric key falls back to default combo");
        assert_eq!(s.window_x, Some(0), "empty value parses like atoi -> 0");
        assert!(!s.topmost);
        assert_eq!(s.hide_captions, 0);

        std::fs::write(&p, "[PowerTask]\nspeed=99999\nspeed_custom=99999\nhide_captions=5\n").unwrap();
        let s = Settings::load_from(&p);
        assert_eq!(s.speed, 1000);
        assert_eq!(s.speed_custom, 1000);
        assert_eq!(s.hide_captions, 12, "any non-zero hide_captions means hidden");

        // Missing file yields defaults instead of failing.
        let s = Settings::load_from(&dir.join("missing.ini"));
        assert_eq!(s.speed, 0);
        assert_eq!(s.speed_custom, 8);
        assert_eq!(s.window_x, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_paths_and_ini_location_rules() {
        assert_eq!(
            bundle_contents_dir(Path::new("/Applications/PowerTask.app/Contents/MacOS/PowerTask")),
            Some(PathBuf::from("/Applications/PowerTask.app/Contents"))
        );
        assert_eq!(bundle_contents_dir(Path::new("/tmp/target/debug/PowerTask")), None);
        assert_eq!(bundle_contents_dir(Path::new("/x/Foo.app/Contents/MacOS/Sub/PowerTask")), None);
        assert_eq!(
            compiled_recording_path(Path::new("/Applications/PowerTask.app/Contents/MacOS/PowerTask")),
            None
        );
    }
}
