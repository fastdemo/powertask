<img src="assets/AppIcon.png" alt="PowerTask icon" width="128" height="128" />

# PowerTask

A powerful macro recorder for macOS, written in Rust. Record mouse and keyboard input, replay it as many times as you like, and export standalone programs that run with one double-click.

**Download:** [`PowerTask.app`](PowerTask.app) (Apple Silicon, macOS 11 or later). Clone or download this repo, double-click `PowerTask.app`, and it just runs. No installer, no account, no telemetry.

## Preview

![PowerTask product thumbnail](img/PowerTask_Thumb.png)

## Highlights

* **Record anything** - Click the blue **Rec** button (or press `Control + Shift + Option + R`) and PowerTask captures mouse moves, clicks and keystrokes with a precise 10 ms polling loop.
* **Play it back** - Replay once, N times, or continuously. Speeds: `½×`, `1×`, `2×`, `100×` fast-forward, or any custom multiplier from 1× to 1000×.
* **Instant stop** - Press `Esc` (or `F14` / `F15` on PC keyboards) to stop a playback mid-loop. A recorded `Esc` inside your macro never stops itself.
* **Compatible files** - Reads and writes `.rec` files (20-byte event records, scan-code key encoding) and can import recordings embedded in compiled Windows `.exe` macro programs.
* **Export a Windows program** - Builds a standalone `.exe` that runs the macro on any Windows PC, byte-compatible with the classic macro compiler format.
* **Export a Mac app** - Builds a standalone replay `PowerTask.app` with its own icon, name and bundle ID. Double-click it and the macro runs, then the app quits.
* **Native macOS look and feel** - Real title bar, native menu bar (Edit / File / Macro / Window / Help), native sheets, a native Settings menu, San Francisco captions, Retina toolbar artwork, and a high-resolution app icon on Apple's standard macOS icon grid.
* **Finder integration** - Double-click `.rec` files (or drop them onto the Dock icon) to open them straight in PowerTask.
* **Small and efficient** - One ~6 MB native binary, no Electron, no bundled fonts, no background services. The toolbar captions are pre-rendered textures, so no system font is ever loaded into memory, and the release build uses full LTO at `-O3`.
* **Remembers everything** - Speed, loops, hotkeys, always-on-top, button labels and window position are saved atomically to `PowerTask.ini`.

## Install

1. Download or clone this repository.
2. Open **`PowerTask.app`** from the repo root (drag it into Applications if you like).
3. The app is ad-hoc signed, so on first launch macOS Gatekeeper may ask for confirmation. Right-click `PowerTask.app` → **Open**, or run:

   ```bash
   xattr -dr com.apple.quarantine PowerTask.app
   ```

4. Grant the two permissions PowerTask asks for:
   * **Accessibility** — lets PowerTask replay mouse and keyboard input.
   * **Input Monitoring** — lets PowerTask watch global keys and the mouse while recording, plus the global hotkeys and the `Esc` stop key.

   Both live in **System Settings → Privacy & Security**. If you skip a permission, PowerTask shows a sheet with a button that jumps straight to the right pane.

### Build from source

Requirements: macOS 11+, Xcode Command Line Tools, Rust (edition 2024; tested with rustc 1.100).

```bash
cargo build --release
bash scripts/bundle.sh release    # builds dist/PowerTask.app and ./PowerTask.app
cargo test                        # 28 unit tests
```

Embedded artwork can be rebuilt from its sources (needs Pillow, numpy, PyObjC and `iconutil`, which ships with macOS):

```bash
python3 scripts/make_icon.py      # -> assets/AppIcon.png, AppIcon.icns, AppIcon-512.png
python3 scripts/make_captions.py  # -> assets/bitmaps/captions_2x.rgba
```

## Usage

1. **Record** — press **Rec**, do your thing, then press **Rec** again (or use the hotkey). The click on PowerTask's own Rec button is trimmed from the recording automatically.
2. **Play** — press **Play**. Press **Play** again, or `Esc`, to stop. The title bar shows elapsed time and loop count: `00:06 (1/1)`.
3. **Open / Save** — use the **Open** and **Save** buttons, the File menu, `⌘O` / `⌘S`, or open `.rec` files directly from Finder. `PowerTask file.rec` works from Terminal too.
4. **Export** — the **Export** button (or `⌘E`) writes a standalone Windows `.exe`. **File → Export as Mac App…** (`⇧⌘E`) writes a standalone macOS replay app.
5. **Settings** — click **Settings** or press `⌘,` to open the settings menu: playback speeds, custom speed, continuous playback, playback loops, recording/playback hotkeys, always on top, show labels, GitHub link and about.
6. **About** — **About PowerTask** in the app, Settings or Help menu shows the app blurb, the GitHub link and credits.

### Hotkeys

| Action | Default | Other options |
| ------ | ------- | ------------- |
| Start / stop recording | `Control + Shift + Option + R` | `F13` (Print Screen), `F8`, `F12` |
| Start / stop playback | `Control + Shift + Option + P` | `F13` (Print Screen), `F8`, `F12` |
| Stop playback | `Esc`, `F14` (Scroll Lock), `F15` (Pause) | — |

Hotkeys are global. Mac keyboards have no Pause or Scroll Lock key, so `Esc` stands in for them during playback.

## File formats

* **`.rec`** — a raw sequence of 20-byte little-endian records: `(msg, wparam, lparam, time, hwnd)`. Mouse events store screen coordinates; key events store `wparam = (scan << 8) | vk` and `lparam = scan`.
* **Compiled Windows `.exe`** — the 36,352-byte Windows base program with its `@@@@@` loop count and `$$$$$` speed placeholders patched, PE checksum zeroed, and the events appended. Produced by **Export**, and accepted back by **Open**.
* **Mac replay app** — a `PowerTask.app` whose `Contents/Resources/recording.dat` starts with the `PWRMAC01` header followed by speed, loops and events. PowerTask detects it at launch, replays hidden and exits when done.

## Tech

* **Language** — Rust 2024. One ~6 MB stripped binary, zero runtime dependencies.
* **UI** — eframe 0.38 / egui rendered with OpenGL (glow). Toolbar icons are embedded as a 4× RGBA strip; captions are a 2× pre-rendered texture strip tinted per button. eframe's default fonts are disabled, so the app ships and loads no font files.
* **Input** — Quartz Event Services (`CGEventSourceKeyState`, `CGEventSourceButtonState`, `CGEventPost`, `CGPreflight/Request*EventAccess`) for global capture and synthetic replay. No kernel extensions, no helper daemons.
* **macOS integration** — AppKit via `objc2`: native menu bar, non-blocking `NSAlert` sheets, `NSMenu` settings popup, live Dock icon, and a runtime hook on the app delegate for Finder "Open With". Native save/open panels come from `rfd`.
* **Engine** — 10 ms recording poll, left/right mouse buttons, key-state edge detection, hotkey conflict checks, loop handling, `NSEvent.doubleClickInterval / 2` cooldown after passes with left clicks, fast-forward path at 100×, and synthetic key/button release on stop or quit.
* **Build** — release profile uses `opt-level = 3`, full LTO, one codegen unit, strip and `panic = "abort"`.
* **Tests** — 28 unit tests covering the event codec, validation, end trimming, compiled `.exe` byte compatibility and tamper detection, key tables and scan codes, speed math, settings parsing/clamping and atomic saves, window position validation, CLI arguments, export reports, bundle signing and layout, caption UV mapping and embedded asset dimensions. UI states are additionally captured through the `--capture <dir> <state>` harness.

## Development phases

**Completed**

* [x] Phase 1 - Project skeleton, event model, `.rec` encode/decode and unit tests
* [x] Phase 2 - Native toolbar window with the classic icon artwork, captions, hover/pressed states and compact mode
* [x] Phase 3 - Quartz recording and playback engine with hotkeys, loops, speeds, fast-forward and stop keys
* [x] Phase 4 - Native menu bar, Settings popup, persistent preferences, alerts and file panels
* [x] Phase 5 - Windows `.exe` exporter and macOS standalone replay app export
* [x] Phase 6 - High-resolution app icon on Apple's 824 px grid, live Dock icon, Finder open-documents support
* [x] Phase 7 - Efficiency pass: pre-rendered caption textures, no bundled or runtime fonts, smaller icon asset, `-O3` + full LTO, memory and Dock verification

## License

Apache License 2.0. See [LICENSE](LICENSE).

## Credits

* **egui / eframe / winit / glow** - Immediate-mode UI, windowing and OpenGL rendering.
* **objc2 / block2 / dispatch2** - Rust bindings for AppKit and Grand Central Dispatch.
* **rfd** - Native macOS open/save panels and dialogs.
* **Quartz Event Services** - Global input capture and synthetic event posting.

Built for people who want a tiny, dependable macro recorder on macOS. This will always remain open-source and ad-free!

Made with love by **@fastdemo** <3
