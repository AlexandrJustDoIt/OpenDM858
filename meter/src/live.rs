// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The running meter: measure, read the inputs and redraw, until killed.

use crate::app;
use crate::fb::Framebuffer;
use crate::input::panel::{panel_action, panel_frame_log, panel_led_sync, PanelInput};
use crate::input::touch::TouchInput;
use crate::view::View;
use crate::{make_app, script, serve, HwOpts};
use opendm858_render::png::png_of;
use std::sync::Arc;

/// Continuous measurement and redraw, like a running meter, until killed (SIGTERM/SIGINT). `--input` and `--function`
/// set the initial state; `--fb` puts it on a framebuffer. Works with simulated or hardware front end. With
/// `OPEN_DM_UI_STATS=1` it reports its drawing every 5 s.
pub(super) fn live(fb: Option<&str>, input: Option<&str>, function: Option<&str>, hw: HwOpts) {
    let started = std::time::Instant::now();
    let mut fb = fb.and_then(|p| match Framebuffer::open(p) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("opendm858: {p}: {e}");
            None
        }
    });
    let mut stats = std::env::var("OPEN_DM_UI_STATS").is_ok_and(|v| v == "1").then(Stats::new);
    let mut first_frame = true;
    let mut app = make_app(hw, Some(app::App::default_state_path()), app::Clock::System);
    let mut view = crate::make_view(&mut app, false);
    // the remote UI (System > Remote UI): a browser gets this meter's screen and a finger on it
    let remote = Arc::new(serve::Shared::new());
    let mut remote_tried = false;
    let mut remote_running = false;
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
        for t in touch.poll_touches() {
            view.touch(&mut app, t);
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
                    if let Err(e) = script::line(&mut app, &mut view, line) {
                        eprintln!("error: {e}");
                    }
                }
            }
        }

        // the network workers' answers (Apply, the WiFi scan) and the fresh link lamps
        app.poll_net();

        // the remote UI: the server starts on the first tick Remote UI is on; the browser's touches and
        // commands go the same way as the panel's and the FIFO's
        if app.remote_on && !remote_tried {
            remote_tried = true;
            let addr = std::env::var("OPEN_DM_REMOTE_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
            match serve::start_server(&addr, Arc::clone(&remote)) {
                Ok(()) => {
                    remote_running = true;
                    eprintln!("opendm858: remote UI at http://{addr}/");
                }
                Err(e) => {
                    eprintln!("opendm858: remote UI: {e}");
                    app.toast = format!("Remote UI: {e}");
                }
            }
        }
        remote.set_on(app.remote_on && remote_running);
        for t in remote.drain_touches() {
            view.touch(&mut app, t);
        }
        for (line, reply) in remote.drain_cmds() {
            let answer = match script::line(&mut app, &mut view, &line) {
                Ok(()) => String::new(),
                Err(e) => e,
            };
            let _ = reply.send(answer);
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
            let (rects, frame) = view.frame(&app);
            let drawn = now.elapsed();
            if let Some(fb) = fb.as_mut() {
                fb.write_rects(frame, &rects);
            }
            if first_frame {
                eprintln!("opendm858: first frame {} ms after start", started.elapsed().as_millis());
                first_frame = false;
            }
            if let Some(s) = stats.as_mut() {
                s.add(drawn, now.elapsed(), rects.iter().map(|r| (r.w * r.h) as u64).sum());
            }
            last_draw = now;
        }

        // the browser's frame (System > Remote UI): only encoded when a poll is waiting for one
        if remote_running && remote.needs_frame() {
            remote.push_frame(png_of(view.canvas(&app)));
        }

        // Yield briefly to avoid pegging CPU; keep acquisition latency low (stock-like ~ms cadence).
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// What the live loop's drawing costs, reported every 5 s: frames, the time to draw one and to copy it to the
/// framebuffer, the pixels drawn, and the CPU the whole process used over the period.
struct Stats {
    since: std::time::Instant,
    cpu: std::time::Duration,
    frames: u32,
    changed: u32,
    draw: std::time::Duration,
    draw_max: std::time::Duration,
    total: std::time::Duration,
    pixels: u64,
}

impl Stats {
    fn new() -> Self {
        Self {
            since: std::time::Instant::now(),
            cpu: cpu_time(),
            frames: 0,
            changed: 0,
            draw: Default::default(),
            draw_max: Default::default(),
            total: Default::default(),
            pixels: 0,
        }
    }

    fn add(&mut self, draw: std::time::Duration, total: std::time::Duration, pixels: u64) {
        self.frames += 1;
        self.changed += u32::from(pixels > 0);
        self.draw += draw;
        self.draw_max = self.draw_max.max(draw);
        self.total += total;
        self.pixels += pixels;
        let wall = self.since.elapsed();
        if wall.as_secs() >= 5 {
            let cpu = cpu_time() - self.cpu;
            let n = self.frames.max(1);
            eprintln!(
                "opendm858: ui {} frames ({} changed) in {:.1} s: draw avg {:.2} ms max {:.2} ms, with copy avg {:.2} ms, \
                 {} px/frame, cpu {:.0}%",
                self.frames,
                self.changed,
                wall.as_secs_f64(),
                self.draw.as_secs_f64() * 1e3 / n as f64,
                self.draw_max.as_secs_f64() * 1e3,
                self.total.as_secs_f64() * 1e3 / n as f64,
                self.pixels / n as u64,
                cpu.as_secs_f64() * 100.0 / wall.as_secs_f64(),
            );
            *self = Self::new();
        }
    }
}

/// The CPU time this process has used, user and system.
fn cpu_time() -> std::time::Duration {
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let tv = |t: libc::timeval| std::time::Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

fn set_nonblock_fd(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}
