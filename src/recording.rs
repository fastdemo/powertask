use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::assets::{APP_ICON_ICNS, TINYTASK_BASE_EXE, TINYTASK_BASE_EXE_LEN};
use crate::model::Event;
use crate::settings::bundle_contents_dir;

pub const COMPILED_MAGIC: &[u8; 8] = b"PWRMAC01";
pub const COMPILED_HEADER_LEN: usize = 32;
pub const TINYTASK_EVENTS_OFFSET: usize = TINYTASK_BASE_EXE_LEN;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledRecording {
    pub events: Vec<Event>,
    pub speed: i32,
    pub loops: u32,
}

#[derive(Clone, Debug)]
pub struct CompileInfo {
    pub app_path: PathBuf,
    pub reported_bytes: u64,
    pub speed: i32,
    pub loops: u32,
}

#[derive(Clone, Debug)]
pub struct TinytaskExeInfo {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub speed: i32,
    pub loops: u32,
}

/// The validation in `FUN_00402f8e`: shorter than 2 bytes, first byte non-zero,
/// or a byte length that isn't a multiple of 20 triggers the "Load anyway?" prompt.
pub fn recording_looks_invalid(data: &[u8]) -> bool {
    data.len() < 2 || data[0] != 0 || data.len() % Event::SIZE != 0
}

pub fn parse_recording(data: &[u8]) -> Vec<Event> {
    data.chunks_exact(Event::SIZE)
        .filter_map(Event::from_bytes)
        .collect()
}

pub fn encode_recording(events: &[Event]) -> Vec<u8> {
    let mut out = Vec::with_capacity(events.len() * Event::SIZE);
    for e in events {
        out.extend_from_slice(&e.to_bytes());
    }
    out
}

/// Mirrors the trim performed when recording stops: scan backward from the
/// last event for a left-button-down event aimed at PowerTask's own window (or
/// an unused zero slot), stopping after the first index. If one is found before
/// index 0, that event and everything after it are discarded. This keeps the
/// click that stops recording out of the macro.
pub fn trim_recording_end(events: &mut Vec<Event>, main_hwnd_tag: u32) {
    if events.is_empty() {
        return;
    }
    let mut idx = events.len() - 1;
    while idx > 0 {
        let e = events[idx];
        if e.msg == 0 || (e.msg == crate::model::WM_LBUTTONDOWN && e.hwnd == main_hwnd_tag) {
            break;
        }
        idx -= 1;
    }
    if idx != 0 {
        events.truncate(idx);
    }
}

// ---------------------------------------------------------------------------
// TinyTask-compatible compiled Windows .exe (the original Export feature)
// ---------------------------------------------------------------------------

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn five_digit(value: i32) -> Result<[u8; 5], String> {
    // TinyTask's wsprintfA("%05d") produces at least five characters. Values
    // that would not fit five characters are never produced by the UI.
    if value < 0 {
        return Err(format!("negative compile attribute {value}"));
    }
    let v = value.min(99999);
    let s = format!("{v:05}");
    let b = s.as_bytes();
    if b.len() != 5 {
        return Err(format!("attribute {value} does not fit 5 digits"));
    }
    let mut out = [0u8; 5];
    out.copy_from_slice(b);
    Ok(out)
}

/// Builds a standalone Windows `.exe` exactly like TinyTask 1.77's `.exe`
/// compiler:
///   1. copy the 36,352-byte TinyTask 1.77 executable;
///   2. replace every `@@@@@` placeholder with the 5-digit loop count;
///   3. replace every `$$$$$` placeholder with the 5-digit playback speed;
///   4. zero the PE checksum at PE header + 0x58;
///   5. append the raw 20-byte recording events.
///
/// The result runs on real Windows under the original TinyTask logic and is
/// byte-level compatible with executables exported by TinyTask 1.77.
pub fn build_compiled_tinytask_exe(
    events: &[Event],
    speed: i32,
    loops: u32,
) -> Result<Vec<u8>, String> {
    if TINYTASK_BASE_EXE.len() != TINYTASK_BASE_EXE_LEN {
        return Err("embedded TinyTask base executable is missing or malformed".to_string());
    }
    if events.is_empty() {
        return Err("nothing recorded".to_string());
    }
    let mut buf = TINYTASK_BASE_EXE.to_vec();
    // TinyTask's loop count field is five digits wide; values above 99999
    // cannot be represented in a compiled program.
    let loops_patch = five_digit(loops.clamp(1, 99999) as i32)?;
    let speed_patch = five_digit(speed)?;

    for (pattern, patch) in [(&b"@@@@@"[..], loops_patch), (&b"$$$$$"[..], speed_patch)] {
        let mut cursor = 0usize;
        while let Some(rel) = find_subslice(&buf[cursor..], pattern) {
            let at = cursor + rel;
            buf[at..at + 5].copy_from_slice(&patch);
            cursor = at + 5;
        }
    }

    // Original: zero the PE OptionalHeader.CheckSum (PE signature + 0x58).
    if let Some(pe) = find_subslice(&buf, b"PE\0\0") {
        if pe + 0x5c <= buf.len() {
            buf[pe + 0x58..pe + 0x5c].fill(0);
        }
    } else {
        return Err("embedded TinyTask base has no PE header".to_string());
    }

    buf.extend_from_slice(&encode_recording(events));
    Ok(buf)
}

pub fn write_compiled_tinytask_exe(
    target: &Path,
    events: &[Event],
    speed: i32,
    loops: u32,
) -> Result<TinytaskExeInfo, String> {
    let loops = loops.max(1);
    let data = build_compiled_tinytask_exe(events, speed, loops)?;
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.is_dir() {
            return Err(format!("target is a directory: {}", target.display()));
        }
    }
    std::fs::write(target, &data).map_err(|e| e.to_string())?;
    Ok(TinytaskExeInfo {
        path: target.to_path_buf(),
        total_bytes: data.len() as u64,
        speed,
        loops,
    })
}

/// True when `prefix` is the TinyTask 1.77 base executable, allowing exactly
/// the bytes its compiler rewrites: the `@@@@@` loop and `$$$$$` speed
/// placeholders plus the PE OptionalHeader.CheckSum field.
fn tinytask_base_matches(prefix: &[u8]) -> bool {
    if TINYTASK_BASE_EXE.len() != TINYTASK_BASE_EXE_LEN || prefix.len() < TINYTASK_BASE_EXE_LEN {
        return false;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for pattern in [&b"@@@@@"[..], &b"$$$$$"[..]] {
        let mut cursor = 0usize;
        while let Some(rel) = find_subslice(&TINYTASK_BASE_EXE[cursor..], pattern) {
            let at = cursor + rel;
            ranges.push((at, at + pattern.len()));
            cursor = at + pattern.len();
        }
    }
    if let Some(pe) = find_subslice(TINYTASK_BASE_EXE, b"PE\0\0") {
        if pe + 0x5c <= TINYTASK_BASE_EXE_LEN {
            ranges.push((pe + 0x58, pe + 0x5c));
        }
    }
    ranges.sort_unstable();
    let mut pos = 0usize;
    for (start, end) in ranges {
        if start > pos && prefix[pos..start] != TINYTASK_BASE_EXE[pos..start] {
            return false;
        }
        pos = pos.max(end);
    }
    pos >= TINYTASK_BASE_EXE_LEN || prefix[pos..TINYTASK_BASE_EXE_LEN] == TINYTASK_BASE_EXE[pos..]
}

/// Recognizes an executable produced by TinyTask's `.exe` compiler (including
/// those exported by PowerTask) and extracts its appended recording. Enables
/// "Open" to import real TinyTask compiled programs.
pub fn extract_compiled_tinytask_events(data: &[u8]) -> Option<Vec<Event>> {
    if data.len() <= TINYTASK_EVENTS_OFFSET {
        return None;
    }
    let tail = &data[TINYTASK_EVENTS_OFFSET..];
    // Any message sequence can be the start of a compiled macro (for example,
    // a recording that begins with a left click), so unlike `.rec` validation
    // there is no first-byte check here.
    if tail.len() < Event::SIZE || tail.len() % Event::SIZE != 0 {
        return None;
    }
    // Only import executables that really are TinyTask 1.77 programs with
    // appended events; arbitrary MZ files must not be mistaken for macros.
    if !tinytask_base_matches(&data[..TINYTASK_BASE_EXE_LEN]) {
        return None;
    }
    Some(parse_recording(tail))
}

// ---------------------------------------------------------------------------
// Native macOS replay bundle (supplementary "Export as Mac App" option)
// ---------------------------------------------------------------------------

pub fn encode_compiled_dat(events: &[Event], speed: i32, loops: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(COMPILED_HEADER_LEN + events.len() * Event::SIZE);
    out.extend_from_slice(COMPILED_MAGIC);
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&speed.to_le_bytes());
    out.extend_from_slice(&loops.max(1).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(events.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for e in events {
        out.extend_from_slice(&e.to_bytes());
    }
    out
}

pub fn parse_compiled_dat(data: &[u8]) -> Option<CompiledRecording> {
    if data.len() < COMPILED_HEADER_LEN || &data[..8] != COMPILED_MAGIC {
        return None;
    }
    let u32_at = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
    if u32_at(8) != 1 {
        return None;
    }
    let speed = u32_at(12) as i32;
    let loops = u32_at(16).max(1);
    let count = u32_at(24) as usize;
    let end = COMPILED_HEADER_LEN.checked_add(count.checked_mul(Event::SIZE)?)?;
    if data.len() < end {
        return None;
    }
    Some(CompiledRecording {
        events: parse_recording(&data[COMPILED_HEADER_LEN..end]),
        speed,
        loops,
    })
}

pub fn load_compiled_recording(path: &Path) -> Option<CompiledRecording> {
    let data = std::fs::read(path).ok()?;
    parse_compiled_dat(&data)
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn strip_app_extension(name: &str) -> &str {
    if name.len() >= 4 && name.is_char_boundary(name.len() - 4) && name[name.len() - 4..].eq_ignore_ascii_case(".app") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn app_display_name(target: &Path) -> String {
    target
        .file_name()
        .map(|s| strip_app_extension(&s.to_string_lossy()).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "PowerTask Recording".to_string())
}

fn info_plist(name: &str, bundle_id: &str) -> String {
    let name = xml_escape(name);
    let bundle_id = xml_escape(bundle_id);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleDisplayName</key><string>{name}</string>
    <key>CFBundleExecutable</key><string>PowerTaskReplay</string>
    <key>CFBundleIconFile</key><string>PowerTask</string>
    <key>CFBundleIdentifier</key><string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>{name}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.77</string>
    <key>CFBundleVersion</key><string>1.77</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>PowerTaskCompiled</key><true/>
</dict>
</plist>
"#
    )
}

fn make_bundle_id(target: &Path) -> String {
    let mut h = DefaultHasher::new();
    target.to_string_lossy().hash(&mut h);
    let slug: String = app_display_name(target)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .take(32)
        .collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "recording" } else { slug };
    format!("com.powertask.replay.{}.{:016x}", slug, h.finish())
}

fn directory_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(directory_size(&p));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn compile_bundle_with_base(
    base_bytes: &[u8],
    target: &Path,
    events: &[Event],
    speed: i32,
    loops: u32,
    sign: bool,
) -> Result<CompileInfo, String> {
    if base_bytes.is_empty() {
        return Err("PowerTask replay base executable is empty".to_string());
    }
    if target.exists() {
        let meta = std::fs::symlink_metadata(target).map_err(|e| e.to_string())?;
        if meta.is_dir() {
            std::fs::remove_dir_all(target).map_err(|e| e.to_string())?;
        } else {
            std::fs::remove_file(target).map_err(|e| e.to_string())?;
        }
    }
    let contents = target.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    std::fs::create_dir_all(&macos).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&resources).map_err(|e| e.to_string())?;

    let exe_dst = macos.join("PowerTaskReplay");
    std::fs::write(&exe_dst, base_bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe_dst, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }

    let dat = encode_compiled_dat(events, speed, loops.max(1));
    std::fs::write(resources.join("recording.dat"), &dat).map_err(|e| e.to_string())?;
    std::fs::write(resources.join("PowerTask.icns"), APP_ICON_ICNS).map_err(|e| e.to_string())?;

    let name = app_display_name(target);
    let bundle_id = make_bundle_id(target);
    std::fs::write(contents.join("Info.plist"), info_plist(&name, &bundle_id))
        .map_err(|e| e.to_string())?;

    if sign {
        let status = Command::new("/usr/bin/codesign")
            .args(["--force", "--deep", "--sign", "-", "--timestamp=none"])
            .arg(target)
            .status();
        match status {
            Ok(st) if st.success() => {}
            Ok(st) => return Err(format!("codesign failed ({st}) for {}", target.display())),
            Err(e) => return Err(format!("unable to run codesign: {e}")),
        }
    }

    Ok(CompileInfo {
        app_path: target.to_path_buf(),
        reported_bytes: directory_size(target),
        speed,
        loops: loops.max(1),
    })
}

/// Canonical path for a target that may not exist yet (its parent does).
fn canonical_target(path: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::fs::canonicalize(path) {
        return Some(p);
    }
    let name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Some(std::fs::canonicalize(parent).ok()?.join(name))
}

/// If `exe` lives at `Something.app/Contents/MacOS/<binary>`, returns `Something.app`.
pub fn running_bundle_root(exe: &Path) -> Option<PathBuf> {
    let contents = bundle_contents_dir(exe)?;
    let root = contents.parent()?;
    if root
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        Some(root.to_path_buf())
    } else {
        None
    }
}

pub fn compile_standalone_app(
    target: &Path,
    events: &[Event],
    speed: i32,
    loops: u32,
) -> Result<CompileInfo, String> {
    let base_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(running_bundle) = running_bundle_root(&base_exe) {
        if canonical_target(target).is_some_and(|t| {
            canonical_target(&running_bundle).is_some_and(|bundle| t == bundle)
        }) {
            return Err(
                "The running PowerTask app cannot replace itself. Choose another name or location."
                    .to_string(),
            );
        }
    }
    // Read the running binary into memory before the destination is touched:
    // this keeps the base executable intact even if the destination happens to
    // live inside the running app bundle.
    let base_bytes = std::fs::read(&base_exe).map_err(|e| e.to_string())?;
    compile_bundle_with_base(&base_bytes, target, events, speed, loops.max(1), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{WM_LBUTTONDOWN, WM_MOUSEMOVE};

    #[test]
    fn validation_matches_original() {
        assert!(recording_looks_invalid(&[]));
        assert!(recording_looks_invalid(&[0]));
        assert!(recording_looks_invalid(&[1, 0]));
        assert!(recording_looks_invalid(&vec![0u8; 21]));
        assert!(!recording_looks_invalid(&vec![0u8; 20]));
        assert!(!recording_looks_invalid(&vec![0u8; 40]));
    }

    #[test]
    fn rec_roundtrip_and_trim() {
        let mut ev = vec![
            Event::new(WM_LBUTTONDOWN, 1, 2, 10, 1),
            Event::new(WM_MOUSEMOVE, 3, 4, 20, 0),
            Event::new(WM_MOUSEMOVE, 5, 6, 30, 1),
            Event::new(WM_LBUTTONDOWN, 7, 8, 40, 1),
            Event::new(WM_MOUSEMOVE, 9, 10, 50, 0),
        ];
        trim_recording_end(&mut ev, 1);
        assert_eq!(ev.len(), 3);
        let bytes = encode_recording(&ev);
        assert_eq!(bytes.len(), 60);
        assert_eq!(parse_recording(&bytes), ev);
    }

    #[test]
    fn compile_dat_roundtrip() {
        let ev = vec![Event::new(0x100, 0x41, 0x1e0041, 5, 0)];
        let dat = encode_compiled_dat(&ev, 2, 3);
        let got = parse_compiled_dat(&dat).unwrap();
        assert_eq!(got.events, ev);
        assert_eq!(got.speed, 2);
        assert_eq!(got.loops, 3);
    }

    #[test]
    fn compiled_tinytask_exe_is_byte_compatible() {
        assert_eq!(TINYTASK_BASE_EXE.len(), 36352);
        assert!(find_subslice(TINYTASK_BASE_EXE, b"@@@@@").is_some());
        assert!(find_subslice(TINYTASK_BASE_EXE, b"$$$$$").is_some());
        let events = vec![
            Event::new(WM_MOUSEMOVE, 100, 200, 10, 0),
            Event::new(WM_LBUTTONDOWN, 100, 200, 20, 0),
            Event::new(WM_LBUTTONDOWN + 1, 100, 200, 30, 0),
        ];
        let exe = build_compiled_tinytask_exe(&events, 2, 3).unwrap();
        assert_eq!(exe.len(), 36352 + 3 * 20);
        assert!(exe.starts_with(b"MZ"));
        assert!(find_subslice(&exe[..36352], b"@@@@@").is_none());
        assert!(find_subslice(&exe[..36352], b"$$$$$").is_none());
        assert!(find_subslice(&exe[..36352], b"00003").is_some());
        assert!(find_subslice(&exe[..36352], b"00002").is_some());
        let pe = find_subslice(&exe, b"PE\0\0").unwrap();
        assert_eq!(&exe[pe + 0x58..pe + 0x5c], &[0, 0, 0, 0]);
        assert_eq!(&exe[36352..], &encode_recording(&events)[..]);
        assert_eq!(extract_compiled_tinytask_events(&exe), Some(events));

        // A compiled macro may start with a mouse click (non-zero first byte).
        let mouse_first = vec![
            Event::new(WM_LBUTTONDOWN, 10, 20, 0, 1),
            Event::new(crate::model::WM_LBUTTONUP, 10, 20, 30, 1),
        ];
        let exe = build_compiled_tinytask_exe(&mouse_first, 1, 2).unwrap();
        assert_eq!(extract_compiled_tinytask_events(&exe), Some(mouse_first));
    }

    #[test]
    fn uncompiled_exe_is_not_a_recording() {
        assert_eq!(extract_compiled_tinytask_events(TINYTASK_BASE_EXE), None);
    }

    #[test]
    fn arbitrary_mz_file_with_tail_is_not_a_compiled_macro() {
        // 36,352 bytes of anything starting with "MZ" plus a valid-looking
        // 20-byte tail must not be imported as a TinyTask program.
        let mut fake = vec![0u8; TINYTASK_EVENTS_OFFSET];
        fake[0..2].copy_from_slice(b"MZ");
        fake.extend_from_slice(&[0u8; 20]);
        assert_eq!(extract_compiled_tinytask_events(&fake), None);
        // Even a copy of the base whose code section was altered is rejected.
        let mut tampered = TINYTASK_BASE_EXE.to_vec();
        tampered[0x500] ^= 0xff;
        tampered.extend_from_slice(&[0u8; 20]);
        assert_eq!(extract_compiled_tinytask_events(&tampered), None);
        // The untouched base header with a valid tail is accepted.
        let mut good = TINYTASK_BASE_EXE.to_vec();
        good.extend_from_slice(&encode_recording(&[Event::new(WM_LBUTTONDOWN, 5, 6, 7, 1)]));
        assert_eq!(
            extract_compiled_tinytask_events(&good),
            Some(vec![Event::new(WM_LBUTTONDOWN, 5, 6, 7, 1)])
        );
    }

    #[test]
    fn compile_clamps_loops_and_preserves_layout() {
        let events = vec![Event::new(WM_LBUTTONDOWN, 10, 20, 0, 1)];
        let exe = build_compiled_tinytask_exe(&events, 100, u32::MAX).unwrap();
        assert_eq!(exe.len(), TINYTASK_EVENTS_OFFSET + 20);
        assert!(find_subslice(&exe[..TINYTASK_EVENTS_OFFSET], b"99999").is_some());
        assert_eq!(extract_compiled_tinytask_events(&exe), Some(events.clone()));
        assert!(build_compiled_tinytask_exe(&[], 0, 1).is_err());
        assert!(build_compiled_tinytask_exe(&events, -1, 1).is_err());
    }

    #[test]
    fn app_names_and_running_bundle_root() {
        assert_eq!(strip_app_extension("Demo.app"), "Demo");
        assert_eq!(strip_app_extension("Demo.APP"), "Demo");
        assert_eq!(strip_app_extension("Demo"), "Demo");
        assert_eq!(strip_app_extension(".app"), "");
        assert_eq!(app_display_name(Path::new("/tmp/My Macro.APP")), "My Macro");
        assert_eq!(
            running_bundle_root(Path::new("/x/PowerTask.app/Contents/MacOS/PowerTask")),
            Some(PathBuf::from("/x/PowerTask.app"))
        );
        assert_eq!(running_bundle_root(Path::new("/x/target/debug/PowerTask")), None);
        assert_eq!(running_bundle_root(Path::new("/x/Foo/Contents/MacOS/Bar")), None);
    }

    #[test]
    fn bundle_layout_without_signing() {
        let dir = std::env::temp_dir().join(format!("powertask-bundle-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Demo.app");
        let events = vec![Event::new(0x100, 0x41, 0, 1, 0); 5];
        let base = b"fake binary bytes";
        let info = compile_bundle_with_base(base, &target, &events, 0, 2, false).unwrap();
        let exe = target.join("Contents/MacOS/PowerTaskReplay");
        assert!(exe.is_file());
        assert_eq!(std::fs::read(&exe).unwrap(), base);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
        assert!(target.join("Contents/Resources/PowerTask.icns").is_file());
        let rec = load_compiled_recording(&target.join("Contents/Resources/recording.dat")).unwrap();
        assert_eq!(rec.events.len(), 5);
        assert_eq!(rec.loops, 2);
        let plist = std::fs::read_to_string(target.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("<string>Demo</string>"));
        assert!(plist.contains("LSUIElement"));
        // The report size is the real on-disk bundle, not an estimate.
        assert_eq!(info.reported_bytes, directory_size(&target));
        let expected = base.len() as u64
            + (COMPILED_HEADER_LEN + 5 * Event::SIZE) as u64
            + APP_ICON_ICNS.len() as u64
            + plist.len() as u64;
        assert_eq!(info.reported_bytes, expected);
        // Re-exporting over an existing bundle replaces it cleanly.
        let info2 =
            compile_bundle_with_base(b"second base", &target, &events[..2], 5, 1, false).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"second base");
        assert_eq!(info2.loops, 1);
        assert_eq!(
            load_compiled_recording(&target.join("Contents/Resources/recording.dat"))
                .unwrap()
                .events
                .len(),
            2
        );
        // Empty base is rejected.
        assert!(compile_bundle_with_base(b"", &target, &events, 0, 1, false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compile_standalone_app_signs_a_valid_bundle() {
        let dir = std::env::temp_dir().join(format!("powertask-sign-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Signed Demo.app");
        let events = vec![
            Event::new(WM_LBUTTONDOWN, 120, 240, 10, 0),
            Event::new(crate::model::WM_LBUTTONUP, 120, 240, 30, 0),
        ];
        // Uses this test executable as the replay base and the real codesign.
        let info = compile_standalone_app(&target, &events, 2, 3).expect("compile app");
        assert_eq!(info.app_path, target);
        assert_eq!(info.reported_bytes, directory_size(&target));
        let verify = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&target)
            .status()
            .expect("run codesign --verify");
        assert!(verify.success(), "ad-hoc signature must verify");
        let exe = target.join("Contents/MacOS/PowerTaskReplay");
        // codesign re-signs the copied executable, so its bytes differ from the
        // unsigned test binary by the embedded signature; it must still be a
        // non-empty executable with the original Mach-O header.
        let exe_bytes = std::fs::read(&exe).unwrap();
        assert!(exe_bytes.len() > 4096);
        assert!(matches!(
            &exe_bytes[..4],
            [0xcf, 0xfa, 0xed, 0xfe] | [0xfe, 0xed, 0xfa, 0xcf] | [0xca, 0xfe, 0xba, 0xbe]
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111, 0o111);
        }
        let rec = load_compiled_recording(&target.join("Contents/Resources/recording.dat")).unwrap();
        assert_eq!(rec.events, events);
        assert_eq!(rec.speed, 2);
        assert_eq!(rec.loops, 3);
        let plist = std::fs::read_to_string(target.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("<string>Signed Demo</string>"));
        assert!(plist.contains("<key>LSUIElement</key><true/>"));
        assert!(target.join("Contents/Resources/PowerTask.icns").is_file());
        // Overwriting an existing signed bundle works (old bundle replaced).
        let info2 = compile_standalone_app(&target, &events[..1], 0, 1).expect("re-export");
        assert_eq!(info2.loops, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
