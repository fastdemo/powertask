<img src="assets/AppIcon.png" alt="PowerTask icon" width="128" height="128" />

# PowerTask

A tiny, native macOS macro recorder written in Rust, forked from TinyTask 1.77. Record mouse and keyboard input, replay it as many times as you like, and export standalone programs that run with one double-click.

**Download:** [`PowerTask.app`](PowerTask.app) (Apple Silicon, macOS 11 or later). Clone or download this repo, double-click `PowerTask.app`, and it just runs. No installer, no account, no telemetry.

## Preview

<img src="img/powertask-preview.png" alt="PowerTask preview" width="880" />

## Highlights

* **Record anything** - Click the blue **Rec** button (or press `Control + Shift + Option + R`) and PowerTask captures mouse moves, clicks and keystrokes with the same 10 ms polling loop TinyTask uses.
* **Play it back** - Replay once, N times, or continuously. Speeds: `½×`, `1×`, `2×`, `100×` fast-forward, or any custom multiplier from 1× to 1000×.
* **Instant stop** - Press `Esc` (or `F14` / `F15` on PC keyboards) to stop a playback mid-loop. A recorded `Esc` inside your macro never stops itself.
* **Real TinyTask files** - Reads and writes TinyTask 1.77 `.rec` files (20-byte event records, scan-code key encoding) and imports recordings embedded in compiled TinyTask `.exe` programs.
* **Export a TinyTask program** - Builds a standalone Windows `.exe` that is byte-compatible with TinyTask 1.77's own compiler, ready to run on any Windows PC.
* **Export a Mac app** - Builds a standalone replay `PowerTask.app` with its own icon, name and bundle ID. Double-click it and the macro runs, then the app quits.
* **Native macOS look and feel** - Real title bar, native menu bar (Edit / File / Macro / Window / Help), native sheets, a native Settings menu, San Francisco captions, Retina toolbar artwork from the original TinyTask, and a high-resolution app icon on Apple's standard macOS icon grid.
* **Finder integration** - Double-click `.rec` files (or drop them onto the Dock icon) to open them straight in PowerTask.
* **Remembers everything** - Speed, loops, hotkeys, always-on-top, button labels and window position are saved to `PowerTask.ini`.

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
cargo test                        # 25 unit tests
```

The app icon is generated from the original Icon Composer source (needs Pillow + numpy + `iconutil`):

```bash
python3 scripts/make_icon.py      # -> assets/AppIcon.png + assets/AppIcon.icns
```

## Usage

1. **Record** — press **Rec**, do your thing, then press **Rec** again (or use the hotkey). The click on PowerTask's own Rec button is trimmed from the recording automatically, just like TinyTask.
2. **Play** — press **Play**. Press **Play** again, or `Esc`, to stop. The title bar shows elapsed time and loop count: `00:06 (1/1)`.
3. **Open / Save** — use the **Open** and **Save** buttons, the File menu, `⌘O` / `⌘S`, or open `.rec` files directly from Finder. `PowerTask file.rec` works from Terminal too.
4. **Export** — the **Export** button (or `⌘E`) writes a standalone Windows TinyTask `.exe`. **File → Export as Mac App…** (`⇧⌘E`) writes a standalone macOS replay app.
5. **Settings** — click **Settings** or press `⌘,` to open the TinyTask-style settings menu: playback speeds, custom speed, continuous playback, playback loops, recording/playback hotkeys, always on top, show labels, website and about.

### Hotkeys

| Action | Default | Other options |
| ------ | ------- | ------------- |
| Start / stop recording | `Control + Shift + Option + R` | `F13` (Print Screen), `F8`, `F12` |
| Start / stop playback | `Control + Shift + Option + P` | `F13` (Print Screen), `F8`, `F12` |
| Stop playback | `Esc`, `F14` (Scroll Lock), `F15` (Pause) | — |

Hotkeys are global. Mac keyboards have no Pause or Scroll Lock key, so `Esc` stands in for them during playback.

## File formats

* **`.rec`** — a raw sequence of 20-byte little-endian records: `(msg, wparam, lparam, time, hwnd)`. Mouse events store screen coordinates; key events store `wparam = (scan << 8) | vk` and `lparam = scan`, exactly like TinyTask 1.77.
* **Compiled TinyTask `.exe`** — the 36,352-byte TinyTask 1.77 executable with its `@@@@@` loop count and `$$$$$` speed placeholders patched, PE checksum zeroed, and the events appended. Produced by **Export**, and accepted back by **Open**.
* **Mac replay app** — a `PowerTask.app` whose `Contents/Resources/recording.dat` starts with the `PWRMAC01` header followed by speed, loops and events. PowerTask detects it at launch, replays hidden and exits when done.

## Tech

* **Language** — Rust 2024. One ~6.8 MB stripped binary, zero runtime dependencies.
* **UI** — eframe 0.38 / egui rendered with OpenGL (glow). The original TinyTask 1.77 toolbar artwork is embedded as a 4× RGBA strip, so icons stay sharp on Retina displays.
* **Input** — Quartz Event Services (`CGEventSourceKeyState`, `CGEventSourceButtonState`, `CGEventPost`, `CGPreflight/Request*EventAccess`) for global capture and synthetic replay. No kernel extensions, no helper daemons.
* **macOS integration** — AppKit via `objc2`: native menu bar, non-blocking `NSAlert` sheets, `NSMenu` settings popup, Dock icon from the embedded `.icns`, and a runtime hook on the app delegate for Finder "Open With". Native save/open panels come from `rfd`.
* **Engine** — a faithful port of TinyTask 1.77's timing and edge cases: 10 ms recording poll, left/right mouse buttons, skipping `VK_LSHIFT` (0xA0) like the original, hotkey conflicts, loop handling, `GetDoubleClickTime() / 2` cooldown after passes with left clicks, and the fast-forward path at 100×.
* **Tests** — 25 unit tests covering the event codec, TinyTask validation, end trimming, compiled `.exe` byte compatibility and tamper detection, key tables and scan codes, speed math, settings parsing/clamping and atomic saves, window position validation, CLI arguments, export reports and bundle layout. UI states are additionally captured through the `--capture <dir> <state>` harness.

## Development phases

**Completed**

* [x] Phase 1 - Project skeleton, event model, `.rec` encode/decode and unit tests
* [x] Phase 2 - Native toolbar window with original TinyTask artwork, captions, hover/pressed states and compact mode
* [x] Phase 3 - Quartz recording and playback engine with hotkeys, loops, speeds, fast-forward and stop keys
* [x] Phase 4 - Native menu bar, Settings popup, persistent preferences, alerts and file panels
* [x] Phase 5 - TinyTask `.exe` compiler compatibility and macOS standalone replay app export
* [x] Phase 6 - High-resolution app icon on Apple's 824 px grid, Finder open-documents support, safety fixes and final QA

## License

Apache License 2.0. See [LICENSE](LICENSE).

## Credits

* **TinyTask** (`tinytask.net`, © 2019) - The original Windows macro recorder. PowerTask is an independent macOS reimplementation that keeps its behavior, file formats and artwork alive.
* **egui / eframe / winit / glow** - Immediate-mode UI, windowing and OpenGL rendering.
* **objc2 / block2 / dispatch2** - Safe-ish Rust bindings for AppKit and Grand Central Dispatch.
* **rfd** - Native macOS open/save panels and dialogs.
* **Quartz Event Services** - Global input capture and synthetic event posting.

Built for people who want a tiny, dependable macro recorder on macOS. This will always remain open-source and ad-free!

Made with love by **@fastdemo** <3
