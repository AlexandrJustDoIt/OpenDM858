// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! opendm858: the DM858 meter screen (1024 x 600), drawn with Slint (ui/*.slint, src/ui).
//!
//!   opendm858 --script FILE     run a test script headless (see src/script.rs); exit 1 on the first failed check
//!   opendm858 --shot FILE.png   write the start screen as PNG and exit
//!   opendm858 --display-test    colour bands on the panel (red, green, blue, white), to check the colour order
//!   opendm858 --repl [--display]  commands from stdin
//!   opendm858 --serve [PORT]    the meter on a PC, headless: the web page on PORT (default 8080) and SCPI (src/pc.rs)
//!   opendm858 --window          the PC preview window with the front panel (build with --features desktop)
//!   opendm858 --live [--display] [--input V] [--function NAME]   run continuously, redraw every 200 ms, one per line (the same as the scripts), a status line after each
//!                               and the errors on stderr; for a unit reached over the network or a serial line
//!
//! The network, with --live, --serve and --window: the web page (src/web.rs), SCPI with the 34401A command set over a
//! raw socket and VXI-11 (src/remote.rs, src/vxi11.rs). On the meter on by default (web 80, SCPI 5025, VXI-11 111 and
//! 1024); --web PORT, --scpi PORT, --vxi11-ports PM,CORE move them, --no-web, --no-scpi, --no-vxi11 leave one out.
//!
//! No display or panel backend exists yet: without one of the options above the program refuses to start, as
//! `opendm858-dmmd` refuses `--device` until the front end is real.

mod app;
mod input;
#[cfg(target_os = "linux")]
mod kms;
#[cfg(target_os = "linux")]
mod live;
/// A PC has no panel: the display and the live loop of the meter say so (the preview window is `--window`).
#[cfg(not(target_os = "linux"))]
mod kms {
    use opendm858_render::Canvas;
    pub struct Display;
    impl Display {
        pub fn open(_: Option<&str>) -> std::io::Result<Self> {
            Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "the panel is only on the meter (Linux)"))
        }
        pub fn show(&mut self, _: &Canvas) -> std::io::Result<()> {
            Ok(())
        }
    }
    pub fn display_test() {
        eprintln!("opendm858: --display-test runs on the meter only");
        std::process::exit(2);
    }
}
#[cfg(not(target_os = "linux"))]
mod live {
    pub(super) fn live(_display: bool, _input: Option<&str>, _function: Option<&str>, _hw: crate::HwOpts, _net: crate::NetOpts) {
        eprintln!("opendm858: --live runs on the meter only (on a PC: --window)");
        std::process::exit(2);
    }
}
mod probe;
mod keyboard;
mod pc;
mod script;
mod theme;
mod net;
mod remote;
mod sysinfo;
mod tcon;
mod ui;
mod view;
mod web;
mod vxi11;

use app::{App, Clock};
use view::View;
use kms::{display_test, Display};
use live::live;
use probe::hy3131_probe;


/// Which network servers run, on which ports.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NetOpts {
    pub web: Option<u16>,
    pub scpi: Option<u16>,
    /// VXI-11: the portmapper's port (111) and the core channel's (1024; the abort channel is the next one).
    pub vxi11: Option<(u16, u16)>,
}

impl NetOpts {
    /// From the command line, with `web` as the web page's default port.
    fn parse(value: &dyn Fn(&str) -> Option<String>, flag: &dyn Fn(&str) -> bool, web: u16) -> Self {
        let port = |name: &str, default: u16| value(name).and_then(|p| p.parse().ok()).unwrap_or(default);
        let off = flag("--no-remote");
        Self {
            web: (!off && !flag("--no-web")).then(|| port("--web", web)),
            scpi: (!off && !flag("--no-scpi")).then(|| port("--scpi", 5025)),
            vxi11: (!off && !flag("--no-vxi11")).then(|| {
                value("--vxi11-ports")
                    .and_then(|v| {
                        let (a, b) = v.split_once(',')?;
                        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
                    })
                    .unwrap_or((111, 1024))
            }),
        }
    }

    /// Starts them: the web server, and the SCPI engine the socket and VXI-11 feed.
    pub(crate) fn start(&self) -> (Option<web::WebServer>, Option<remote::Scpi>) {
        let web = self.web.and_then(|p| match web::WebServer::start(p) {
            Ok(w) => {
                eprintln!("opendm858: the web page on port {p}");
                Some(w)
            }
            Err(e) => {
                eprintln!("opendm858: web port {p}: {e}");
                None
            }
        });
        let ports = vxi11::Ports { socket: self.scpi, vxi11: self.vxi11 };
        let scpi = (ports.socket.is_some() || ports.vxi11.is_some()).then(|| vxi11::start(ports));
        (web, scpi)
    }
}

#[derive(Clone, Debug, Default)]
struct HwOpts {
    device: Option<String>,
    actuate_hy3131: bool,
    actuate_595: bool,
}

/// A crash leaves its message, place and backtrace in `/data/opendm858/crash.log` on the meter (the working folder's
/// `opendm858-crash.log` elsewhere), appended, so it can be read after the restart.
fn install_crash_log() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let bt = std::backtrace::Backtrace::force_capture();
        let text = format!(
            "=== opendm858 {} crashed at {} UTC\nargs: {:?}\n{info}\n{bt}\n",
            env!("CARGO_PKG_VERSION"),
            web::file_stamp(std::time::SystemTime::now()),
            std::env::args().collect::<Vec<_>>()
        );
        let path = if std::path::Path::new("/data/opendm858").is_dir() {
            std::path::PathBuf::from("/data/opendm858/crash.log")
        } else {
            std::path::PathBuf::from("opendm858-crash.log")
        };
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(text.as_bytes());
            let _ = f.sync_all();
            eprintln!("opendm858: the crash is logged in {}", path.display());
        }
    }));
}

fn main() {
    install_crash_log();
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned());
    let flag = |name: &str| args.iter().any(|a| a == name);
    let hw = hw_opts(&args, &value, &flag);

    // As init (PID 1), default to the live meter on the panel. On hardware, default to /dev/spidev0.0 if present.
    if std::process::id() == 1 && args.len() <= 1 {
        let mut hw = hw.clone();
        if hw.device.is_none() && std::path::Path::new("/dev/spidev0.0").exists() {
            hw.device = Some("/dev/spidev0.0".into());
        }
        net::harden_links();
        live(true, None, None, hw, NetOpts::parse(&value, &flag, 80));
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
        // on the meter (the init script starts it like this, with the front end's SPI device)
        if hw.device.is_some() {
            net::harden_links();
        }
        live(
            flag("--display"),
            value("--input").as_deref(),
            value("--function").as_deref(),
            hw,
            NetOpts::parse(&value, &flag, 80),
        );
    } else if flag("--window") {
        pc::window(hw, NetOpts::parse(&value, &flag, 8080), value("--input").as_deref(), value("--function").as_deref());
    } else if flag("--serve") {
        // `--serve PORT` (a bare port; an address's port also does)
        let port = args
            .iter()
            .position(|a| a == "--serve")
            .and_then(|i| args.get(i + 1))
            .filter(|a| !a.starts_with("--"))
            .and_then(|a| a.rsplit(':').next()?.parse::<u16>().ok());
        let mut net = NetOpts::parse(&value, &flag, 8080);
        if let Some(p) = port {
            net.web = Some(p);
        }
        pc::serve(hw, net, value("--input").as_deref(), value("--function").as_deref());
    } else if flag("--ui-bench") {
        ui_bench(hw);
    } else if flag("--display-test") {
        display_test();
    } else if flag("--hy3131-probe") {
        let dev = value("--spidev")
            .or_else(|| hw.device.clone())
            .unwrap_or_else(|| "/dev/spidev0.0".to_string());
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
            "opendm858: use --script FILE, --shot FILE.png, --live [--display], --window, --serve [PORT], --repl [--display], --display-test, --ui-bench, or --hy3131-probe\n\
             hardware: --device /dev/spidev0.0 [--actuate-hy3131] [--actuate-595]\n\
             env: OPEN_DM_DEVICE, OPEN_DM_ACTUATE_HY3131=1, OPEN_DM_ACTUATE_595=1\n\
             safety: 595 actuation off by default; 10A/r6 and 2WR r6 always rejected"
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
            eprintln!("opendm858: {e}");
            std::process::exit(2);
        }
    }
}

/// `--ui-bench`: the Slint UI's drawing timed on this machine (simulated front end unless `--device`).
fn ui_bench(hw: HwOpts) {
    ui::bench(make_app(hw, None, Clock::sim(script::FRAME)));
}

fn hw_opts(_args: &[String], value: &dyn Fn(&str) -> Option<String>, flag: &dyn Fn(&str) -> bool) -> HwOpts {
    let env_bool = |k: &str| matches!(std::env::var(k).as_deref(), Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes") | Ok("on"));
    HwOpts {
        device: value("--device").or_else(|| std::env::var("OPEN_DM_DEVICE").ok().filter(|s| !s.is_empty())),
        actuate_hy3131: flag("--actuate-hy3131") || env_bool("OPEN_DM_ACTUATE_HY3131"),
        actuate_595: flag("--actuate-595") || env_bool("OPEN_DM_ACTUATE_595"),
    }
}

/// The meter on the front end `hw` asks for, keeping its settings in `state` (none: the defaults, nothing saved).
fn make_app(hw: HwOpts, state: Option<std::path::PathBuf>, clock: Clock) -> App {
    if let Some(dev) = hw.device.as_deref() {
        #[cfg(target_os = "linux")]
        {
            match app::Front::hardware(dev, hw.actuate_hy3131, hw.actuate_595) {
                Ok(front) => {
                    eprintln!(
                        "opendm858: hardware front end {dev} (hy3131={}, 595={})",
                        hw.actuate_hy3131, hw.actuate_595
                    );
                    return App::start(front, state, clock);
                }
                Err(e) => {
                    eprintln!("opendm858: hardware init failed: {e}");
                    std::process::exit(2);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = dev;
            eprintln!("opendm858: --device is only supported on Linux");
            std::process::exit(2);
        }
    }
    App::start(app::Front::sim_default(), state, clock)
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
            eprintln!("opendm858: display: {e}");
            None
        }
    });
    let mut draw = |app: &App, view: &mut dyn view::View| {
        if let Some(d) = display.as_mut() {
            if let Err(e) = d.show(view.canvas(app)) {
                eprintln!("opendm858: display: {e}");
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
