// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The running meter: measure, read the inputs and redraw, until killed.

use crate::app;
use crate::fb::present;
use crate::input::panel::{panel_action, panel_frame_log, panel_led_sync, PanelInput};
use crate::input::touch::TouchInput;
use crate::{make_app, screen, script, HwOpts};

/// Continuous measurement and redraw, like a running meter, until killed (SIGTERM/SIGINT). `--input` and `--function`
/// set the initial state; `--fb` puts it on a framebuffer. Works with simulated or hardware front end.
pub(super) fn live(fb: Option<&str>, input: Option<&str>, function: Option<&str>, hw: HwOpts) {
    let fonts = opendm858_render::Fonts::load();
    let mut app = make_app(hw, Some(app::App::default_state_path()), app::Clock::System);
    if let Some(v) = input.and_then(|v| v.parse::<f64>().ok()) {
        if app.front.is_sim() {
            app.set_input(v);
            app.measure();
        } else {
            eprintln!("opendm858: --input ignored with hardware front end");
        }
    }
    if let Some(f) = function {
        if let Some(a) = crate::script::function_action(f) {
            app.run(a);
        }
    }
    let mut cv = opendm858_render::Canvas::new(screen::W, screen::H);
    let mut touch = TouchInput::open();
    let mut panel = PanelInput::open("/dev/ttyS3");
    let mut panel_led_state: u32 = u32::MAX;
    let mut panel_shift: bool = false;
    let mut panel_single: bool = false;
    let mut panel_last_fn = app.meter.settings().function;
    // Remote commands: init makes /tmp/opendm858-cmd a FIFO, so `echo "key dci" > /tmp/opendm858-cmd`
    // drives the live UI without restarting it (debugging stays in live). Without a FIFO: stdin.
    let cmd_fd = unsafe {
        let p = std::ffi::CString::new("/tmp/opendm858-cmd").unwrap();
        let fd = libc::open(p.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC);
        if fd >= 0 { fd } else { set_nonblock_fd(0); 0 }
    };
    let mut stdin_buf = Vec::new();
    let mut stdin_tmp = [0u8; 512];
    let mut last_draw = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_millis(100))
        .unwrap_or_else(std::time::Instant::now);
    let draw_interval = std::time::Duration::from_millis(50);
    loop {
        app.measure();

        // touch input (poll frequently for responsiveness)
        while let Some((x, y)) = touch.poll() {
            if let Some(a) = screen::hit(&app, x, y) {
                app.run(a);
            } else {
                app.toast = format!("no control at {x},{y}");
            }
        }
        // front-panel MCU input (DM858 /dev/ttyS3, 6-byte frames)
        for f in panel.poll() {
            let msg = panel_frame_log(f);
            eprintln!("opendm858: panel {msg}");
            if let Ok(mut logf) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/opendm858-panel.log") {
                use std::io::Write;
                let _ = writeln!(logf, "panel {msg}");
            }
            if let Some(a) = panel_action(&app, f, &mut panel_shift) {
                if matches!(a, app::Action::Single) {
                    panel_single = true;
                }
                if matches!(a, app::Action::RunHold) && app.meter.is_holding() {
                    panel_single = false;
                }
                app.run(a);
            }
        }
        // best-effort commands from the command channel (non-blocking; a FIFO with no writer
        // simply has nothing this frame and is tried again)
        loop {
            let n = unsafe { libc::read(cmd_fd, stdin_tmp.as_mut_ptr() as *mut _, stdin_tmp.len()) };
            if n > 0 {
                stdin_buf.extend_from_slice(&stdin_tmp[..n as usize]);
            } else {
                break; // EAGAIN, or no writer on the FIFO
            }
        }
        while let Some(pos) = stdin_buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = stdin_buf.drain(..=pos).collect();
            if let Ok(line) = String::from_utf8(line_bytes) {
                let line = line.trim();
                if !line.is_empty() && !line.starts_with('#') {
                    if let Err(e) = script::line(&mut app, &fonts, line) {
                        eprintln!("error: {e}");
                    }
                }
            }
        }

        let cur_fn = app.meter.settings().function;
        if cur_fn != panel_last_fn {
            panel_shift = false;
            panel_single = false;
            panel_last_fn = cur_fn;
        }
        panel_led_sync(&panel, &app, &mut panel_led_state, panel_shift, panel_single);

        let now = std::time::Instant::now();
        if now.duration_since(last_draw) >= draw_interval {
            screen::draw(&app, &mut cv, &fonts);
            if let Some(p) = fb {
                if let Err(e) = present(p, &cv) {
                    eprintln!("opendm858: {p}: {e}");
                }
            }
            last_draw = now;
        }

        // Yield briefly to avoid pegging CPU; keep acquisition latency low (stock-like ~ms cadence).
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn set_nonblock_fd(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}
