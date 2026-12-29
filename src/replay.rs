use std::time::{Duration, Instant};

use crate::input::{self, SynthState};
use crate::macos;
use crate::model::{WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP};
use crate::recording::CompiledRecording;

fn stop_requested(synth: &SynthState) -> bool {
    input::stop_key_pressed(synth.synthetic_key_down(0x35))
}

fn sleep_interruptible(ms: u64, synth: &SynthState) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    loop {
        if stop_requested(synth) {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(4)));
    }
}

/// Runs a compiled standalone recording without showing any window, mirroring
/// the hidden replay loop of a TinyTask-compiled Windows executable.
pub fn run_compiled_replay(rec: &CompiledRecording) -> i32 {
    if rec.events.is_empty() {
        return 0;
    }
    if std::env::var_os("POWERTASK_SKIP_PERMISSIONS").is_none() {
        let mut post = input::post_access();
        if !post {
            let (p, _l) = input::request_permissions(true);
            post = p || input::post_access();
        }
        if !post {
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("PowerTask")
                .set_description(
                    "This compiled recording needs Accessibility permission to replay input.\n\nEnable it in System Settings > Privacy & Security > Accessibility, then open this app again.",
                )
                .show();
            return 2;
        }
    }

    let mut synth = SynthState::new();
    let loops = rec.loops.max(1);
    let speed = rec.speed;
    'outer: for _ in 0..loops {
        if stop_requested(&synth) {
            break;
        }
        synth.release_synthetic();
        // The original starts the first playback timer 25 ms after the command.
        sleep_interruptible(25, &synth);
        if stop_requested(&synth) {
            break;
        }
        let len = rec.events.len();
        let mut idx = 0usize;
        let mut left_click = false;
        let mut last_left_down = false;
        while idx < len {
            if stop_requested(&synth) {
                break 'outer;
            }
            let ev = rec.events[idx];
            if synth.replay_event(&ev) {
                left_click = true;
            }
            match ev.msg {
                WM_LBUTTONDOWN => last_left_down = true,
                WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => last_left_down = false,
                _ => {}
            }
            idx += 1;
            if idx >= len || rec.events[idx].msg == 0 {
                break;
            }
            let delay: u64;
            if speed < 100 {
                let delta = rec.events[idx].time.wrapping_sub(rec.events[idx - 1].time);
                delay = input::adjusted_delay_ms(delta, speed) as u64;
            } else {
                let mut moved = false;
                while !last_left_down && idx < len && rec.events[idx].msg == WM_MOUSEMOVE {
                    let ev = rec.events[idx];
                    let next_is_move = rec
                        .events
                        .get(idx + 1)
                        .map(|e| e.msg == WM_MOUSEMOVE)
                        .unwrap_or(false);
                    if idx % 6 == 0 || !next_is_move {
                        synth.post_mouse_move(ev.mouse_x() as f64, ev.mouse_y() as f64);
                        std::thread::sleep(Duration::from_millis(1));
                        moved = true;
                    }
                    idx += 1;
                }
                delay = if moved { 75 } else { 1 };
            }
            sleep_interruptible(delay, &synth);
            if stop_requested(&synth) {
                break 'outer;
            }
        }
        if left_click {
            sleep_interruptible(macos::double_click_cooldown().as_millis() as u64, &synth);
        }
    }
    synth.release_synthetic();
    0
}
