// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Test scripts for the meter UI: one command per line, run headless, with screenshots and checks.
//!
//! ```text
//!   key NAME            a key of the front panel, or what a control of the screen does: dcv, acv, dci, aci, dcw, acw,
//!                       2wr, 4wr, cap, cont, diode, freq, period, sensor, auto, up, down, rate, runhold, run, single,
//!                       trig (single too), math, measure, display, utility, 2nd, swap, sense, beeper, power, back
//!   calc NAME           a calculation of the rail's MATH: none, db, dbm, min, max, average
//!   rel on|off          REL, the rail's switch
//!   second NAME|off|none  the 2ND measurement: a function name, off, or none offered (the screen as the meter has it)
//!   theme NAME          the theme, by its name (dark, light, ...)
//!   local               LOCAL: the panel takes the meter back from a program
//!   readad              read raw HY3131 acquisition data and print it (diagnostics): AD1 (R00-R02), the fast
//!                       converters' register AD2 (R03-R05: AD2, or AD3 with SDO23), the low-pass filter (R06-R08)
//!   dbg                 print the trace of the front end's last decode, and its last error (diagnostics)
//!   reg RR [VV]         read HY3131 register RR, or write VV to it (hex; diagnostics)
//!   rawcfg ROW XX       write a whole configuration row, its 26 register and value pairs as 104 hex digits, and the
//!                       relay byte XX (diagnostics)
//!   patch RR VV | patch relays XX | patch clear
//!                       registers, or the relay byte, that stay as set over every row the front end writes - a
//!                       configure, the die probe's return, rawcfg - until `patch clear` puts each back as it was
//!                       (diagnostics; `reg` writes are undone by the next row, or kept where no row holds the
//!                       register)
//!   power zero [volts|amps] | power volts V | power amps A | power counts
//!                       power's calibration by hand, which Settings > Calibration > Power does in steps: the zeros
//!                       (the inputs open), the volts' scale, the amps' reference ratio; or the counts alone, nothing
//!                       kept (diagnostics)
//!   power fault RR VV [late]
//!                       at the next switch of power's amplifiers to the inputs, write VV to register RR behind the
//!                       front end's record of its writes: the guard of the start tried (diagnostics)
//!   sense_hi open|wired   the simulated Sense HI: open, or on the load's minus
//!   calibrated yes|no     the simulated meter with its calibration, or without one
//!   tap X Y             touch tap at a pixel of the 1024 x 600 screen
//!   settings PAGE       the settings on a section (measurement, calibration, display, sound, network, time, usb,
//!                       updates, system, help, about) or a page under one (network/wifi, about/hardware,
//!                       calibration/dcv-0, help/dcv)
//!   press LABEL         touch tap on the control labelled LABEL, the topmost if several: works the same whatever
//!                       the layout (the function keys are DCV, ACV, ...; the rail's settings button is Menu)
//!   drag X1 Y1 X2 Y2    a finger pressed at X1 Y1, moved to X2 Y2 in eight steps and lifted there (a slider)
//!   finger ID STEP X Y  one step of finger ID (0-9): down, move, up or cancel - several fingers, step by step
//!   pinch CX CY FROM TO h|v|d
//!                       two fingers about CX CY, FROM pixels apart moving to TO apart across (h), up and down (v)
//!                       or on a slant (d: 45 degrees, down to the right) in eight steps, both moving at once, then
//!                       lifted
//!   pan2 X1 Y1 X2 Y2    two fingers 100 pixels apart across, their midpoint moved from X1 Y1 to X2 Y2 in eight
//!                       steps, then lifted
//!   doubletap X Y       two taps at one spot with no time between them (a double tap)
//!   update fixture PATH GitHub's list of releases from a file, as if the meter had asked (a script never goes on the
//!                       network: Check now and Download say so); a newer release pops up once nothing is open
//!   update check|download|later   Settings > Updates' Check now, the popup's Download and Later (the FIFO on the
//!                       meter goes to GitHub)
//!   install PATH        the question "Install this update?" on a file that is on the meter
//!   input VALUE         simulated input, in display units (volts, amps, ohms, farads, hertz, degrees), both meters
//!   input VOLTS AMPS    the power functions' input: volts on the V jack, amps through the current jack, DC as AC
//!   input VOLTS DC AC   the same with so much DC and so much AC in the current; AC power reads the RMS of both
//!   noise F             simulated noise: each conversion off by F of the range's full scale, rms (dm858 profile)
//!   sim profile P       the simulated meter: ideal (exact, settled at once; the default) or dm858 (its timing,
//!                       settling, noise, lost conversions); starts the meter afresh, so it goes first
//!   model 858|858e      the model the simulator stands in for; without a word, print it
//!   usens load PATH | usens use ID
//!                       the user's sensors from a file as the meter keeps them; SENSOR reads by one of them
//!   frames N            N frames without a control, each FRAME of time on the meter's clock
//!   swing LO HI PERIOD FRAMES
//!                       FRAMES frames with the simulated input swinging between LO and HI as a sine, PERIOD frames a
//!                       cycle, from their middle upwards: a trend with a shape, for the pictures
//!   itemp C [MINUTES]   simulated internal temperature: C degrees for the next MINUTES (default one 5 s sample);
//!                       refused on the meter, which reads its converter's own
//!   warmup              print the warm-up state, the internal temperature and its drift
//!   net none | net [lan IP] [wifi SSID IP [DBM]]
//!                       the network's links as the script says them (Wi-Fi with its signal, -62), not those of the
//!                       machine it runs on
//!   usb none | usb DIR [NAME]   a folder as the USB stick (the curtain's screenshots and logs go there), or none
//!   clock lost | clock DATE TIME   the simulated clock's own time (2026-01-15 14:05), or a clock that lost it
//!   viewers N [ADDRESS] N browsers watch the screen; the one at ADDRESS has the controls
//!   note error|warn|info TEXT   an event for the curtain's list
//!   shot PATH           write the screen as PNG (PATH relative to the working directory)
//!   expect visible|hidden LABEL
//!                       check: a control labelled LABEL is on screen and not scrolled out of its list, or not
//!   expect WHAT VALUE   check one of these:
//!     the measurement: function, range (auto | index N | label TEXT), rate (S|M|F, the one in effect), calc, rel
//!                       (on|off), hold (true|false), sense (on|off: DC power's SENSE), filter (its name: Off, Moving
//!                       10, ...), second (name or off), readings (the core's so far), lost (conversions the core
//!                       missed), stats_n (readings in the statistics), stats_mean V [TOL] (their mean within TOL, 1e-9
//!                       by default), warmup (unknown|warming|settled), itemp (internal temperature, one decimal, or
//!                       none), power (the power functions' newest reading in numbers: watts, V, A, V rms, A rms, the
//!                       status bits)
//!     the reading card: display (main read-out text, e.g. "100.00 mV"), spec (the block beside it, its lines joined by
//!                       " | "), power_column (the power functions' volts and amps in its place, the same way; none
//!                       elsewhere), counter (a frequency's or a period's other value, duty cycle and pulse width; or
//!                       none), input (the input line and its warning, or none), second_display (2ND read-out text),
//!                       bar (on|off), card_band (yes|no: the bar graph's band is there)
//!     the section: section (trend|histogram|statistics|second|energy|limits|sensor), energy (the Energy view, its
//!                       cells joined by " | "), trend_span (the span's name: 1 min, 37 s), trend_points (readings in
//!                       the trend's history), trend_view (live|paused), trend_cursors (0, 1 or 2), trend_scale
//!                       (auto|range|hold), trend_zoom Z [TOL] (the values' magnification over their fitted scale,
//!                       within TOL, 1e-9 by default)
//!     what is open: screen (main|functions|second), overlays (bottom first, or none:
//!                       list:range|rate|math|sensor|face|theme|span|filter|ntc|rtd|commands|calmeas|file|reads,
//!                       settings:SECTION or settings:SECTION/PAGE, keyboard, confirm, update, curtain or
//!                       curtain:PANE, power, measure, point, fuses, datepick, timepick), settings (the section or the
//!                       page they show, or none), curtain (shut | open | its pane: accuracy, network, usb, software,
//!                       power)
//!     the calibration: cal_mine RANGE N (the user's points of a range, dcv-0), cal_pop (none|set|measuring|done),
//!                       power_cal (a power step: none|set|measuring|done|refused), power_points (how many of power's
//!                       points are the user's)
//!     the rest: beeper (on|off), tune (the limit test's last tune: chime, fail or none), tunes (how many it has
//!                       played), brightness (percent), toast (contains), messages (how many the curtain lists),
//!                       message (one contains), lock (on|off), logging (on|off), remote (on|off), control
//!                       (local|remote|lockout: the panel or a program has the meter), stick (its name, or none), clock
//!                       (2026-01-15 09:30, or lost), offset (+02:00), update (not checked, checking, up to date,
//!                       VERSION available, downloading N%, failed, ...)
//!   echo TEXT           print a line
//!   toast TEXT          show TEXT in the toast until the next key
//!   # ...               comment
//! ```
//!
//! After a line that acts on the meter (key, press, tap, drag, finger, pinch, pan2, doubletap, calc, rel, second,
//! input, sim) the script waits, as a person reading the display does, until each running read-out shows a reading
//! taken after it (ten frames at most). Two taps at one spot on the trend less than 400 ms apart are a double tap:
//! `frames 5` between them keeps them two.
//!
//! A failing `expect` stops the script with the line number; the exit status is then 1.
//!
//! `opendm858 --script` starts from the default settings and saves none, unless `OPEN_DM_STATE_PATH` names a settings
//! file. It runs on a simulated clock: each frame is [`FRAME`] after the one before, on the app's clock and on the
//! measurement core's, so the read-out and the trend come out the same on every machine and every run.

use crate::app::{Action, App, Page, Screen, SettingsSection};
use crate::input::touch::{Phase, Touch};
use crate::view::View;
use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::frontend::{Debug, DebugReply};
use opendm858_hal::dm858::sim::Profile;

/// The simulated time from one measurement of a script to the next.
pub const FRAME: std::time::Duration = std::time::Duration::from_millis(100);

/// Runs `text` on the screen of this thread (one per thread: Slint's platform is set once); returns the first
/// failure as `line N: message`.
#[cfg(test)]
pub fn run(app: &mut App, text: &str) -> Result<(), String> {
    thread_local! {
        static VIEW: std::cell::RefCell<Option<crate::ui::SlintView>> = const { std::cell::RefCell::new(None) };
    }
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let view = v.get_or_insert_with(|| crate::make_view(app, true));
        run_in(app, view, text)
    })
}

/// Runs `text` on `view`; returns the first failure as `line N: message`.
pub fn run_in(app: &mut App, view: &mut dyn View, text: &str) -> Result<(), String> {
    app.ota_offline();
    let mut stamped = StickStamps::default();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        command(app, view, line).map_err(|e| format!("line {}: {e}: {line}", i + 1))?;
        shot_if_asked(app, view);
        // after a key or a new input the script waits for the display, as a person does
        let acts = [
            "key",
            "press",
            "tap",
            "drag",
            "finger",
            "pinch",
            "pan2",
            "doubletap",
            "calc",
            "rel",
            "second",
            "input",
            "sim",
        ];
        if line.split_whitespace().next().is_some_and(|w| acts.contains(&w)) {
            app.settle();
        }
        stamped.stamp(app);
    }
    Ok(())
}

/// What the meter wrote to a script's stick, stamped with the simulated clock: a file or a folder that appeared or
/// changed since the line before gets the script's time, not the time of the machine it runs on, so the Files
/// pictures are the same in every run. (On a meter the two clocks are one.)
#[derive(Default)]
struct StickStamps {
    seen: std::collections::HashMap<std::path::PathBuf, std::time::SystemTime>,
}

impl StickStamps {
    fn stamp(&mut self, app: &mut App) {
        let Some(stick) = app.stick().filter(|_| app.clock.is_sim()) else { return };
        app.settle_writes();
        let ns = u64::try_from(app.clock.unix_ns()).unwrap_or(0);
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ns);
        let mut dirs = vec![stick.root.clone()];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let (path, Ok(meta)) = (e.path(), e.metadata()) else { continue };
                if meta.is_dir() {
                    dirs.push(path.clone());
                }
                let Ok(modified) = meta.modified() else { continue };
                if self.seen.get(&path) == Some(&modified) {
                    continue;
                }
                // (a folder is opened like a file to set its time)
                if std::fs::File::open(&path).and_then(|f| f.set_modified(at)).is_ok() {
                    self.seen.insert(path, at);
                }
            }
        }
    }
}

/// One command, as the REPL and the scripts run it.
pub fn line(app: &mut App, view: &mut dyn View, line: &str) -> Result<(), String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(());
    }
    let done = command(app, view, line);
    shot_if_asked(app, view);
    done
}

/// A screenshot asked for by the last command (the curtain's tile): the screen as it stands after it, to the stick.
fn shot_if_asked(app: &mut App, view: &mut dyn View) {
    if app.take_shot() {
        let cv = view.canvas(app);
        let (px, w) = (cv.px.clone(), cv.w as usize);
        app.save_shot(px, w);
    }
}

fn command(app: &mut App, view: &mut dyn View, line: &str) -> Result<(), String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let arg = |n: usize| w.get(n).copied().ok_or_else(|| format!("missing argument {n}"));
    match w[0] {
        "key" => app.run(key(arg(1)?).ok_or_else(|| format!("unknown key {}", arg(1).unwrap_or("")))?),
        "theme" => {
            let name = arg(1)?;
            let id = crate::theme::ThemeId::parse(name).ok_or_else(|| format!("unknown theme {name}"))?;
            app.run(Action::Theme(id));
        }
        "calc" => app.run(Action::Calc(calc(arg(1)?)?)),
        // LOCAL: the panel takes the meter back from a program
        "local" => app.ask_local(),
        // REL on or off: the rail's button, pressed if it is not so
        "rel" => {
            let on = match arg(1)?.to_ascii_lowercase().as_str() {
                "on" => true,
                "off" => false,
                other => return Err(format!("rel on or off, not {other}")),
            };
            if app.meter.rel() != on {
                app.run(Action::Rel);
            }
        }
        "readad" | "ad" => {
            app.run(Action::ReadAd);
            if let Some(ad) = app.ad.as_ref() {
                let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
                println!(
                    "AD1: {}  AD2: {}  LPF: {}  RAW: {}",
                    hex(ad.ad1()),
                    hex(ad.ad2()),
                    hex(ad.lpf()),
                    hex(ad.as_slice())
                );
            } else if !app.toast.is_empty() {
                println!("{}", app.toast);
            }
        }
        "dbg" => {
            // The hardware front end's last decode trace (cap cta/ctb, cal path, ...).
            match app.meter.debug(Debug::LastDebug) {
                Ok(DebugReply::Text(Some(d))) => println!("{d}"),
                _ => println!("dbg: none"),
            }
            if let Ok(DebugReply::Text(Some(e))) = app.meter.debug(Debug::LastError) {
                println!("dbg error: {e}");
            }
        }
        "rawcfg" => {
            // Debug: apply an arbitrary HY3131 row + 595 byte:
            // `rawcfg <104 hex chars: 26 {reg,val} pairs> <595 byte hex>`.
            let hex = arg(1)?;
            if hex.len() != 104 {
                return Err("rawcfg: want 104 hex chars (52 bytes)".into());
            }
            let mut row = [0u8; 52];
            for (i, b) in row.iter_mut().enumerate() {
                *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| "rawcfg: bad hex")?;
            }
            let byte = u8::from_str_radix(arg(2)?, 16).map_err(|_| "rawcfg: bad 595 byte")?;
            app.meter.debug(Debug::ApplyRaw(row, byte)).map_err(|e| format!("rawcfg: {e}"))?;
            println!("rawcfg applied 595={byte:02x}");
        }
        "reg" => {
            // Debug: one HY3131 register - `reg 20 f7` writes, `reg 20` reads back (hex).
            let r = u8::from_str_radix(arg(1)?, 16).map_err(|_| "reg: register is not hex")?;
            if w.len() > 2 {
                let v = u8::from_str_radix(arg(2)?, 16).map_err(|_| "reg: value is not hex")?;
                app.meter.debug(Debug::WriteReg(r, v)).map_err(|e| format!("reg: {e}"))?;
                println!("reg {r:02x} = {v:02x}");
            } else {
                match app.meter.debug(Debug::ReadReg(r)).map_err(|e| format!("reg: {e}"))? {
                    DebugReply::Reg(v) => println!("reg {r:02x} -> {v:02x}"),
                    other => println!("reg {r:02x}: {other:?}"),
                }
            }
        }
        "power" if w.get(1) == Some(&"fault") => {
            // Debug, the power start's guard tried: `power fault 32 cd` writes R32 cd at the next switch of the
            // amplifiers to the inputs, behind the front end's record of its writes - before the read-back that checks
            // the path; `power fault 25 93 late` after it, for the check of the first conversion
            // (docs/components/DCPower.md, A start that reads wrong)
            let hex = |n: usize| u8::from_str_radix(arg(n)?, 16).map_err(|_| "power fault: RR VV in hex".to_string());
            let (reg, val) = (hex(2)?, hex(3)?);
            let late = match w.get(4) {
                None => false,
                Some(&"late") => true,
                Some(other) => return Err(format!("power fault: late or nothing after RR VV, not {other}")),
            };
            app.meter.debug(Debug::PowerFault { reg, val, late }).map_err(|e| format!("power fault: {e}"))?;
            println!("{}", line.trim());
        }
        "power" => {
            // Debug, power's calibration by hand (Settings > Calibration > Power has its steps): `power zero` with
            // the inputs open takes the true zeros of the volts and of the amps' range on (their offsets over the
            // converters' zero on AGND); `power zero amps` the amps' alone, for a supply on the V jack and nothing in
            // the current jack (a load switched off still draws its sense current), and `power zero volts` the
            // volts' alone, the V jack open; `power volts 4.51234` with that many volts on the V jack, the volts'
            // scale; `power amps 2.0042` on a range from 1 A up, its zero taken, with that many amps flowing (as DC
            // current reads them), AD2's reference ratio for all of them; `power counts` the counts alone, nothing
            // kept. A zero of the amps in DC power with SENSE on, Sense HI on the load's minus, takes AD1's offset
            // there too. The next start of the function reads by them.
            use opendm858_hal::dm858::calibration::{self as cal, Point};
            let counts = match app.meter.debug(Debug::PowerCounts).map_err(|e| format!("power: {e}"))? {
                DebugReply::PowerCounts(Some(c)) => c,
                _ => return Err("power: nothing measured (DC or AC power, past its start)".into()),
            };
            let now = (app.clock.unix_ns() / 1_000_000_000).max(0) as u64;
            match arg(1)? {
                "zero" => {
                    let which = w.get(2).copied();
                    if which != Some("volts") {
                        app.cal.set_power(counts.range.max(0) as u8, Point { count: counts.amps, reference: 0.0 }, now);
                        // with the volts at the load: AD1's offset on Sense HI with no current, the converters running
                        if let Some(c) = counts.sense {
                            app.cal.set_power(cal::POWER_SENSE_ZERO, Point { count: c, reference: 0.0 }, now);
                        }
                    }
                    if which != Some("amps") {
                        app.cal.set_power(cal::POWER_VOLTS_ZERO, Point { count: counts.volts, reference: 0.0 }, now);
                    }
                }
                "amps" => {
                    use opendm858_hal::dm858::{frontend::WireFunction, range, stock_config};
                    let a: f64 = arg(2)?.parse().map_err(|_| "power amps: A is not a number")?;
                    let r = counts.range;
                    if !stock_config::power_drops_ad2rg(r) {
                        return Err("power amps: on a range from 1 A up (AD2 at its full reference)".into());
                    }
                    let zero = app.cal.user.of(cal::POWER_FILE, r.max(0) as u8).last().map(|p| p.point.count);
                    let zero = zero.ok_or("power amps: take the range's zero first (power zero amps)")?;
                    let per = cal::power_cal(r, &app.cal.user).map(|c| c.amps_per_count);
                    let per = per.ok_or("power amps: no AC current calibration for the range")?;
                    let full = range::full_scale(WireFunction::Aci, r);
                    let point = cal::power_amps_ratio_point(counts.amps - zero, per, a, full)
                        .map_err(|e| format!("power amps: {e}"))?;
                    app.cal.set_power(cal::POWER_AMPS_RATIO, point, now);
                }
                "volts" => {
                    // (the count over the converters' zero: the scale runs from the volts' zero, taken before or after)
                    let v: f64 = arg(2)?.parse().map_err(|_| "power volts: V is not a number")?;
                    app.cal.set_power(cal::POWER_VOLTS_SCALE, Point { count: counts.volts, reference: v }, now);
                }
                // the counts alone, nothing kept
                "counts" => {}
                other => return Err(format!("power: zero, volts, amps or counts, not {other}")),
            }
            println!("{} -> {counts:?}", line.trim());
        }
        "patch" => {
            // Debug: `patch 32 8d` holds a register, `patch relays 2e` the relay byte, over every row the front end
            // writes until `patch clear` (hex)
            let hex = |s: &str| u8::from_str_radix(s, 16).map_err(|_| format!("patch: {s} is not hex"));
            let req = match arg(1)? {
                "clear" => Debug::PatchClear,
                "relays" => Debug::PatchRelays(hex(arg(2)?)?),
                r => Debug::Patch(hex(r)?, hex(arg(2)?)?),
            };
            app.meter.debug(req).map_err(|e| format!("patch: {e}"))?;
            println!("{}", line.trim());
        }
        "tap" => {
            let x: i32 = arg(1)?.parse().map_err(|_| "tap X is not a number")?;
            let y: i32 = arg(2)?.parse().map_err(|_| "tap Y is not a number")?;
            view.tap(app, x, y);
        }
        "drag" => {
            let n = |i: usize| -> Result<i32, String> {
                arg(i)?.parse().map_err(|_| format!("drag: argument {i} is not a number"))
            };
            let (x0, y0, x1, y1) = (n(1)?, n(2)?, n(3)?, n(4)?);
            view.touch(app, Touch::new(0, Phase::Down, x0, y0));
            for k in 1..=8 {
                view.touch(app, Touch::new(0, Phase::Move, x0 + (x1 - x0) * k / 8, y0 + (y1 - y0) * k / 8));
            }
            view.touch(app, Touch::new(0, Phase::Up, x1, y1));
        }
        "finger" => {
            let id: u32 = arg(1)?.parse().ok().filter(|i| *i < 10).ok_or("finger: ID is 0 to 9")?;
            let phase = match arg(2)? {
                "down" => Phase::Down,
                "move" => Phase::Move,
                "up" => Phase::Up,
                "cancel" => Phase::Cancel,
                other => return Err(format!("finger: {other} is not down, move, up or cancel")),
            };
            let x: i32 = arg(3)?.parse().map_err(|_| "finger: X is not a number")?;
            let y: i32 = arg(4)?.parse().map_err(|_| "finger: Y is not a number")?;
            view.touch(app, Touch::new(id, phase, x, y));
        }
        "pinch" => {
            let n = |i: usize| -> Result<i32, String> {
                arg(i)?.parse().map_err(|_| format!("pinch: argument {i} is not a number"))
            };
            let (cx, cy, from, to) = (n(1)?, n(2)?, n(3)?, n(4)?);
            // the line the fingers lie along: across, up and down, or 45 degrees down to the right
            let (ux, uy) = match arg(5)? {
                "h" => (1.0, 0.0),
                "v" => (0.0, 1.0),
                "d" => (std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2),
                other => return Err(format!("pinch: {other} is not h, v or d")),
            };
            // the fingers' places at separation s
            let at = |s: i32| {
                let h = f64::from(s) / 2.0;
                let p =
                    |k: f64| ((f64::from(cx) + k * h * ux).round() as i32, (f64::from(cy) + k * h * uy).round() as i32);
                [p(-1.0), p(1.0)]
            };
            let [a, b] = at(from);
            view.touches(app, &[Touch::new(0, Phase::Down, a.0, a.1)]);
            view.touches(app, &[Touch::new(1, Phase::Down, b.0, b.1)]);
            let mut last = (a, b);
            for k in 1..=8 {
                let [a, b] = at(from + (to - from) * k / 8);
                view.touches(app, &[Touch::new(0, Phase::Move, a.0, a.1), Touch::new(1, Phase::Move, b.0, b.1)]);
                last = (a, b);
            }
            let (a, b) = last;
            view.touches(app, &[Touch::new(0, Phase::Up, a.0, a.1), Touch::new(1, Phase::Up, b.0, b.1)]);
        }
        "pan2" => {
            let n = |i: usize| -> Result<i32, String> {
                arg(i)?.parse().map_err(|_| format!("pan2: argument {i} is not a number"))
            };
            let (x0, y0, x1, y1) = (n(1)?, n(2)?, n(3)?, n(4)?);
            view.touches(app, &[Touch::new(0, Phase::Down, x0 - 50, y0)]);
            view.touches(app, &[Touch::new(1, Phase::Down, x0 + 50, y0)]);
            for k in 1..=8 {
                let (x, y) = (x0 + (x1 - x0) * k / 8, y0 + (y1 - y0) * k / 8);
                view.touches(app, &[Touch::new(0, Phase::Move, x - 50, y), Touch::new(1, Phase::Move, x + 50, y)]);
            }
            view.touches(app, &[Touch::new(0, Phase::Up, x1 - 50, y1), Touch::new(1, Phase::Up, x1 + 50, y1)]);
        }
        "doubletap" => {
            let x: i32 = arg(1)?.parse().map_err(|_| "doubletap X is not a number")?;
            let y: i32 = arg(2)?.parse().map_err(|_| "doubletap Y is not a number")?;
            view.tap(app, x, y);
            view.tap(app, x, y);
        }
        "settings" => {
            // settings PAGE: the settings on a section or a page under one (`network`, `network/wifi`)
            let page =
                crate::app::Page::parse(arg(1)?).ok_or_else(|| format!("no settings page {}", arg(1).unwrap_or("")))?;
            app.run(Action::SettingsOpen(page));
        }
        "press" => {
            let label = line.trim_start().strip_prefix("press").unwrap_or("").trim();
            if label.is_empty() {
                return Err("missing argument 1".into());
            }
            view.press(app, label)?;
        }
        "second" => {
            let word = arg(1)?.to_ascii_lowercase();
            app.second_hidden = word == "none";
            let f = match word.as_str() {
                "off" | "none" => None,
                name => Some(function(name).ok_or_else(|| format!("unknown function {name}"))?),
            };
            app.run(Action::Second(f));
        }
        "input" => {
            let v: f64 = arg(1)?.parse().map_err(|_| "input is not a number")?;
            let amps = |i: usize| w.get(i).map(|a| a.parse().map_err(|_| "input: the amps are not a number"));
            match (amps(2).transpose()?, amps(3).transpose()?) {
                // the power functions' volts and amps
                (Some(dc), Some(ac)) => app.set_power_currents(v, dc, ac),
                (Some(amps), None) => app.set_power_input(v, amps),
                _ => app.set_input(v),
            }
            app.measure();
        }
        "noise" => {
            let v: f64 = arg(1)?.parse().map_err(|_| "noise is not a number")?;
            app.set_noise(v)?;
        }
        "sim" => {
            let profile = match (arg(1)?, arg(2)?.to_ascii_lowercase().as_str()) {
                ("profile", "ideal") => Profile::Ideal,
                ("profile", "dm858") => Profile::Dm858,
                _ => return Err("sim profile ideal|dm858".into()),
            };
            app.use_simulator(profile);
        }
        "net" => {
            // net none | net lan IP | net wifi SSID IP | net lan IP wifi SSID IP
            let (mut lan, mut wifi) = (None, None);
            let mut i = 1;
            while let Some(&word) = w.get(i) {
                match word {
                    "none" => i += 1,
                    "lan" => {
                        lan = Some(arg(i + 1)?);
                        i += 2;
                    }
                    "wifi" => {
                        // (its signal after it, when the next word is a number: -62)
                        let dbm = w.get(i + 3).and_then(|d| d.parse::<i32>().ok());
                        wifi = Some((arg(i + 1)?, arg(i + 2)?, dbm));
                        i += if dbm.is_some() { 4 } else { 3 };
                    }
                    other => return Err(format!("net: {other} is not none, lan or wifi")),
                }
            }
            app.network.pin(lan, wifi);
        }
        "usb" => {
            // usb none | usb DIR [NAME]: a folder as the USB stick (made if it is not there), 14.2 of 16 GB free
            let stick = match arg(1)? {
                "none" => None,
                dir => {
                    std::fs::create_dir_all(dir).map_err(|e| format!("usb: {dir}: {e}"))?;
                    let name = w.get(2).copied().unwrap_or("KINGSTON").to_string();
                    Some(crate::app::Stick { root: dir.into(), name, free: 14_200_000_000, total: 16_000_000_000 })
                }
            };
            app.usb.put(stick)?;
            app.measure();
        }
        "clock" => {
            // clock lost | clock YYYY-MM-DD HH:MM[:SS]: the simulated clock's own time (the meter's is its own)
            let unix_s = match arg(1)? {
                "lost" => 0,
                date => {
                    let (year, month, day) = crate::app::parse_date(date).ok_or("clock: a date as 2026-01-15")?;
                    let (hour, minute, second) = crate::app::parse_time(arg(2)?).ok_or("clock: a time as 14:05")?;
                    crate::app::Civil { year, month, day, hour, minute, second, weekday: 0 }.unix_s(app.utc_offset_min)
                }
            };
            if !app.clock.set_sim_wall(i128::from(unix_s) * 1_000_000_000) {
                return Err("clock: only on a simulated clock".into());
            }
            app.measure();
        }
        "viewers" => {
            // viewers N [ADDRESS]: N browsers watch; the one at ADDRESS has the controls
            app.remote_access.viewers = arg(1)?.parse().map_err(|_| "viewers: N is not a number")?;
            app.remote_access.controller = w.get(2).map(|a| a.to_string());
            app.measure();
        }
        "note" => {
            // note error|warn|info TEXT: an event for the curtain's list
            let severity = match arg(1)? {
                "error" => crate::app::Severity::Error,
                "warn" => crate::app::Severity::Warn,
                "info" => crate::app::Severity::Info,
                other => return Err(format!("note: {other} is not error, warn or info")),
            };
            app.note(severity, w[2..].join(" "), None);
        }
        "install" => {
            // install PATH: the "Install this update?" question on a file that is already on the meter - what the
            // network upload and `echo install ... > /tmp/opendm858-cmd` end up running.
            app.install_from(arg(1)?)?;
        }
        "model" => {
            use opendm858_hal::dm858::model::{model, set_model, Model};
            match w.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("858") | Some("dm858") => set_model(Model::DM858),
                Some("858e") | Some("dm858e") | Some("e") => set_model(Model::DM858E),
                _ => {}
            }
            println!("model {}", model().name());
        }
        "frames" => {
            let n: u32 = arg(1)?.parse().map_err(|_| "frames is not a number")?;
            for _ in 0..n {
                app.measure();
            }
        }
        "swing" => {
            let num = |i: usize, what: &str| -> Result<f64, String> {
                w.get(i)
                    .ok_or("swing LO HI PERIOD FRAMES")?
                    .parse()
                    .map_err(|_| format!("swing: {what} is not a number"))
            };
            let (lo, hi, period, frames) = (num(1, "LO")?, num(2, "HI")?, num(3, "PERIOD")?, num(4, "FRAMES")?);
            if period < 1.0 || frames < 0.0 {
                return Err("swing: PERIOD is a number of frames, 1 or more".into());
            }
            for k in 0..frames as u32 {
                let v = (lo + hi) / 2.0 + (hi - lo) / 2.0 * (std::f64::consts::TAU * f64::from(k) / period).sin();
                // to a billionth: the sine's last bit may differ from one machine to the next, the picture may not
                app.set_input((v * 1e9).round() / 1e9);
                app.measure();
            }
        }
        "itemp" => {
            let c: f64 = arg(1)?.parse().map_err(|_| "itemp: the temperature is not a number")?;
            let minutes: f64 = match w.get(2) {
                Some(m) => m.parse().map_err(|_| "itemp: the minutes are not a number")?,
                None => 0.0,
            };
            app.feed_internal_temp(c, minutes)?;
        }
        "warmup" => println!("{}", app.warmup_text()),
        "shot" => {
            let path = arg(1)?;
            app.settle_files();
            let cv = view.canvas(app);
            std::fs::write(path, opendm858_render::png::png_of(cv)).map_err(|e| format!("{path}: {e}"))?;
            println!("shot {path}");
        }
        "expect" if matches!(w.get(1), Some(&"visible" | &"hidden")) => {
            // the label may have spaces: the rest of the line
            let label = line.split_once(w[1]).map_or("", |(_, l)| l).trim();
            if label.is_empty() {
                return Err("missing argument 2".into());
            }
            let shown = view.visible(app, label);
            if shown != (w[1] == "visible") {
                return Err(format!("{label:?} is {}", if shown { "visible" } else { "hidden or not on screen" }));
            }
        }
        "expect" => {
            app.settle_files();
            expect(app, &w[1..])?
        }
        "update" => match arg(1)? {
            "fixture" => {
                let path = arg(2)?;
                let json = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                let found = crate::ota::pick(&json, app.ota.channel, crate::ota::Version::running())?;
                app.ota_found(found, false);
                app.poll_ota();
            }
            "check" => app.run(Action::UpdateCheck),
            "download" => app.run(Action::UpdateDownload),
            "later" => app.run(Action::UpdateLater),
            other => return Err(format!("update fixture PATH, check, download or later - not {other}")),
        },
        "echo" => println!("{}", w[1..].join(" ")),
        // the simulated Sense HI: `sense_hi open` unwired, `sense_hi wired` on the load's minus
        "sense_hi" => match arg(1)? {
            "open" => app.meter.set_sense_open(true)?,
            "wired" => app.meter.set_sense_open(false)?,
            other => return Err(format!("sense_hi: open or wired, not {other}")),
        },
        // a simulated meter without calibration: every reading from a nominal scale
        "calibrated" => match arg(1)? {
            "yes" => app.meter.set_calibrated(true)?,
            "no" => app.meter.set_calibrated(false)?,
            other => return Err(format!("calibrated: yes or no, not {other}")),
        },
        // the user's sensors: `usens load PATH` takes them from a file as the meter keeps them (sensors.txt),
        // `usens use ID` has SENSOR read by one
        "usens" => match arg(1)? {
            "load" => {
                let text = std::fs::read_to_string(arg(2)?).map_err(|e| format!("usens load: {e}"))?;
                app.usens = crate::app::usens::UserSensors::parse(&text);
            }
            "use" => app.use_user_sensor(arg(2)?.parse().map_err(|_| "usens use: no sensor number")?),
            other => return Err(format!("usens: load PATH or use ID, not {other}")),
        },
        // a message on the screen until the next key: `toast STEP 2 OF 5 - GAMMA 1.4`
        "toast" => app.toast = w[1..].join(" "),
        other => return Err(format!("unknown command {other}")),
    }
    Ok(())
}

fn key(name: &str) -> Option<Action> {
    Some(match name.to_ascii_lowercase().as_str() {
        "dcv" => Action::Function(Function::Dcv),
        "acv" => Action::Function(Function::Acv),
        "dci" => Action::Function(Function::Dci),
        "aci" => Action::Function(Function::Aci),
        "2wr" => Action::Function(Function::Ohm2),
        "4wr" => Action::Function(Function::Ohm4),
        "cap" => Action::Function(Function::Cap),
        "cont" => Action::Function(Function::Cont),
        "diode" => Action::Function(Function::Diode),
        "freq" => Action::Function(Function::Freq),
        "period" => Action::Function(Function::Period),
        "sensor" => Action::Function(Function::Sensor),
        "dcw" => Action::Function(Function::DcPower),
        "acw" => Action::Function(Function::AcPower),
        "sense" => Action::Sense,
        "auto" => Action::Auto,
        "up" => Action::RangeUp,
        "down" => Action::RangeDown,
        "rate" => Action::Rate,
        "runhold" => Action::RunHold,
        "run" => Action::Run,
        "single" => Action::Single,
        "math" => Action::MathDropdown,
        "trig" => Action::Single,
        "measure" => Action::Screen(Screen::Functions),
        "display" => Action::SettingsOpen(Page::section(SettingsSection::Display)),
        "beeper" => Action::Beeper,
        "utility" => Action::SettingsToggle,
        "2nd" => Action::Screen(Screen::Second),
        "swap" => Action::Swap,
        "back" => Action::Back,
        "power" => Action::PowerKey,
        _ => return None,
    })
}

pub fn function_action(name: &str) -> Option<crate::app::Action> {
    function(name).map(crate::app::Action::Function)
}

fn function(name: &str) -> Option<Function> {
    Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name))
}

fn calc(name: &str) -> Result<Calculation, String> {
    let c = match name.to_ascii_lowercase().as_str() {
        "none" => Calculation::None,
        "db" => Calculation::Db,
        "dbm" => Calculation::Dbm,
        "min" => Calculation::Min,
        "max" => Calculation::Max,
        "average" | "avg" => Calculation::Average,
        _ => return Err(format!("unknown calculation {name}")),
    };
    Ok(c)
}

fn expect(app: &App, w: &[&str]) -> Result<(), String> {
    let what = *w.first().ok_or("expect what?")?;
    let rest = w[1..].join(" ");
    let s = app.meter.settings();
    let (got, want) = match what {
        "function" => (s.function.name().to_string(), rest.to_ascii_uppercase()),
        "range" => {
            let got = match s.range {
                Range::Auto => "auto".to_string(),
                Range::Index(i) => format!("index {i}"),
            };
            if let Some(label) = rest.strip_prefix("label ") {
                (app.range_label(), label.to_string())
            } else {
                (got, rest.to_ascii_lowercase())
            }
        }
        "rate" => {
            let c = match app.meter.rate_in_force() {
                Rate::Slow => "S",
                Rate::Medium => "M",
                Rate::Fast => "F",
            };
            (c.to_string(), rest.to_ascii_uppercase())
        }
        "calc" => (app.meter.calculation().name().to_string(), rest.to_ascii_uppercase()),
        "rel" => ((if app.meter.rel() { "on" } else { "off" }).to_string(), rest.to_ascii_lowercase()),
        "sense" => {
            ((if app.meter.settings().power_sense { "on" } else { "off" }).to_string(), rest.to_ascii_lowercase())
        }
        // who controls the meter: the panel (local), or a program (remote, lockout)
        "control" => (
            match app.programs.mode {
                opendm858_dmm::scpi::RemoteMode::Local => "local",
                opendm858_dmm::scpi::RemoteMode::Remote => "remote",
                opendm858_dmm::scpi::RemoteMode::Lockout => "lockout",
            }
            .to_string(),
            rest.to_ascii_lowercase(),
        ),
        "screen" => (app.screen.name().to_string(), rest.to_ascii_lowercase()),
        "settings" => (app.settings_page().map_or("none".to_string(), |p| p.word()), rest.to_ascii_lowercase()),
        "overlays" => (app.overlay_words(), rest.to_ascii_lowercase()),
        "brightness" => (app.brightness.to_string(), rest),
        "trend_span" => (app.trend.span_label(), rest.clone()),
        "trend_points" => (app.meter.memory().span().len().to_string(), rest.clone()),
        "trend_view" => {
            let got = if app.trend.is_paused() { "paused" } else { "live" };
            (got.to_string(), rest.to_ascii_lowercase())
        }
        "trend_cursors" => (app.trend.cursors.iter().flatten().count().to_string(), rest.clone()),
        "trend_scale" => (app.trend.scale.word().to_string(), rest.to_ascii_lowercase()),
        "update" => (app.ota.status(), rest.clone()),
        "trend_zoom" => {
            let num = |i: usize, what: &str| -> Result<f64, String> {
                w.get(i).ok_or("trend_zoom Z [TOL]")?.parse().map_err(|_| format!("trend_zoom: {what} is not a number"))
            };
            let (z, tol) = (num(1, "Z")?, if w.len() > 2 { num(2, "TOL")? } else { 1e-9 });
            let is = app.trend.zoom_y;
            return if (is - z).abs() <= tol {
                Ok(())
            } else {
                Err(format!("trend_zoom is {is}, expected {z} within {tol}"))
            };
        }
        "section" => (app.section.word().to_string(), rest.to_ascii_lowercase()),
        "filter" => (crate::app::filter_name(&app.meter.filter()), rest.clone()),
        "readings" => (app.meter.snapshot().counters.readings.to_string(), rest.clone()),
        "lost" => (app.meter.snapshot().counters.lost.to_string(), rest.clone()),
        "stats_n" => (app.meter.statistics().n().to_string(), rest.clone()),
        "stats_mean" => {
            let want: f64 =
                w.get(1).ok_or("stats_mean V [TOL]")?.parse().map_err(|_| "stats_mean: V is not a number")?;
            let tol: f64 = w.get(2).map_or(Ok(1e-9), |t| t.parse()).map_err(|_| "stats_mean: TOL is not a number")?;
            let got = app.meter.statistics().mean();
            return if (got - want).abs() <= tol {
                Ok(())
            } else {
                Err(format!("stats_mean is {got}, expected {want} within {tol}"))
            };
        }
        "hold" => (app.meter.is_holding().to_string(), rest.to_ascii_lowercase()),
        // the calibration: the user's points of a range (`cal_mine dcv-0 2`), the guided step, the switch
        "cal_mine" => {
            let at = crate::app::calibration::CalRange::parse(w.get(1).ok_or("cal_mine RANGE N")?)
                .ok_or("cal_mine: no such range")?;
            let want = w.get(2).ok_or("cal_mine RANGE N")?;
            let got = app.cal.yours(at).to_string();
            return if got == *want {
                Ok(())
            } else {
                Err(format!("cal_mine {} is {got}, expected {want}", at.word()))
            };
        }
        "cal_pop" => (
            app.cal.pop.as_ref().map_or("none".to_string(), |p| match p.phase {
                crate::app::calibration::PopPhase::Run => "measuring".into(),
                crate::app::calibration::PopPhase::Done => "done".into(),
                crate::app::calibration::PopPhase::Set => "set".into(),
            }),
            rest.to_ascii_lowercase(),
        ),
        // a power step: none (its page not open), set, measuring, done (a result to save) or refused
        "power_cal" => (
            app.cal.power.as_ref().map_or("none".to_string(), |s| {
                let state = match (s.running(), &s.result, &s.refused) {
                    (true, _, _) => "measuring",
                    (false, Some(_), _) => "done",
                    (false, None, Some(_)) => "refused",
                    _ => "set",
                };
                state.to_string()
            }),
            rest.to_ascii_lowercase(),
        ),
        // how many of power's points are the user's
        "power_points" => (app.cal.power_count().to_string(), rest.clone()),
        "display" => (app.main_text(), rest.clone()),
        // the power functions' newest reading: watts, its volts and amps, their RMS, the status bits
        "power" => (
            app.newest.as_ref().and_then(|r| r.power.map(|p| (r, p))).map_or("none".to_string(), |(r, p)| {
                format!(
                    "{:e} {:e} {:e} {:e} {:e} {:#x}",
                    r.raw,
                    p.volts,
                    p.amps,
                    p.volts_rms,
                    p.amps_rms,
                    r.status.bits()
                )
            }),
            rest.clone(),
        ),
        "spec" => (app.spec().text(), rest.clone()),
        // the power functions' column beside the reading, its lines joined by " | " (`5.02 V | 84.60 mA`, AC power's
        // `PF 0.870 | 0.540 VA` after them, a reading without a number's reason); `none` in the other functions
        "power_column" => (app.power_text().map_or("none".to_string(), |t| t.text()), rest.clone()),
        // the Energy view as one line: `Energy 208.45 uWh | Charge 46.199 uAh | Time 0:17 | Average power ... | Since
        // 16:44:11`, `| Without a reading 0:04` after it while there was any
        "energy" => (app.energy_text().text(), rest.clone()),
        // a frequency's or a period's other value and what came with the count: `Period 1.0003 ms | Duty cycle 50.0 %
        // | Pulse width 500.15 us`; `none` in the other functions
        "counter" => (app.counter_text().map_or("none".to_string(), |t| t.text()), rest.clone()),
        // the input line and its warning: DC volts `Input 10 MOhm`, `Input 10 MOhm | Peaks over range`; AC volts
        // ` | Peaks over range`; `none` elsewhere
        "input" => (
            app.input_line().map_or("none".to_string(), |(z, w)| w.map_or(z.clone(), |w| format!("{z} | {w}"))),
            rest.clone(),
        ),
        "second_display" => (app.second_text(), rest.clone()),
        "second" => {
            let got = app.second.as_ref().map_or("OFF".to_string(), |s| s.meter.settings().function.name().to_string());
            (got, rest.to_ascii_uppercase())
        }
        "beeper" => (if app.beeper { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        // Display > Bar graph, and whether the reading card has its band under the digits
        "bar" => (if app.bar_on { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        "card_band" => (if app.card_band() { "yes" } else { "no" }.to_string(), rest.to_ascii_lowercase()),
        // the limit test's sound: the last tune played (`chime`, `fail`, `none`), and how many have played
        "tune" => (app.limit.last_tune.map_or("none", |t| t.word()).to_string(), rest.to_ascii_lowercase()),
        "tunes" => (app.limit.tunes_played.to_string(), rest.to_string()),
        "curtain" => {
            let got = match app.curtain() {
                None => "shut",
                Some(None) => "open",
                Some(Some(pane)) => pane.word(),
            };
            (got.to_string(), rest.to_ascii_lowercase())
        }
        "messages" => (app.messages().len().to_string(), rest.clone()),
        "message" => {
            return if app.messages().iter().any(|m| m.text.contains(&rest) || m.detail.contains(&rest)) {
                Ok(())
            } else {
                let all: Vec<String> = app.messages().iter().map(|m| format!("{} ({})", m.text, m.detail)).collect();
                Err(format!("no message contains {rest:?}; there are: {}", all.join("; ")))
            };
        }
        "lock" => (if app.touch_lock { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        "logging" => (if app.is_logging() { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        "remote" => (if app.remote_access.control { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        "stick" => (app.stick().map_or("none".to_string(), |s| s.title().to_string()), rest.clone()),
        "clock" => {
            let now = app.local();
            let got =
                if app.clock_is_set() { format!("{} {}", now.date(), now.hour_minute()) } else { "lost".to_string() };
            (got, rest.clone())
        }
        "offset" => (crate::app::offset_text(app.utc_offset_min), rest.clone()),
        "warmup" => (app.warmup.state().word().to_string(), rest.to_ascii_lowercase()),
        "itemp" => (app.internal_temp_text(), rest.to_ascii_lowercase()),
        "toast" => {
            return if app.toast.contains(&rest) {
                Ok(())
            } else {
                Err(format!("toast is {:?}, expected it to contain {:?}", app.toast, rest))
            };
        }
        other => return Err(format!("unknown check {other}")),
    };
    if got == want {
        Ok(())
    } else {
        Err(format!("{what} is {got:?}, expected {want:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_drives_the_meter_and_checks_it() {
        let mut app = App::new();
        // 10 V sits on the 10 V range (the auto range keeps 10 % overrange); one step up is the 100 V range, which
        // still reads 10 V
        let script = "\
key dcv
input 10
expect function DCV
expect range auto
expect range label AUTO 10 V
expect display 10.000 V
key up
expect range index 3
expect range label 100 V
expect display 10.00 V
key math
expect overlays list:math
calc max
expect calc MAX
rel on
expect rel on
key auto
expect calc NONE
expect rel on
expect range auto
";
        run(&mut app, script).unwrap();
    }

    #[test]
    fn a_failing_check_names_its_line() {
        let mut app = App::new();
        let err = run(&mut app, "key dcv\nexpect function ACV\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
        assert!(err.contains("ACV"), "{err}");
    }

    #[test]
    fn taps_go_through_the_same_controls_as_the_keys() {
        let mut app = App::new();
        run(&mut app, "press Math\nexpect overlays list:math\npress Math\nexpect overlays none\nkey measure\nexpect screen functions\n").unwrap();
        let back = crate::ui::layout::body(&app).into_iter().find(|b| b.label == "Back").unwrap().rect;
        run(&mut app, &format!("tap {} {}\nexpect screen main\n", back.x + 4, back.y + 4)).unwrap();
    }

    #[test]
    fn the_2nd_display_swap_and_the_beeper_are_scriptable() {
        let mut app = App::new();
        run(
            &mut app,
            "key 2nd\nexpect screen second\nsecond acv\nexpect second ACV\ninput 2.5\nexpect second_display 2.500 V\n\
             key display\nexpect settings display\nkey back\nkey beeper\nexpect beeper off\nkey beeper\nexpect beeper on\n",
        )
        .unwrap();
        run(&mut app, "key back\nkey swap\nexpect function ACV\nexpect second DCV\n").unwrap();
    }

    #[test]
    fn the_rate_button_opens_a_dropdown_that_sets_the_rate() {
        let mut app = App::new();
        run(&mut app, "press MEDIUM").unwrap();
        assert!(app.list_open(crate::app::ListKind::Rate));
        run(&mut app, "press FAST\nexpect rate F\n").unwrap();
        assert!(!app.list_open(crate::app::ListKind::Rate));
    }

    #[test]
    fn a_script_on_the_simulated_clock_fills_the_trend_the_same_way_every_run() {
        let trend = || {
            let mut app = App::start(
                crate::app::CoreMeter::stepped(Profile::Dm858, crate::app::SIM_INPUT),
                None,
                crate::app::Clock::sim(FRAME),
            );
            run(&mut app, "input 0.05\nframes 20\ninput 0.07\nframes 20\nkey rate\n").unwrap();
            let mem = app.meter.memory();
            let span = mem.span();
            mem.range(span.first, span.total).map(|r| (r.t_ns, r.value.to_bits(), r.status)).collect::<Vec<_>>()
        };
        let first = trend();
        assert!(first.len() >= 30, "{} samples", first.len());
        assert_eq!(first, trend());
    }

    #[test]
    fn the_internal_temperature_and_the_warmup_are_scriptable() {
        let mut app = App::new();
        run(
            &mut app,
            "expect warmup unknown\nexpect itemp none\n\
             itemp 30 2\nitemp 35 2\nexpect warmup warming\nexpect itemp 35.0\n\
             itemp 38.24 10\nexpect warmup settled\nexpect itemp 38.2\n\
             itemp 39 1\nitemp 40 1\nitemp 41 1\nitemp 42 1\nitemp 43 1\nitemp 44 1\nitemp 45 1\nitemp 46 1\nitemp 47 1\nitemp 48 1\n\
             expect warmup warming\n",
        )
        .unwrap();
        let err = run(&mut app, "itemp warm\n").unwrap_err();
        assert!(err.contains("not a number"), "{err}");
    }

    #[test]
    fn the_reference_read_out_is_checked_as_text() {
        let mut app = App::new();
        run(&mut app, "expect display 100.00 mV\nexpect rate M\nexpect calc NONE\n").unwrap();
    }
}
