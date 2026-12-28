// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The running meter: measure, read the inputs and redraw, until killed.

use crate::app;
use crate::input::panel::{panel_action, panel_frame_log, panel_led_sync, PanelInput};
use crate::input::touch::TouchInput;
use crate::kms::{now_us, Display};
use crate::view::View;
use crate::{make_app, script, serve, HwOpts};
use log::{error, info, warn};
use opendm858_render::Rect;
use std::sync::Arc;

/// Continuous measurement and redraw, like a running meter, until killed (SIGTERM/SIGINT). `--input` and `--function`
/// set the initial state; with `display` it is shown on the panel (`kms`). Works with simulated or hardware front end.
/// With `OPEN_DM_UI_STATS=1` it reports its drawing every 5 s. `crashed`: what happened to the program before this one,
/// when the guard started it again (guard.rs).
pub(super) fn live(display: bool, input: Option<&str>, function: Option<&str>, hw: HwOpts, crashed: Option<String>) {
    let started = std::time::Instant::now();
    let mut display = display.then(|| Display::open(None)).and_then(|d| match d {
        Ok(d) => Some(d),
        Err(e) => {
            error!("display: {e}");
            None
        }
    });
    let mut stats =
        std::env::var("OPEN_DM_UI_STATS").is_ok_and(|v| v == "1").then(|| Stats::new(0, Default::default()));
    let mut first_frame = true;
    let scpi_cfg = crate::scpi::config(hw.scpi.as_deref(), hw.vxi11.as_deref(), true);
    let mut app = make_app(hw, Some(app::App::default_state_path()), app::Clock::System);
    app.timesync = Some(crate::timesync::TimeSync::start());
    app.timebase = Some(crate::timebase::Timebase::start(&app::App::default_state_path(), &app.cal.in_force));
    // the USB socket is the meter's: with the simulated front end (a PC) nothing is mounted or looked for
    if !app.meter.is_sim() {
        app.usb = app::Usb::watch();
        // and so is the network: the wire follows the cable between the meter's socket and a USB adapter's
        app.watch_wire();
        app.watch_wifi();
    }
    if let Some(what) = crashed {
        app.note(app::Severity::Error, format!("The meter's program {what} and was started again"), None);
    }
    // the curtain's sheet moves on the running meter (a script has it open or shut in one step)
    app.animate = true;
    let mut view = crate::make_view(&mut app, false);
    // The meter's screen in a browser on the network, from the start: anyone on the network may watch it, and System >
    // Remote control lets the browser use it (touches, commands, uploads). OPEN_DM_REMOTE_ADDR moves the server.
    let remote = Arc::new(serve::Shared::new());
    let remote_addr = std::env::var("OPEN_DM_REMOTE_ADDR").unwrap_or_else(|_| "0.0.0.0:80".to_string());
    // programs drive the meter over the network (SCPI on the socket, VXI-11), while the settings have it on
    let web_port = remote_addr.rsplit(':').next().and_then(|p| p.parse::<u16>().ok());
    let mut scpi = crate::scpi::Scpi::new(scpi_cfg, &app, web_port);
    let mut lxi_at = std::time::Instant::now() - std::time::Duration::from_secs(10);
    let remote_running = match serve::start_server(&remote_addr, Arc::clone(&remote)) {
        Ok(()) => {
            info!("the screen at http://{remote_addr}/");
            true
        }
        Err(e) => {
            error!("remote screen: {e}");
            false
        }
    };
    if let Some(v) = input.and_then(|v| v.parse::<f64>().ok()) {
        if app.meter.is_sim() {
            app.set_input(v);
            app.measure();
        } else {
            warn!("--input ignored with hardware front end");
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
    // SAFETY: a C string literal for the path; the descriptor it gives is kept for the process's life
    let fd = unsafe { libc::open(c"/tmp/opendm858-cmd".as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    let cmd_fd = if fd >= 0 {
        fd
    } else {
        crate::sys::set_nonblocking(0);
        0
    };
    let mut stdin_buf = Vec::new();
    let mut stdin_tmp = [0u8; 512];
    // The display paces the screen. What the measurements change is shown every PACE vblanks (19.9 frames a second
    // at the panel's 79.75 Hz, plenty for readings, and the drawing shares this thread with them), counted from the
    // vblank the last frame landed on: the frame is drawn a vblank after that, held, and flipped in just after the
    // vblank before its slot, so frames that take 15 or 30 ms to draw land alike. What the user does is drawn and
    // shown at once (the next vblank), and the count starts again from there. Without a display (a PC), the same
    // pace on a nominal 12.5 ms.
    const PACE: u64 = 4;
    // The section under the reading - the chart with its scales and marks, the statistics, the count - has a pace of
    // its own: every SECTION-th of those frames, ten a second. A chart is the most there is to draw and costs the
    // same however little its readings moved; ten a second moves a minute's trend a column or two at a time, and
    // no count or statistic is read faster. What the user does is drawn at once, the section with it.
    const SECTION: u32 = 2;
    let mut since_section = SECTION;
    let period = display.as_ref().map_or(12_500, |d| d.period_us());
    let mut grid = now_us(); // the vblank the last frame landed on (or its slot, when nothing changed)
    let mut drawn_for = 0u64; // the slot the last paced frame was drawn for
    let mut held: Vec<Rect> = Vec::new(); // drawn, not shown yet
    let mut held_at = 0u64; // when the held frame is flipped in
    let mut held_draw = std::time::Duration::ZERO;
    let mut held_draw_cpu = std::time::Duration::ZERO; // the loop thread's own CPU in the drawing
                                                       // The bar is not paced: when its conversion changes it is drawn alone and flipped in at the next vblank, with a
                                                       // frame held for its slot if there is one, and never waits for a flip on its way. Its own flips leave the pace be.
    let mut bar_drawn = None; // the bar's conversion last drawn
    let mut held_bar_only = false; // what is held is the bar alone
    let mut flipped_bar_only = false; // so was the last flip
    let mut landed_at = 0u64;
    // The read-out's busy pattern is not paced either: a step that comes is drawn at once, as what the user does is.
    // A step stands a whole number of the display's frames, the number closest to the pattern's own step, so that
    // every step stands as long as the others (100 ms: eight of the panel's, at 79.75 Hz)
    if display.is_some() {
        let frames = (app::BUSY_STEP.as_micros() as f64 / period as f64).round().max(1.0) as u64;
        app.busy_step_ns = frames * period * 1000;
    }
    let mut busy_drawn = None; // the busy pattern's step last drawn
    loop {
        app.measure_readings();
        let mut user = false;

        // touch input (poll frequently for responsiveness): every finger's steps since the last turn, together
        // (a finger that has the curtain's sheet moves the sheet alone: its frames are its own, below)
        let mut sheet = false;
        let fingers = touch.poll_touches();
        if !fingers.is_empty() {
            let held = app.curtain_held();
            view.touches(&mut app, &fingers);
            if held && app.curtain_held() {
                sheet = true;
            } else {
                user = true;
            }
        }
        // front-panel MCU input (DM858 /dev/ttyS3, 6-byte frames)
        for f in panel.poll() {
            let msg = panel_frame_log(f);
            info!("panel {msg}");
            if let Ok(mut logf) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/opendm858-panel.log")
            {
                use std::io::Write;
                let _ = writeln!(logf, "panel {msg}");
            }
            user = true;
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
            let n = crate::sys::read_now(cmd_fd, &mut stdin_tmp);
            if n > 0 {
                stdin_buf.extend_from_slice(&stdin_tmp[..n]);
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
                        warn!("{e}");
                    }
                    user = true;
                }
            }
        }

        // the network workers' answers (Apply, the WiFi scan) and the fresh link lamps
        app.poll_net();
        // the look for a newer release after the start, once the network and the clock are up
        app.start_ota_check();

        // the browser's touches and commands go the same way as the panel's and the FIFO's, while the meter allows them
        remote.set_control(app.remote_access.control);
        app.remote_access.viewers = remote.viewers();
        app.remote_access.controller = remote.controller();
        remote.set_export(app.meter.memory(), app.meter.now_ns(), app.utc_offset_min);
        let fingers = remote.drain_touches();
        if !fingers.is_empty() {
            let held = app.curtain_held();
            view.touches(&mut app, &fingers);
            if held && app.curtain_held() {
                sheet = true;
            } else {
                user = true;
            }
        }
        for (line, reply) in remote.drain_cmds() {
            let answer = match script::line(&mut app, &mut view, &line) {
                Ok(()) => String::new(),
                Err(e) => e,
            };
            let _ = reply.send(answer);
            user = true;
        }

        // what programs sent over the network, run on the meter as its own controls would
        scpi.turn(&mut app, Some((view.frame_words(), crate::ui::layout::W as usize)));
        // the LXI identification the web server gives, current to a second (a DHCP lease, a Wi-Fi network)
        if remote_running && lxi_at.elapsed() >= std::time::Duration::from_secs(1) {
            lxi_at = std::time::Instant::now();
            remote.set_lxi(app.lxi_identification());
            remote.set_stick(app.files_root());
        }

        let cur_fn = app.meter.settings().function;
        if cur_fn != panel_last_fn {
            panel_shift = false;
            panel_single = false;
            panel_last_fn = cur_fn;
        }
        panel_led_sync(&panel, &app, &mut panel_led_state, panel_shift, panel_single);
        // the power menu cancelled: the controller stops the switch-off the power key started
        if app.take_power_cancel() {
            panel.cancel_power_off();
        }

        // the pace follows the frames that land, and moves on by itself while nothing changes
        if let Some(l) = display.as_mut().and_then(|d| d.landed()) {
            if l != landed_at {
                landed_at = l;
                if !flipped_bar_only {
                    grid = grid.max(l);
                }
            }
        }
        let now = now_us();
        while held.is_empty() && now > grid + (PACE + 1) * period {
            grid += PACE * period;
        }
        let slot = grid + PACE * period;
        // a list still gliding after a flick: a frame at every vblank until it stops (drawn when the last one is shown)
        if view.animating() && held.is_empty() && display.as_mut().is_none_or(|d| !d.flip_pending()) {
            user = true;
        }
        // a step of the read-out's busy pattern: its cell changed, nothing else - drawn at once without the section,
        // which keeps its own pace
        let busy = app.busy_step();
        let busy_step = busy != busy_drawn && display.as_mut().is_none_or(|d| !d.flip_pending());
        if busy_step {
            busy_drawn = busy;
        }
        let paced = held.is_empty() && drawn_for != slot && now >= grid + period;
        if user || busy_step || paced {
            let t = std::time::Instant::now();
            let c = crate::sys::thread_cpu();
            if user || paced {
                since_section += 1;
            }
            let (rects, frame) = if user || (paced && since_section >= SECTION) {
                since_section = 0;
                view.frame(&app)
            } else {
                view.frame_between(&app)
            };
            if rects.is_empty() {
                // nothing changed (a still page drawn again at its pace): no frame to show, so no frame's time
                if let Some(s) = stats.as_mut() {
                    s.empty(t.elapsed());
                }
            } else {
                held_draw += t.elapsed();
                held_draw_cpu += crate::sys::thread_cpu() - c;
            }
            // the same changes for the browsers on the network, kept only while one watches
            if remote_running {
                let t = std::time::Instant::now();
                remote.drawn(&rects, frame, crate::ui::layout::W as usize);
                if let Some(s) = stats.as_mut() {
                    s.remote(t.elapsed());
                }
            }
            held.extend_from_slice(&rects);
            held_bar_only = false;
            if !user && !busy_step {
                drawn_for = slot;
                held_at = slot - period + 1500;
            } else if !user {
                // a busy step is shown at once (with a frame held for its slot, if there is one)
                if paced {
                    drawn_for = slot;
                }
                held_at = 0;
            }
            // a screenshot was asked for: this frame is it (the curtain it was asked from has closed in it)
            if app.take_shot() {
                app.save_shot(view.frame_words().to_vec(), crate::ui::layout::W as usize);
            }
        }
        // The curtain's sheet under a finger, or on its way by itself, is not paced either: where it is now is drawn
        // alone, at every vblank, and like the bar's its flips leave the pace be - the reading and the section go on
        // at theirs under it.
        if (sheet || app.curtain_moving()) && !user && display.as_mut().is_none_or(|d| !d.flip_pending()) {
            let t = std::time::Instant::now();
            let c = crate::sys::thread_cpu();
            let (rects, frame) = view.sheet_frame(&app);
            if rects.is_empty() {
                if let Some(s) = stats.as_mut() {
                    s.empty(t.elapsed());
                }
            } else {
                held_draw += t.elapsed();
                held_draw_cpu += crate::sys::thread_cpu() - c;
                if remote_running {
                    remote.drawn(&rects, frame, crate::ui::layout::W as usize);
                }
                if held.is_empty() {
                    held_bar_only = true;
                }
                held.extend_from_slice(&rects);
                held_at = 0;
            }
        }
        if display.as_mut().is_none_or(|d| !d.flip_pending()) {
            app.take_bar();
        }
        if app.bar != bar_drawn && display.as_mut().is_none_or(|d| !d.flip_pending()) {
            bar_drawn = app.bar;
            let t = std::time::Instant::now();
            let c = crate::sys::thread_cpu();
            let (rects, frame) = view.bar_frame(&app);
            if rects.is_empty() {
                if let Some(s) = stats.as_mut() {
                    s.empty(t.elapsed());
                }
            } else {
                held_draw += t.elapsed();
                held_draw_cpu += crate::sys::thread_cpu() - c;
                if remote_running {
                    remote.drawn(&rects, frame, crate::ui::layout::W as usize);
                }
                if held.is_empty() {
                    held_bar_only = true;
                }
                held.extend_from_slice(&rects);
                held_at = 0;
            }
        }
        if !held.is_empty() && (user || now_us() >= held_at) && display.as_mut().is_none_or(|d| !d.flip_pending()) {
            let t = std::time::Instant::now();
            if let Some(d) = display.as_mut() {
                if let Err(e) = d.present(view.frame_words(), crate::ui::layout::W as usize, &held) {
                    error!("display: {e}");
                }
            }
            if first_frame {
                info!("first frame {} ms after start", started.elapsed().as_millis());
                first_frame = false;
            }
            if let Some(s) = stats.as_mut() {
                let pixels = held.iter().map(|r| (r.w * r.h) as u64).sum();
                s.add(held_draw, held_draw_cpu, held_draw + t.elapsed(), pixels, || Snapshot {
                    readings: app.readings,
                    enc: remote.encoder_load(),
                    soc_c: app.sys.temp_c,
                    cpu_mhz: crate::sysinfo::cpu_mhz(std::path::Path::new("/sys/devices/system/cpu")),
                });
            }
            flipped_bar_only = held_bar_only;
            held.clear();
            held_bar_only = false;
            held_draw = std::time::Duration::ZERO;
            held_draw_cpu = std::time::Duration::ZERO;
        }

        // a browser that is new or too far behind gets the whole screen as last drawn (no drawing of its own)
        if remote_running && remote.wants_whole() {
            let t = std::time::Instant::now();
            remote.whole(view.frame_words(), crate::ui::layout::W as usize);
            if let Some(s) = stats.as_mut() {
                s.whole(t.elapsed());
            }
        }

        // Yield briefly to avoid pegging CPU; keep acquisition latency low (stock-like ~ms cadence).
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// What the live loop's drawing costs, reported every 5 s: frames, the time to draw one (and, for the slowest, the
/// CPU the loop thread spent on it: the rest it was not running) and to copy it to the framebuffer, the draws that
/// changed nothing (a still page drawn again at its pace: no frame, so in no frame's time), the pixels drawn,
/// what the loop spent on the Remote UI and what the encoder thread did, the loop thread's context switches, the CPU
/// the whole process used, and the SoC's temperature and fastest core clock (what a draw time depends on besides the
/// screen).
struct Stats {
    since: std::time::Instant,
    cpu: std::time::Duration,
    /// the readings and the encoder thread's work at the window's start
    readings: u64,
    enc: serve::EncoderLoad,
    switches: (libc::c_long, libc::c_long),
    frames: u32,
    changed: u32,
    /// frames that drew the whole screen
    screens: u32,
    draw: std::time::Duration,
    draw_max: std::time::Duration,
    draw_max_cpu: std::time::Duration,
    total: std::time::Duration,
    pixels: u64,
    remote: std::time::Duration,
    remote_max: std::time::Duration,
    wholes: u32,
    whole_max: std::time::Duration,
    /// draws that changed nothing
    empty: u32,
    empty_draw: std::time::Duration,
}

impl Stats {
    fn new(readings: u64, enc: serve::EncoderLoad) -> Self {
        Self {
            since: std::time::Instant::now(),
            cpu: crate::sys::cpu_time(),
            readings,
            enc,
            switches: crate::sys::thread_switches(),
            frames: 0,
            changed: 0,
            screens: 0,
            draw: Default::default(),
            draw_max: Default::default(),
            draw_max_cpu: Default::default(),
            total: Default::default(),
            pixels: 0,
            remote: Default::default(),
            remote_max: Default::default(),
            wholes: 0,
            whole_max: Default::default(),
            empty: 0,
            empty_draw: Default::default(),
        }
    }

    /// A draw that changed nothing: no frame of its own, its time counted apart.
    fn empty(&mut self, t: std::time::Duration) {
        self.empty += 1;
        self.empty_draw += t;
    }

    fn remote(&mut self, t: std::time::Duration) {
        self.remote += t;
        self.remote_max = self.remote_max.max(t);
    }

    fn whole(&mut self, t: std::time::Duration) {
        self.wholes += 1;
        self.whole_max = self.whole_max.max(t);
    }

    fn add(
        &mut self,
        draw: std::time::Duration,
        draw_cpu: std::time::Duration,
        total: std::time::Duration,
        pixels: u64,
        now: impl FnOnce() -> Snapshot,
    ) {
        self.frames += 1;
        self.changed += u32::from(pixels > 0);
        self.screens += u32::from(pixels >= (crate::ui::layout::W * crate::ui::layout::H) as u64);
        self.draw += draw;
        if draw > self.draw_max {
            self.draw_max = draw;
            self.draw_max_cpu = draw_cpu;
        }
        self.total += total;
        self.pixels += pixels;
        let wall = self.since.elapsed();
        if wall.as_secs() >= 5 {
            let Snapshot { readings, enc, soc_c, cpu_mhz } = now();
            let cpu = crate::sys::cpu_time() - self.cpu;
            let (vol, invol) = crate::sys::thread_switches();
            let n = self.frames.max(1);
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            info!(
                "ui {} frames ({} changed, {} whole screens) in {:.1} s, {:.1} readings/s: draw avg {:.2} ms max {:.2} ms ({:.2} ms on cpu), \
                 with copy avg {:.2} ms, {} empty draws avg {:.2} ms, {} px/frame, \
                 remote avg {:.2} max {:.2} ms, {} wholes max {:.2} ms, \
                 encoder {} encoded {} skipped {} wholes cpu {:.1}%, switches {}+{} forced, cpu {:.0}%, soc {}, clock {}",
                self.frames,
                self.changed,
                self.screens,
                wall.as_secs_f64(),
                (readings - self.readings) as f64 / wall.as_secs_f64(),
                ms(self.draw) / n as f64,
                ms(self.draw_max),
                ms(self.draw_max_cpu),
                ms(self.total) / n as f64,
                self.empty,
                ms(self.empty_draw) / f64::from(self.empty.max(1)),
                self.pixels / n as u64,
                ms(self.remote) / n as f64,
                ms(self.remote_max),
                self.wholes,
                ms(self.whole_max),
                enc.encoded - self.enc.encoded,
                enc.skipped - self.enc.skipped,
                enc.wholes - self.enc.wholes,
                (enc.cpu.saturating_sub(self.enc.cpu)).as_secs_f64() * 100.0 / wall.as_secs_f64(),
                vol.wrapping_sub(self.switches.0),
                invol.wrapping_sub(self.switches.1),
                cpu.as_secs_f64() * 100.0 / wall.as_secs_f64(),
                soc_c.map_or_else(|| "-".to_string(), |c| format!("{c:.1} C")),
                if cpu_mhz > 0 { format!("{cpu_mhz} MHz") } else { "-".to_string() },
            );
            *self = Self::new(readings, enc);
        }
    }
}

/// What the statistics read only when they report: the readings so far, the encoder thread's work, the SoC
/// temperature (the last warm-up sample) and the fastest core's clock.
struct Snapshot {
    /// the readings the main meter produced so far
    readings: u64,
    enc: serve::EncoderLoad,
    soc_c: Option<f64>,
    cpu_mhz: u32,
}
