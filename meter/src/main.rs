// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! opendm858: the DM858 meter screen (1024 x 600) with the OpenDM858 renderer.
//!
//!   opendm858 --script FILE     run a test script headless (see src/script.rs); exit 1 on the first failed check
//!   opendm858 --shot FILE.png   write the start screen as PNG and exit
//!   opendm858 --fb-test PATH    colour bands on a framebuffer (red, green, blue, white), to check the colour order
//!   opendm858 --repl [--fb PATH]  commands from stdin
//!   opendm858 --live [--fb PATH] [--input V] [--function NAME]   run continuously, redraw every 200 ms, one per line (the same as the scripts), a status line after each
//!                               and the errors on stderr; for a unit reached over the network or a serial line
//!
//! No display or panel backend exists yet: without one of the options above the program refuses to start, as
//! `opendm858-dmmd` refuses `--device` until the front end is real.

mod app;
mod keyboard;
mod screen;
mod script;
mod theme;
mod net;

use app::App;


#[derive(Clone, Debug, Default)]
struct HwOpts {
    device: Option<String>,
    actuate_hy3131: bool,
    actuate_595: bool,
}

fn main() {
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
        live(Some("/dev/fb0"), None, None, hw);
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
        let mut app = make_app(hw);
        match script::run(&mut app, &text) {
            Ok(()) => println!("ok {path}"),
            Err(e) => {
                eprintln!("FAIL {path} {e}");
                std::process::exit(1);
            }
        }
    } else if flag("--live") {
        live(
            value("--fb").as_deref(),
            value("--input").as_deref(),
            value("--function").as_deref(),
            hw,
        );
    } else if let Some(path) = value("--fb-test") {
        fb_test(&path);
    } else if flag("--hy3131-probe") {
        let dev = value("--spidev")
            .or_else(|| hw.device.clone())
            .unwrap_or_else(|| "/dev/spidev0.0".to_string());
        let len: usize = value("--len").and_then(|v| v.parse().ok()).unwrap_or(16);
        let count: usize = value("--count").and_then(|v| v.parse().ok()).unwrap_or(5);
        hy3131_probe(&dev, len, count);
    } else if flag("--repl") {
        repl(value("--fb").as_deref(), hw);
    } else if let Some(path) = value("--shot") {
        let app = make_app(hw);
        let mut cv = opendm858_render::Canvas::new(screen::W, screen::H);
        screen::draw(&app, &mut cv, &opendm858_render::Fonts::load());
        if let Err(e) = std::fs::write(&path, opendm858_render::png::png_of(&cv)) {
            eprintln!("opendm858: {path}: {e}");
            std::process::exit(2);
        }
        println!("shot {path}");
    } else {
        eprintln!(
            "opendm858: use --script FILE, --shot FILE.png, --live [--fb /dev/fb0], --repl, or --hy3131-probe\n\
             hardware: --device /dev/spidev0.0 [--actuate-hy3131] [--actuate-595]\n\
             env: OPEN_DM_DEVICE, OPEN_DM_ACTUATE_HY3131=1, OPEN_DM_ACTUATE_595=1\n\
             safety: 595 actuation off by default; 10A/r6 and 2WR r6 always rejected"
        );
        std::process::exit(2);
    }
}

fn hw_opts(_args: &[String], value: &dyn Fn(&str) -> Option<String>, flag: &dyn Fn(&str) -> bool) -> HwOpts {
    let env_bool = |k: &str| matches!(std::env::var(k).as_deref(), Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes") | Ok("on"));
    HwOpts {
        device: value("--device").or_else(|| std::env::var("OPEN_DM_DEVICE").ok().filter(|s| !s.is_empty())),
        actuate_hy3131: flag("--actuate-hy3131") || env_bool("OPEN_DM_ACTUATE_HY3131"),
        actuate_595: flag("--actuate-595") || env_bool("OPEN_DM_ACTUATE_595"),
    }
}

fn make_app(hw: HwOpts) -> App {
    if let Some(dev) = hw.device.as_deref() {
        #[cfg(target_os = "linux")]
        {
            match app::Front::hardware(dev, hw.actuate_hy3131, hw.actuate_595) {
                Ok(front) => {
                    eprintln!(
                        "opendm858: hardware front end {dev} (hy3131={}, 595={})",
                        hw.actuate_hy3131, hw.actuate_595
                    );
                    return App::with_front(front);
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
    App::new()
}
/// Puts a canvas on a 24-bit framebuffer (stride = 3 bytes per pixel, bytes B G R, as the stock panel expects).
/// The disp2 fbdev has no fb_write, so the frame reaches the panel through an mmap of the framebuffer.
fn present(path: &str, cv: &opendm858_render::Canvas) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let frame = (screen::W * screen::H * 3) as usize;
    let size = frame * 2; // double-buffered fb: write both so the pan always shows the meter
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            f.as_raw_fd(),
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    let dst = unsafe { std::slice::from_raw_parts_mut(ptr as *mut u8, size) };
    for (i, p) in cv.px.iter().enumerate() {
        let o = i * 3;
        let r = (*p >> 16) as u8;
        let g = (*p >> 8) as u8;
        let b = *p as u8;
        dst[o] = r;
        dst[o + 1] = g;
        dst[o + 2] = b;
        let o2 = frame + o;
        dst[o2] = r;
        dst[o2 + 1] = g;
        dst[o2 + 2] = b;
    }
    unsafe { libc::munmap(ptr, size) };
    Ok(())
}

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

struct TouchInput {
    fds: Vec<i32>,
    bufs: Vec<Vec<u8>>,
    x: i32,
    y: i32,
    down: bool,
    touch_active: bool,
    tap: Option<(i32, i32)>,
}

impl TouchInput {
    fn open() -> Self {
        let mut fds = Vec::new();
        let mut paths: Vec<_> = std::fs::read_dir("/dev/input")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with("event")).unwrap_or(false))
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(f) = std::fs::OpenOptions::new().read(true).open(&p) {
                use std::os::unix::io::AsRawFd;
                let fd = f.as_raw_fd();
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                    }
                }
                std::mem::forget(f); // keep fd open for process lifetime
                eprintln!("opendm858: touch input {}", p.display());
                fds.push(fd);
            }
        }
        Self {
            bufs: vec![Vec::new(); fds.len()],
            fds,
            x: screen::W / 2,
            y: screen::H / 2,
            down: false,
            touch_active: false,
            tap: None,
        }
    }

    fn poll(&mut self) -> Option<(i32, i32)> {
        self.tap = None;
        let evsz = std::mem::size_of::<libc::input_event>();
        let mut tmp = [0u8; 256 * 24];
        for i in 0..self.fds.len() {
            loop {
                let n = unsafe { libc::read(self.fds[i], tmp.as_mut_ptr() as *mut _, tmp.len()) };
                if n <= 0 {
                    break;
                }
                self.bufs[i].extend_from_slice(&tmp[..n as usize]);
            }
            while self.bufs[i].len() >= evsz {
                let ev = unsafe { std::ptr::read_unaligned(self.bufs[i].as_ptr() as *const libc::input_event) };
                self.bufs[i].drain(..evsz);
                match ev.type_ as u16 {
                    EV_ABS => match ev.code as u16 {
                        ABS_MT_POSITION_X | ABS_X => self.x = ev.value.clamp(0, screen::W - 1),
                        ABS_MT_POSITION_Y | ABS_Y => self.y = ev.value.clamp(0, screen::H - 1),
                        ABS_MT_TRACKING_ID => {
                            if ev.value == -1 {
                                if self.touch_active {
                                    self.tap = Some((self.x, self.y));
                                }
                                self.touch_active = false;
                                self.down = false;
                            } else {
                                self.touch_active = true;
                                self.down = true;
                            }
                        }
                        _ => {}
                    },
                    EV_KEY => {
                        if ev.code as u16 == BTN_TOUCH {
                            if ev.value != 0 {
                                self.down = true;
                                self.touch_active = true;
                            } else {
                                if self.down || self.touch_active {
                                    self.tap = Some((self.x, self.y));
                                }
                                self.down = false;
                                self.touch_active = false;
                            }
                        }
                    }
                    EV_SYN => {
                        if ev.code as u16 == SYN_REPORT {
                            // state committed; tap already recorded on release if any
                        }
                    }
                    _ => {}
                }
            }
            // drop oversized partial buffer defensively
            if self.bufs[i].len() > evsz * 64 {
                self.bufs[i].clear();
            }
        }
        self.tap
    }
}

struct PanelInput {
    fd: Option<i32>,
    parser: opendm858_hal::dm858::panel::FrameParser,
    buf: [u8; 256],
}

impl PanelInput {
    fn open(path: &str) -> Self {
        let fd = Self::open_port(path);
        let msg = match fd {
            Some(fdv) => format!("opendm858: panel input {path} fd={fdv}"),
            None => format!("opendm858: panel input {path}: not available"),
        };
        eprintln!("{msg}");
        if let Ok(mut logf) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/opendm858-panel.log") {
            use std::io::Write;
            let _ = writeln!(logf, "{msg}");
        }
        Self {
            fd,
            parser: opendm858_hal::dm858::panel::FrameParser::new(),
            buf: [0u8; 256],
        }
    }

    #[cfg(target_os = "linux")]
    fn open_port(path: &str) -> Option<i32> {
        use std::os::unix::io::AsRawFd;
        let f = std::fs::OpenOptions::new().read(true).write(true).open(path).ok()?;
        let fd = f.as_raw_fd();
        unsafe {
            let mut tio: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut tio) != 0 {
                return None;
            }
            libc::cfmakeraw(&mut tio);
            let baud: libc::speed_t = 0o010012; // B1500000
            libc::cfsetispeed(&mut tio, baud);
            libc::cfsetospeed(&mut tio, baud);
            tio.c_cflag |= libc::CLOCAL | libc::CREAD | libc::CS8;
            tio.c_cflag &= !(libc::PARENB | libc::CSTOPB | libc::CRTSCTS);
            if libc::tcsetattr(fd, libc::TCSANOW, &tio) != 0 {
                return None;
            }
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        std::mem::forget(f); // keep fd open for process lifetime
        Some(fd)
    }

    #[cfg(not(target_os = "linux"))]
    fn open_port(_path: &str) -> Option<i32> {
        None
    }

    fn poll(&mut self) -> Vec<opendm858_hal::dm858::panel::Frame> {
        let mut out = Vec::new();
        let Some(fd) = self.fd else { return out };
        loop {
            let n = unsafe { libc::read(fd, self.buf.as_mut_ptr() as *mut _, self.buf.len()) };
            if n <= 0 {
                break;
            }
            self.parser.push(&self.buf[..n as usize]);
        }
        loop {
            match self.parser.next() {
                Ok(Some(f)) => out.push(f),
                Ok(None) => break,
                Err(e) => {
                    eprintln!("opendm858: panel frame error: {e:?}");
                    if let Ok(mut logf) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/opendm858-panel.log") {
                        use std::io::Write;
                        let _ = writeln!(logf, "frame_error: {e:?}");
                    }
                }
            }
        }
        out
    }

    fn send(&self, frame: &opendm858_hal::dm858::panel::Frame) {
        let Some(fd) = self.fd else { return };
        let buf = frame.encode();
        unsafe {
            libc::write(fd, buf.as_ptr() as *const _, buf.len());
        }
    }
}

fn panel_frame_log(f: opendm858_hal::dm858::panel::Frame) -> String {
    use opendm858_hal::dm858::panel::{get_group, key};
    let name = if f.group == get_group::KEYCODE {
        match f.code {
            key::DCV => "DCV",
            key::DCI => "DCI",
            key::TWO_WIRE => "2WR",
            key::CONT => "CONT",
            key::SECOND => "2ND",
            key::ACV => "ACV",
            key::ACI => "ACI",
            key::CAP => "CAP",
            key::FREQ => "FREQ",
            key::SHIFT => "SHIFT",
            key::BACK => "BACK",
            key::OK => "OK",
            key::TRIG => "TRIG",
            key::UTILITY => "UTILITY",
            key::MATH => "MATH",
            key::SAVE => "SAVE",
            key::MEAS => "MEAS",
            key::HELP => "HELP",
            key::RUN_HOLD => "RUN_HOLD",
            key::SINGLE => "SINGLE",
            key::UP => "UP",
            key::LEFT => "LEFT",
            key::RIGHT => "RIGHT",
            key::DOWN => "DOWN",
            key::AUTO => "AUTO",
            key::POWER => "POWER",
            _ => "UNKNOWN",
        }
    } else {
        match f.group {
            get_group::PDPOWER => "PDPOWER",
            get_group::SYSTEM => "SYSTEM",
            _ => "GROUP",
        }
    };
    format!("group={} code=0x{:02x} event=0x{:02x} name={name}", f.group, f.code, f.event)
}

fn panel_led_sync(panel: &PanelInput, app: &app::App, last: &mut u32, shift: bool, single: bool) {
    use opendm858_hal::dm858::panel::{led, send_group, Frame};
    let f = app.meter.settings().function;
    let mut want: u32 = 0;
    let bit = |id: u8| 1u32 << (id as u32);
    match f {
        opendm858_dmm::Function::Dcv => want |= bit(led::DCV),
        opendm858_dmm::Function::Acv => want |= bit(led::ACV),
        opendm858_dmm::Function::Dci => want |= bit(led::DCI),
        opendm858_dmm::Function::Aci => want |= bit(led::ACI),
        opendm858_dmm::Function::Ohm2 => want |= bit(led::TWO_WIRE),
        opendm858_dmm::Function::Ohm4 => want |= bit(led::FOUR_WIRE),
        opendm858_dmm::Function::Cont => want |= bit(led::CONT),
        opendm858_dmm::Function::Diode => want |= bit(led::DIODE),
        opendm858_dmm::Function::Cap => want |= bit(led::CAP),
        opendm858_dmm::Function::Freq => want |= bit(led::FREQ),
        opendm858_dmm::Function::Period => want |= bit(led::PERIOD),
        opendm858_dmm::Function::Sensor => want |= bit(led::SENSOR),
    }
    // RUN LED inverted: on when running, off when hold.
    if !app.meter.is_holding() {
        want |= bit(led::RUN_HOLD);
    }
    if single || app.meter.is_single_armed() {
        want |= bit(led::SINGLE);
    }
    if app.second.is_some() {
        want |= bit(led::SECOND);
    }
    if shift {
        want |= bit(led::SHIFT);
    }
    if *last == want {
        return;
    }
    *last = want;
    // LED_MODE2: code=led id, event=on/off
    for id in 0u8..=16u8 {
        let on = (want & bit(id)) != 0;
        panel.send(&Frame::new(send_group::LED_MODE2, id, if on { 1 } else { 0 }));
    }
}

fn panel_action(app: &app::App, f: opendm858_hal::dm858::panel::Frame, shift: &mut bool) -> Option<app::Action> {
    use opendm858_hal::dm858::panel::{get_group, key};
    if f.group != get_group::KEYCODE {
        return None;
    }
    // DM858 panel: observed short press = 0x0a then 0x0b (release). Dispatch on press only.
    // Hold/repeat semantics not yet confirmed on hardware.
    if f.event != 0x0a {
        return None;
    }
    let menu_open = app.menu_page.is_some();
    let range_open = app.range_dropdown;

    if f.code == key::SHIFT {
        *shift = !*shift;
        return None;
    }

    let shift_active = *shift;
    // Clear shift on mode change/combo; keep for non-mode keys? "2-е/смена режима off".
    let mut clear_shift = false;

    let action = match f.code {
        key::DCV => { clear_shift = shift_active; app::Action::Function(opendm858_dmm::Function::Dcv) }
        key::DCI => { clear_shift = shift_active; app::Action::Function(opendm858_dmm::Function::Dci) }
        key::TWO_WIRE => {
            clear_shift = shift_active;
            if shift_active { app::Action::Function(opendm858_dmm::Function::Ohm4) }
            else { app::Action::Function(opendm858_dmm::Function::Ohm2) }
        }
        key::CONT => {
            clear_shift = shift_active;
            if shift_active { app::Action::Function(opendm858_dmm::Function::Diode) }
            else { app::Action::Function(opendm858_dmm::Function::Cont) }
        }
        key::SECOND => {
            clear_shift = shift_active;
            if shift_active { app::Action::Unsupported("PRESET (panel)") }
            else { app::Action::Screen(app::Screen::Second) }
        }
        key::ACV => { clear_shift = shift_active; app::Action::Function(opendm858_dmm::Function::Acv) }
        key::ACI => { clear_shift = shift_active; app::Action::Function(opendm858_dmm::Function::Aci) }
        key::CAP => {
            clear_shift = shift_active;
            if shift_active { app::Action::Function(opendm858_dmm::Function::Sensor) }
            else { app::Action::Function(opendm858_dmm::Function::Cap) }
        }
        key::FREQ => {
            clear_shift = shift_active;
            if shift_active { app::Action::Function(opendm858_dmm::Function::Period) }
            else { app::Action::Function(opendm858_dmm::Function::Freq) }
        }
        key::BACK => app::Action::Back,
        key::OK => {
            if menu_open || range_open {
                app::Action::Unsupported("OK (menu/range select not wired)")
            } else {
                app::Action::Unsupported("OK (panel)")
            }
        }
        key::TRIG => app::Action::Screen(app::Screen::Trigger),
        key::UTILITY => app::Action::Screen(app::Screen::Utility),
        key::MATH => app::Action::Screen(app::Screen::Math),
        key::SAVE => app::Action::Unsupported("SAVE (panel)"),
        key::MEAS => app::Action::Screen(app::Screen::Functions),
        key::HELP => app::Action::Unsupported("HELP (panel)"),
        key::RUN_HOLD => app::Action::RunHold,
        key::SINGLE => app::Action::Single,
        key::UP => {
            if menu_open || range_open {
                app::Action::Unsupported("UP (menu nav not wired)")
            } else {
                app::Action::RangeUp
            }
        }
        key::LEFT => app::Action::Back,
        key::RIGHT => {
            if menu_open || range_open {
                app::Action::Unsupported("RIGHT (menu nav not wired)")
            } else {
                app::Action::Unsupported("RIGHT (panel)")
            }
        }
        key::DOWN => {
            if menu_open || range_open {
                app::Action::Unsupported("DOWN (menu nav not wired)")
            } else {
                app::Action::RangeDown
            }
        }
        key::AUTO => app::Action::Auto,
        key::POWER => app::Action::Unsupported("POWER (panel)"),
        _ => return Some(app::Action::Unsupported("unknown panel key")),
    };
    if clear_shift {
        *shift = false;
    }
    Some(action)
}

fn set_nonblock_fd(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// Probe HY3131 over spidev: perform raw AcqData reads and print unpacked bytes as hex.
/// This is a passive read-only diagnostic (no register writes, no relay control).
fn hy3131_probe(path: &str, len: usize, count: usize) {
    #[cfg(target_os = "linux")]
    {
        use opendm858_hal::dm858::frontend::spidev::SpiDev;
        let dev = match SpiDev::open(path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("hy3131-probe: open {path}: {e}");
                std::process::exit(2);
            }
        };
        println!("hy3131-probe: opened {path}, acq_data len={len}, count={count}");
        for i in 0..count {
            let mut buf = vec![0u8; len];
            match dev.acq_data(&mut buf) {
                Ok(()) => {
                    let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                    println!("acq[{i}]: {hex}");
                }
                Err(e) => {
                    eprintln!("acq[{i}]: error: {e}");
                    std::process::exit(1);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Also try reading a few registers (passive reads) for visibility.
        for cmd in [0x00u8, 0x30u8, 0x14u8] {
            let mut b = [0u8; 1];
            match dev.read_data(cmd, &mut b) {
                Ok(()) => println!("reg_read cmd=0x{cmd:02x} -> 0x{:02x}", b[0]),
                Err(e) => println!("reg_read cmd=0x{cmd:02x} -> error: {e}"),
            }
        }
        return;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (path, len, count);
        eprintln!("hy3131-probe: only supported on Linux");
        std::process::exit(2);
    }
}

/// Continuous measurement and redraw, like a running meter, until killed (SIGTERM/SIGINT). `--input` and `--function`
/// set the initial state; `--fb` puts it on a framebuffer. Works with simulated or hardware front end.
fn live(fb: Option<&str>, input: Option<&str>, function: Option<&str>, hw: HwOpts) {
    let fonts = opendm858_render::Fonts::load();
    let mut app = make_app(hw);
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

/// Four bands, red green blue white, for two seconds: shows the colour order of the panel.
fn fb_test(path: &str) {
    let mut cv = opendm858_render::Canvas::new(screen::W, screen::H);
    let colors = [opendm858_render::rgb(255, 0, 0), opendm858_render::rgb(0, 255, 0), opendm858_render::rgb(0, 0, 255), opendm858_render::rgb(255, 255, 255)];
    for (i, c) in colors.iter().enumerate() {
        let w = screen::W / 4;
        cv.fill(opendm858_render::Rect::new(i as i32 * w, 0, w, screen::H), *c);
    }
    if let Err(e) = present(path, &cv) {
        eprintln!("opendm858: {path}: {e}");
        std::process::exit(2);
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
}

/// Reads commands from stdin until EOF or `quit`. A refused command is reported and does not end the session.
/// With `fb`, the screen is drawn on that framebuffer after each command.
fn repl(fb: Option<&str>, hw: HwOpts) {
    use std::io::BufRead;
    let fonts = opendm858_render::Fonts::load();
    let mut app = make_app(hw);
    let mut cv = opendm858_render::Canvas::new(screen::W, screen::H);
    let draw = |app: &App, cv: &mut opendm858_render::Canvas| {
        screen::draw(app, cv, &fonts);
        if let Some(p) = fb {
            if let Err(e) = present(p, cv) {
                eprintln!("opendm858: {p}: {e}");
            }
        }
    };
    draw(&app, &mut cv);
    println!("{}", app.status());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line == "quit" || line == "exit" {
            break;
        }
        match script::line(&mut app, &fonts, line) {
            Ok(()) => {}
            Err(e) => eprintln!("error: {e}"),
        }
        draw(&app, &mut cv);
        if !app.toast.is_empty() {
            println!("toast: {}", app.toast);
        }
        println!("{}", app.status());
    }
}
