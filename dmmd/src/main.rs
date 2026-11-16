// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! `oos-dmmd`: the DM858 daemon prototype.
//!
//! It runs on a PC against the simulated front end, serves SCPI on TCP and takes panel-style keys from stdin. The
//! hardware front end, the real `/dev/ttyS3` panel and the stock app's protobuf socket are not implemented yet; see
//! `docs/dm858.md`.
//!
//! ```text
//! oos-dmmd --input 1.25 --scpi 127.0.0.1:5025
//! printf ':READ?\n' | nc 127.0.0.1 5025
//! ```

mod server;
mod session;

use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use oos_dmm::scpi::CommandSet;
use oos_dmm::{Function, Range, Rate};
use session::Session;

struct Args {
    scpi: Option<SocketAddr>,
    command_set: CommandSet,
    input: f64,
    function: Function,
    range: Option<Range>,
    rate: Option<Rate>,
    panel_stdin: bool,
    loop_ms: Option<u64>,
    quiet: bool,
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("oos-dmmd: {message}");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };

    let mut session = Session::new(args.command_set, args.input);
    session.meter.set_function(args.function);
    if let Some(range) = args.range {
        if let Err(e) = session.meter.set_range(range) {
            eprintln!("oos-dmmd: {e}");
            std::process::exit(2);
        }
    }
    if let Some(rate) = args.rate {
        session.meter.set_rate(rate);
    }
    session.display = !args.quiet;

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
                "oos-dmmd: {} (simulated), SCPI on {addr} ({}), panel input {}",
                session::IDN,
                command_set_name(args.command_set),
                if args.panel_stdin { "stdin" } else { "off" }
            );
            if let Err(e) = server::serve(Arc::clone(&state), addr) {
                eprintln!("oos-dmmd: cannot serve SCPI on {addr}: {e}");
                std::process::exit(1);
            }
        }
        None => {
            println!(
                "oos-dmmd: {} (simulated), no SCPI server, panel input {}",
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
usage: oos-dmmd [options]
  --scpi ADDR         SCPI listen address (default 127.0.0.1:5025; 'off' to disable)
  --set SET           SCPI language: rigol (default), agilent (34401A), fluke (45)
  --input VALUE       simulated input in display units (default 1.234567)
  --function NAME     start function, e.g. DCV, ACV, DCI, ACI, 2WR, 4WR, CAP, CONT, DIODE, PERIOD, FREQ, SENSOR
  --range N|auto      start range index (0-based, as the app numbers them)
  --rate S|M|F        start rate
  --interval MS       measurement-loop interval (default 200; 0 disables the loop)
  --quiet             do not print the measurement loop (SCPI and panel still work)
  --no-panel          do not read panel keys from stdin
  --device PATH       not implemented: real HY3131 front end
  --panel PATH        not implemented: real front-panel UART
  -h, --help          this text

The prototype only runs against the simulated front end. Panel keys are words:
  dcv acv dci aci 2wr 4wr cap cont diode period freq sensor
  range <n|auto>  auto  rate <S|M|F>  digits <n>  run hold single
  rel reloff  calc <NONE|REL|DB|DBM|MIN|MAX|AVERAGE|TOTAL>  input <value>  display  help  quit";

fn parse_args<I: Iterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut out = Args {
        scpi: Some("127.0.0.1:5025".parse().expect("static address")),
        command_set: CommandSet::Rigol,
        input: 1.234_567,
        function: Function::Dcv,
        range: None,
        rate: None,
        panel_stdin: true,
        loop_ms: Some(200),
        quiet: false,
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
            "--function" => {
                let v = value("--function")?;
                out.function = oos_dmm::scpi::parse_function(&v).map_err(|e| e.to_string())?;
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
            "--device" => return Err("the real HY3131 front end is not implemented yet".into()),
            "--panel" => return Err("the real /dev/ttyS3 panel is not implemented yet".into()),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown option: {other}")),
        }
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

        let a = parse(&["--scpi", "off", "--interval", "0", "--quiet", "--no-panel"]).unwrap();
        assert_eq!(a.scpi, None);
        assert_eq!(a.loop_ms, None);
        assert!(a.quiet);
        assert!(!a.panel_stdin);
    }

    #[test]
    fn hardware_options_are_refused() {
        assert!(parse(&["--device", "/dev/spidev0.0"]).is_err());
        assert!(parse(&["--panel", "/dev/ttyS3"]).is_err());
    }
}
