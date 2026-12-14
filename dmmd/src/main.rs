// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! `opendm858-dmmd`: the DM858 daemon.
//!
//! Runs the measurement core against the simulated front end on a PC, or against real HY3131/595 hardware on Linux
//! when `--device` is provided. Serves SCPI on TCP and takes panel-style keys from stdin.
//!
//! ```text
//! opendm858-dmmd --input 1.25 --scpi 127.0.0.1:5025
//! opendm858-dmmd --device /dev/spidev0.0 --actuate-hy3131 --scpi 0.0.0.0:5025
//! printf ':READ?\n' | nc 127.0.0.1 5025
//! ```

mod server;
mod session;

use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use opendm858_dmm::core::acquire::Setup;
use opendm858_dmm::scpi::CommandSet;
use opendm858_dmm::{Function, Range, Rate};
use opendm858_hal::dm858::range as hal_range;
use opendm858_hal::dm858::sim::Profile;
use session::Session;

struct Args {
    scpi: Option<SocketAddr>,
    command_set: CommandSet,
    input: f64,
    profile: Profile,
    function: Function,
    range: Option<Range>,
    rate: Option<Rate>,
    panel_stdin: bool,
    loop_ms: Option<u64>,
    quiet: bool,
    device: Option<String>,
    actuate_hy3131: bool,
    actuate_595: bool,
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("opendm858-dmmd: {message}");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };

    if let Some(Range::Index(i)) = args.range {
        if !hal_range::is_valid(args.function.wire(), i as i8) {
            eprintln!("opendm858-dmmd: {} has no range {i}", args.function.name());
            std::process::exit(2);
        }
    }
    let setup = Setup {
        function: args.function,
        range: args.range.unwrap_or(Range::Auto),
        rate: args.rate.unwrap_or(Rate::Medium),
        ..Setup::default()
    };
    let session = match args.device.as_deref() {
        Some(path) => {
            #[cfg(target_os = "linux")]
            {
                Session::hardware(args.command_set, path, args.actuate_hy3131, args.actuate_595, setup)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = path;
                Err("--device is only supported on Linux".to_string())
            }
        }
        None => Session::simulated(args.command_set, args.profile, args.input, setup),
    };
    let mut session = match session {
        Ok(s) => s,
        Err(e) => {
            eprintln!("opendm858-dmmd: {e}");
            std::process::exit(1);
        }
    };
    session.display = !args.quiet;

    let is_hw = args.device.is_some();
    let hw_desc = if is_hw {
        format!(
            "HW {}, hy3131={}, 595={}",
            args.device.as_deref().unwrap_or(""),
            args.actuate_hy3131,
            args.actuate_595
        )
    } else {
        format!("simulated, {} profile", if args.profile == Profile::Ideal { "ideal" } else { "DM858" })
    };

    let state = Arc::new(Mutex::new(session));

    if let Some(ms) = args.loop_ms {
        let state = Arc::clone(&state);
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(ms));
            let mut session = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(line) = session.tick() {
                println!("{line}");
                let _ = std::io::stdout().flush();
            }
        });
    }

    if args.panel_stdin {
        let state = Arc::clone(&state);
        thread::spawn(move || panel_loop(state));
    }

    match args.scpi {
        Some(addr) => {
            println!(
                "opendm858-dmmd: {} ({hw_desc}), SCPI on {addr} ({}), panel input {}",
                session::IDN,
                command_set_name(args.command_set),
                if args.panel_stdin { "stdin" } else { "off" }
            );
            if let Err(e) = server::serve(Arc::clone(&state), addr) {
                eprintln!("opendm858-dmmd: cannot serve SCPI on {addr}: {e}");
                std::process::exit(1);
            }
        }
        None => {
            println!(
                "opendm858-dmmd: {} ({hw_desc}), no SCPI server, panel input {}",
                session::IDN,
                if args.panel_stdin { "stdin" } else { "off" }
            );
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }
    }
}

/// Reads panel keys from stdin, one per line.
fn panel_loop(state: Arc<Mutex<Session>>) {
    let stdin = std::io::stdin();
    loop {
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) => return,
            Ok(_) => {
                let cmd = line.trim();
                if cmd.eq_ignore_ascii_case("quit") || cmd.eq_ignore_ascii_case("exit") {
                    std::process::exit(0);
                }
                let mut session = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let answer = session.panel_command(cmd);
                if !answer.is_empty() {
                    println!("{answer}");
                }
            }
            Err(e) => {
                eprintln!("panel: {e}");
                return;
            }
        }
    }
}

const USAGE: &str = "\
usage: opendm858-dmmd [options]
  --scpi ADDR         SCPI listen address (default 127.0.0.1:5025; 'off' to disable)
  --set SET           SCPI language: rigol (default), agilent (34401A), fluke (45)
  --input VALUE       simulated input in display units (default 1.234567; sim only)
  --profile P         simulated meter: dm858 (timing, settling, noise; default) or ideal (exact, at once)
  --function NAME     start function, e.g. DCV, ACV, DCI, ACI, 2WR, 4WR, CAP, CONT, DIODE, PERIOD, FREQ, SENSOR
  --range N|auto      start range index (0-based, as the app numbers them)
  --rate S|M|F        start rate
  --interval MS       measurement-loop interval (default 200; 0 disables the loop)
  --quiet             do not print the measurement loop (SCPI and panel still work)
  --no-panel          do not read panel keys from stdin
  --device PATH       real HY3131 front end over SPI (e.g. /dev/spidev0.0), Linux only
  --actuate-hy3131    enable HY3131 config register writes (requires --device); OFF by default
  --actuate-595       enable 74HC595 writes/latch (requires --device); OFF by default, DANGEROUS (semantics unconfirmed)
  --panel PATH        not implemented: real front-panel UART
  -h, --help          this text

Panel keys:
  dcv acv dci aci 2wr 4wr cap cont diode period freq sensor
  range <n|auto>  auto  rate <S|M|F>  digits <n>  run hold single
  rel reloff  calc <NONE|REL|DB|DBM|MIN|MAX|AVERAGE|TOTAL>  input <value>  hw  display  help  quit

Safety: 595 actuation is gated (off by default). 10A/current range 6 and Ω 2WR range 6 are always rejected.
With --device, the measurement core drives the HY3131 front end through its first interface (hal adapter.rs).";

fn parse_args<I: Iterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut out = Args {
        scpi: Some("127.0.0.1:5025".parse().expect("static address")),
        command_set: CommandSet::Rigol,
        input: 1.234_567,
        profile: Profile::Dm858,
        function: Function::Dcv,
        range: None,
        rate: None,
        panel_stdin: true,
        loop_ms: Some(200),
        quiet: false,
        device: None,
        actuate_hy3131: false,
        actuate_595: false,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--scpi" => {
                let v = value("--scpi")?;
                out.scpi = if v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("none") {
                    None
                } else {
                    Some(v.parse().map_err(|_| format!("bad SCPI address: {v}"))?)
                };
            }
            "--set" => {
                let v = value("--set")?;
                out.command_set = CommandSet::parse(&v)
                    .ok_or_else(|| format!("unknown SCPI set: {v} (rigol, agilent, fluke)"))?;
            }
            "--input" => {
                let v = value("--input")?;
                out.input = v.parse().map_err(|_| format!("bad input value: {v}"))?;
            }
            "--profile" => {
                let v = value("--profile")?;
                out.profile = match v.to_ascii_lowercase().as_str() {
                    "ideal" => Profile::Ideal,
                    "dm858" => Profile::Dm858,
                    _ => return Err(format!("unknown profile: {v} (dm858, ideal)")),
                };
            }
            "--function" => {
                let v = value("--function")?;
                out.function = opendm858_dmm::scpi::parse_function(&v).map_err(|e| e.to_string())?;
            }
            "--range" => {
                let v = value("--range")?;
                out.range = Some(if v.eq_ignore_ascii_case("auto") {
                    Range::Auto
                } else {
                    Range::Index(v.parse().map_err(|_| format!("bad range index: {v}"))?)
                });
            }
            "--rate" => {
                let v = value("--rate")?;
                out.rate = Some(Rate::parse(&v).ok_or_else(|| format!("bad rate: {v}"))?);
            }
            "--interval" => {
                let v = value("--interval")?;
                let ms: u64 = v.parse().map_err(|_| format!("bad interval: {v}"))?;
                out.loop_ms = (ms > 0).then_some(ms);
            }
            "--quiet" => out.quiet = true,
            "--no-panel" => out.panel_stdin = false,
            "--device" => out.device = Some(value("--device")?),
            "--actuate-hy3131" => out.actuate_hy3131 = true,
            "--actuate-595" => out.actuate_595 = true,
            "--panel" => return Err("the real /dev/ttyS3 panel is not implemented yet".into()),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown option: {other}")),
        }
    }
    if (out.actuate_hy3131 || out.actuate_595) && out.device.is_none() {
        return Err("--actuate-hy3131/--actuate-595 require --device".into());
    }
    Ok(out)
}

fn command_set_name(set: CommandSet) -> &'static str {
    match set {
        CommandSet::Rigol => "Rigol",
        CommandSet::Agilent => "Agilent 34401A",
        CommandSet::Fluke => "Fluke 45",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(v: &[&str]) -> Result<Args, String> {
        parse_args(v.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        let a = parse(&[]).unwrap();
        assert_eq!(a.scpi, Some("127.0.0.1:5025".parse().unwrap()));
        assert_eq!(a.command_set, CommandSet::Rigol);
        assert!(a.panel_stdin);
        assert_eq!(a.loop_ms, Some(200));
        assert!(a.device.is_none());
        assert!(!a.actuate_hy3131);
        assert!(!a.actuate_595);
    }

    #[test]
    fn options() {
        let a = parse(&["--set", "fluke", "--input", "2.5", "--function", "OHM4", "--range", "3", "--rate", "F"])
            .unwrap();
        assert_eq!(a.command_set, CommandSet::Fluke);
        assert_eq!(a.input, 2.5);
        assert_eq!(a.function, Function::Ohm4);
        assert_eq!(a.range, Some(Range::Index(3)));
        assert_eq!(a.rate, Some(Rate::Fast));
        assert_eq!(parse(&["--profile", "ideal"]).unwrap().profile, Profile::Ideal);
        assert!(parse(&["--profile", "nope"]).is_err());

        let a = parse(&["--scpi", "off", "--interval", "0", "--quiet", "--no-panel"]).unwrap();
        assert_eq!(a.scpi, None);
        assert_eq!(a.loop_ms, None);
        assert!(a.quiet);
        assert!(!a.panel_stdin);
    }

    #[test]
    fn device_and_actuation_options() {
        let a = parse(&["--device", "/dev/spidev0.0", "--actuate-hy3131"]).unwrap();
        assert_eq!(a.device.as_deref(), Some("/dev/spidev0.0"));
        assert!(a.actuate_hy3131);
        assert!(!a.actuate_595);
        let a = parse(&["--device", "/dev/spidev0.0", "--actuate-hy3131", "--actuate-595"]).unwrap();
        assert!(a.actuate_hy3131);
        assert!(a.actuate_595);
        assert!(parse(&["--actuate-hy3131"]).is_err());
        assert!(parse(&["--actuate-595"]).is_err());
    }

    #[test]
    fn panel_option_is_refused() {
        assert!(parse(&["--panel", "/dev/ttyS3"]).is_err());
    }
}
