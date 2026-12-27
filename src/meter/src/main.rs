// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! opendm858: the DM858 meter screen (1024 x 600), drawn with Slint (ui/*.slint, src/ui).
//!
//! ```text
//!   opendm858 --script FILE     run a test script headless (see src/script.rs); exit 1 on the first failed check
//!   opendm858 --shot FILE.png   write the start screen as PNG and exit
//!   opendm858 --display-test    colour bands on the panel (red, green, blue, white), to check the colour order
//!   opendm858 --repl [--display]  commands from stdin
//!   opendm858 --serve [ADDR]    the running meter in a web browser (default 127.0.0.1:8080): the screen as PNG,
//!                               the mouse as the touch screen, a command box for script lines (src/serve.rs)
//!   opendm858 --update-check [--channel stable|rc|beta] [--download]   the release this meter would be offered on
//!                               GitHub, and with --download its update fetched and checked into /tmp (src/ota.rs)
//!   opendm858 --live [--display] [--input V] [--function NAME]   the running meter, what the meter's init starts:
//!                               measures, reads the panel and the touch screen, takes script lines on the command
//!                               FIFO, and with --display draws on the display at its refresh (src/live.rs)
//!   opendm858 --ui-bench        the UI's drawing timed on this machine
//!   opendm858 --hy3131-probe [--spidev DEV] [--len N] [--count N]   raw reads of the converter, for bring-up
//! ```
//!
//! The front end is simulated unless `--device /dev/spidevN.M` (or OPEN_DM_DEVICE) names the converter's SPI
//! device; the converter's registers and the relays' 595 latch are only written with `--actuate-hy3131` and
//! `--actuate-595` (OPEN_DM_ACTUATE_HY3131, OPEN_DM_ACTUATE_595), as the meter's init gives them.
//!
//! `--live` and `--serve` answer SCPI over the network (src/scpi.rs): `--scpi ADDR` moves the socket (the meter's
//! default every address on 5025, a PC's 127.0.0.1:5025; `off`: no SCPI), `--vxi11 PORT` puts VXI-11's portmapper on
//! a port of its own (the meter's 111; on a PC none, as 111 is root's; `off`: no VXI-11). OPEN_DM_SCPI and
//! OPEN_DM_VXI11 say the same where the command line cannot (the meter's init).
//!
//! With the relays, `--live` runs as two processes, the program and the guard that takes the current off the small
//! shunts when the program crashes or hangs, and starts it again (src/guard.rs). OPEN_DM_NO_GUARD=1 leaves the guard
//! out: a debugger stops the program for longer than the guard waits.
//!
//! Started as PID 1 with no arguments, it is the live meter on the display; otherwise, without one of the options
//! above, it prints its usage and exits.

mod app;
mod fsio;
#[cfg(target_os = "linux")]
mod guard;
mod input;
mod keyboard;
mod kms;
mod live;
mod log_sink;
mod net;
mod ota;
mod probe;
mod scpi;
mod script;
mod serve;
mod sys;
mod sysinfo;
mod theme;
mod timebase;
mod timesync;
mod ui;
mod view;

use app::{App, Clock};
use kms::{display_test, Display};
use live::live;
use log::{error, info};
use probe::hy3131_probe;
use view::View;

#[derive(Clone, Debug, Default)]
struct HwOpts {
    device: Option<String>,
    actuate_hy3131: bool,
    actuate_595: bool,
    /// SCPI over the network: the socket's address or `off`, the portmapper's port or `off` (scpi.rs).
    scpi: Option<String>,
    vxi11: Option<String>,
}

fn main() {
    log_sink::start();
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned());
    let flag = |name: &str| args.iter().any(|a| a == name);
    let hw = hw_opts(&args, &value, &flag);
    // the live meter on its relays has a guard, a process of its own - split off here, before any thread
    #[cfg(target_os = "linux")]
    let crashed = (flag("--live") && hw.device.is_some() && hw.actuate_595 && !env_bool("OPEN_DM_NO_GUARD"))
        .then(guard::stand_by)
        .flatten();
    #[cfg(not(target_os = "linux"))]
    let crashed = None;

    // As init (PID 1), default to the live meter on the panel. On hardware, default to /dev/spidev0.0 if present.
    if std::process::id() == 1 && args.len() <= 1 {
        let mut hw = hw.clone();
        if hw.device.is_none() && std::path::Path::new("/dev/spidev0.0").exists() {
            hw.device = Some("/dev/spidev0.0".into());
        }
        live(true, None, None, hw, None);
        return;
    }

    if let Some(path) = value("--script") {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("opendm858: {path}: {e}");
                std::process::exit(2);
            }
        };
        let mut app = make_app(hw, App::state_path_from_env(), Clock::sim(script::FRAME));
        let mut view = make_view(&mut app, true);
        match script::run_in(&mut app, &mut view, &text) {
            Ok(()) => println!("ok {path}"),
            Err(e) => {
                eprintln!("FAIL {path} {e}");
                std::process::exit(1);
            }
        }
    } else if flag("--live") {
        live(flag("--display"), value("--input").as_deref(), value("--function").as_deref(), hw, crashed);
    } else if flag("--serve") {
        let addr =
            args.iter().position(|a| a == "--serve").and_then(|i| args.get(i + 1)).filter(|a| !a.starts_with("--"));
        serve::serve(addr.map(String::as_str), hw);
    } else if flag("--ui-bench") {
        ui_bench(hw);
    } else if flag("--update-check") {
        ota::cli(value("--channel").as_deref(), flag("--download"));
    } else if flag("--display-test") {
        display_test();
    } else if flag("--hy3131-probe") {
        let dev = value("--spidev").or_else(|| hw.device.clone()).unwrap_or_else(|| "/dev/spidev0.0".to_string());
        let len: usize = value("--len").and_then(|v| v.parse().ok()).unwrap_or(16);
        let count: usize = value("--count").and_then(|v| v.parse().ok()).unwrap_or(5);
        hy3131_probe(&dev, len, count);
    } else if flag("--repl") {
        repl(flag("--display"), hw);
    } else if let Some(path) = value("--shot") {
        let mut app = make_app(hw, App::state_path_from_env(), Clock::sim(script::FRAME));
        let mut view = make_view(&mut app, true);
        if let Err(e) = std::fs::write(&path, opendm858_render::png::png_of(view.canvas(&app))) {
            eprintln!("opendm858: {path}: {e}");
            std::process::exit(2);
        }
        println!("shot {path}");
    } else {
        eprintln!(
            "opendm858: use --script FILE, --shot FILE.png, --live [--display], --serve [ADDR], --repl [--display], --display-test, --ui-bench, --update-check, or --hy3131-probe\n\
             hardware: --device /dev/spidev0.0 [--actuate-hy3131] [--actuate-595]\n\
             env: OPEN_DM_DEVICE, OPEN_DM_ACTUATE_HY3131=1, OPEN_DM_ACTUATE_595=1, OPEN_DM_NO_GUARD=1\n\
             the converter and the relays are written only with the --actuate options (the meter's init gives both)"
        );
        std::process::exit(2);
    }
}

/// The screen for `app`, which learns the value faces it can draw. `scripted`: time stands still unless the view
/// steps it, and only the bundled value face is there (`ui::SlintView::new`), so scripts and shots come out the
/// same everywhere.
pub(crate) fn make_view(app: &mut App, scripted: bool) -> ui::SlintView {
    match ui::SlintView::new(scripted) {
        Ok(v) => {
            app.set_value_faces(v.value_faces());
            v
        }
        Err(e) => {
            error!("{e}");
            std::process::exit(2);
        }
    }
}

/// `--ui-bench`: the Slint UI's drawing timed on this machine (simulated front end unless `--device`).
fn ui_bench(hw: HwOpts) {
    ui::bench(make_app(hw, None, Clock::sim(script::FRAME)));
}

/// Whether the environment has `k` switched on.
fn env_bool(k: &str) -> bool {
    matches!(std::env::var(k).as_deref(), Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes") | Ok("on"))
}

fn hw_opts(_args: &[String], value: &dyn Fn(&str) -> Option<String>, flag: &dyn Fn(&str) -> bool) -> HwOpts {
    HwOpts {
        device: value("--device").or_else(|| std::env::var("OPEN_DM_DEVICE").ok().filter(|s| !s.is_empty())),
        actuate_hy3131: flag("--actuate-hy3131") || env_bool("OPEN_DM_ACTUATE_HY3131"),
        actuate_595: flag("--actuate-595") || env_bool("OPEN_DM_ACTUATE_595"),
        scpi: value("--scpi").or_else(|| std::env::var("OPEN_DM_SCPI").ok().filter(|s| !s.is_empty())),
        vxi11: value("--vxi11").or_else(|| std::env::var("OPEN_DM_VXI11").ok().filter(|s| !s.is_empty())),
    }
}

/// The meter on the front end `hw` asks for, keeping its settings in `state` (none: the defaults, nothing saved). The
/// measurement core runs on a thread of its own - or, on a simulated clock (scripts, shots, the bench), on that clock,
/// a frame at a time, so a run is the same on every machine.
fn make_app(hw: HwOpts, state: Option<std::path::PathBuf>, clock: Clock) -> App {
    if let Some(dev) = hw.device.as_deref() {
        #[cfg(target_os = "linux")]
        {
            match app::CoreMeter::hardware(dev, hw.actuate_hy3131, hw.actuate_595) {
                Ok(meter) => {
                    info!("hardware front end {dev} (hy3131={}, 595={})", hw.actuate_hy3131, hw.actuate_595);
                    return App::start(meter, state, clock);
                }
                Err(e) => {
                    error!("hardware init failed: {e}");
                    std::process::exit(2);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = dev;
            error!("--device is only supported on Linux");
            std::process::exit(2);
        }
    }
    // a simulated meter has no calibration files of its own: a unit's, from OPEN_DM_CAL_DIR or the repository's copy
    let cal_dir = std::env::var("OPEN_DM_CAL_DIR").ok().filter(|d| !d.is_empty());
    opendm858_hal::dm858::calibration::set_dir(
        cal_dir.unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../kernel/sunxi/caldata").to_string()),
    );
    let profile = opendm858_hal::dm858::sim::Profile::Ideal;
    if matches!(clock, Clock::Sim { .. }) {
        return App::start(app::CoreMeter::stepped(profile, app::SIM_INPUT), state, clock);
    }
    match app::CoreMeter::simulated(profile, app::SIM_INPUT) {
        Ok(meter) => App::start(meter, state, clock),
        Err(e) => {
            error!("the simulated meter: {e}");
            std::process::exit(2);
        }
    }
}

/// Reads commands from stdin until EOF or `quit`. A refused command is reported and does not end the session.
/// With `display`, the screen is shown on the panel after each command.
fn repl(display: bool, hw: HwOpts) {
    use std::io::BufRead;
    let mut app = make_app(hw, Some(App::default_state_path()), Clock::System);
    let mut view = make_view(&mut app, false);
    // kept open for the whole session: the panel shows the console again once the display is closed
    let mut display = display.then(|| Display::open(None)).and_then(|d| match d {
        Ok(d) => Some(d),
        Err(e) => {
            error!("display: {e}");
            None
        }
    });
    let mut draw = |app: &App, view: &mut dyn view::View| {
        if let Some(d) = display.as_mut() {
            if let Err(e) = d.show(view.canvas(app)) {
                error!("display: {e}");
            }
        }
    };
    draw(&app, &mut view);
    println!("{}", app.status());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line == "quit" || line == "exit" {
            break;
        }
        match script::line(&mut app, &mut view, line) {
            Ok(()) => {}
            Err(e) => eprintln!("error: {e}"),
        }
        draw(&app, &mut view);
        if !app.toast.is_empty() {
            println!("toast: {}", app.toast);
        }
        println!("{}", app.status());
    }
}
