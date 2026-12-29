// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The front panel: key frames from the panel MCU's serial port, and its LEDs.

use crate::app;
use crate::app::settings::{Page, SettingsSection};
use log::{error, info, warn};

pub(crate) struct PanelInput {
    fd: Option<i32>,
    parser: opendm858_hal::dm858::panel::FrameParser,
    buf: [u8; 256],
}

impl PanelInput {
    pub(crate) fn open(path: &str) -> Self {
        let fd = Self::open_port(path);
        match fd {
            Some(fd) => info!("panel input {path} fd={fd}"),
            None => info!("panel input {path}: not available"),
        }
        Self { fd, parser: opendm858_hal::dm858::panel::FrameParser::new(), buf: [0u8; 256] }
    }

    #[cfg(target_os = "linux")]
    fn open_port(path: &str) -> Option<i32> {
        use std::os::unix::io::AsRawFd;
        let f = std::fs::OpenOptions::new().read(true).write(true).open(path).ok()?;
        let fd = f.as_raw_fd();
        // SAFETY: termios is plain data (all zero a valid value of it), filled by tcgetattr and given back to
        // tcsetattr; `fd` is the port's, open for the calls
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
        }
        crate::sys::set_nonblocking(fd);
        std::mem::forget(f); // keep fd open for process lifetime
        Some(fd)
    }

    #[cfg(not(target_os = "linux"))]
    fn open_port(_path: &str) -> Option<i32> {
        None
    }

    pub(crate) fn poll(&mut self) -> Vec<opendm858_hal::dm858::panel::Frame> {
        let mut out = Vec::new();
        let Some(fd) = self.fd else { return out };
        loop {
            let n = crate::sys::read_now(fd, &mut self.buf);
            if n == 0 {
                break;
            }
            self.parser.push(&self.buf[..n]);
        }
        loop {
            match self.parser.next_frame() {
                Ok(Some(f)) => out.push(f),
                Ok(None) => break,
                Err(e) => warn!("panel frame error: {e:?}"),
            }
        }
        out
    }

    /// Writes the whole frame, waiting up to [`SEND_WAIT`] for the port to take it: the port does not block, and a
    /// frame is all or nothing to the controller (a lost CANCEL lets it switch the meter off).
    fn send(&self, frame: &opendm858_hal::dm858::panel::Frame) -> std::io::Result<()> {
        let Some(fd) = self.fd else {
            return Err(std::io::Error::new(std::io::ErrorKind::NotConnected, "no panel port"));
        };
        let buf = frame.encode();
        let until = std::time::Instant::now() + SEND_WAIT;
        let mut done = 0;
        while done < buf.len() {
            let rest = &buf[done..];
            // SAFETY: the port's descriptor stays open for the process; `rest` is valid for the call
            let n = unsafe { libc::write(fd, rest.as_ptr().cast(), rest.len()) };
            if n > 0 {
                done += n as usize;
                continue;
            }
            let e = std::io::Error::last_os_error();
            let full = n == 0 || matches!(e.raw_os_error(), Some(libc::EAGAIN | libc::EINTR));
            if !full || std::time::Instant::now() >= until {
                return Err(if full {
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "the port stayed full")
                } else {
                    e
                });
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(())
    }
}

/// How long a frame may wait for room in the port's buffer: at 1.5 Mbaud a few frames go out in well under that.
const SEND_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

pub(crate) fn panel_frame_log(f: opendm858_hal::dm858::panel::Frame) -> String {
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

/// The front panel controller's CANCEL (`POWER_CMD`): it stops the switch-off a press of the power key starts.
pub(crate) fn power_cancel_frame() -> opendm858_hal::dm858::panel::Frame {
    use opendm858_hal::dm858::panel::{power_cmd, send_group, Frame};
    Frame::new(send_group::POWER_CMD, power_cmd::CANCEL, 0)
}

impl PanelInput {
    /// Tells the front panel's controller that the power menu was cancelled: the meter stays on.
    pub(crate) fn cancel_power_off(&self) {
        match self.send(&power_cancel_frame()) {
            Ok(()) => info!("panel: power menu cancelled, POWER_CMD CANCEL sent"),
            Err(e) => error!("panel: power menu cancelled, POWER_CMD CANCEL NOT sent: {e}"),
        }
    }
}

pub(crate) fn panel_led_sync(panel: &PanelInput, app: &app::App, last: &mut u32, shift: bool) {
    use opendm858_hal::dm858::panel::{led, send_group, Frame};
    if panel.fd.is_none() {
        return;
    }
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
        // the stock has no power: no LED of its own
        opendm858_dmm::Function::DcPower | opendm858_dmm::Function::AcPower => {}
    }
    // RUN LED inverted: on when running, off when hold.
    if !app.meter.is_holding() {
        want |= bit(led::RUN_HOLD);
    }
    if app.meter.is_single() {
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
    // LED_MODE2: code=led id, event=on/off; what the port did not take is sent again on the next call
    let sent = (0u8..=16u8).all(|id| {
        let on = (want & bit(id)) != 0;
        panel.send(&Frame::new(send_group::LED_MODE2, id, if on { 1 } else { 0 })).is_ok()
    });
    if sent {
        *last = want;
    }
}

/// What a key of the front panel does; nothing as it is let go. SHIFT turns itself on and off, and goes off with the
/// function it picked.
pub(crate) fn panel_action(
    app: &app::App,
    f: opendm858_hal::dm858::panel::Frame,
    shift: &mut bool,
) -> Option<app::Action> {
    use app::Action;
    use opendm858_dmm::Function;
    use opendm858_hal::dm858::panel::{get_group, key};
    // 0x0a as a key goes down, 0x0b as it comes up
    if f.group != get_group::KEYCODE || f.event != 0x0a {
        return None;
    }
    // a program has the meter: SHIFT is LOCAL, as on Keysight's meters; every other key is locked and says so
    if app.program_has_meter() {
        *shift = false;
        return Some(if f.code == key::SHIFT { Action::Local } else { Action::Locked });
    }
    if f.code == key::SHIFT {
        *shift = !*shift;
        return None;
    }
    // the function keys: alone, and after SHIFT
    let function = match f.code {
        key::DCV => Some((Function::Dcv, Function::Dcv)),
        key::DCI => Some((Function::Dci, Function::Dci)),
        key::ACV => Some((Function::Acv, Function::Acv)),
        key::ACI => Some((Function::Aci, Function::Aci)),
        key::TWO_WIRE => Some((Function::Ohm2, Function::Ohm4)),
        key::CONT => Some((Function::Cont, Function::Diode)),
        key::CAP => Some((Function::Cap, Function::Sensor)),
        key::FREQ => Some((Function::Freq, Function::Period)),
        _ => None,
    };
    if let Some((alone, shifted)) = function {
        return Some(Action::Function(if std::mem::take(shift) { shifted } else { alone }));
    }
    Some(match f.code {
        key::SECOND if std::mem::take(shift) => Action::NoFunction("PRESET"),
        key::SECOND => Action::Screen(app::Screen::Second),
        key::UP | key::DOWN if app.settings_page().is_some() => Action::NoFunction("This key"),
        key::UP => Action::RangeUp,
        key::DOWN => Action::RangeDown,
        key::AUTO => Action::Auto,
        key::BACK | key::LEFT => Action::Back,
        // the trigger key takes one reading, as SINGLE does (RUN, SINGLE and HOLD are on the rail)
        key::SINGLE | key::TRIG => Action::Single,
        key::RUN_HOLD => Action::RunHold,
        key::MATH => Action::MathDropdown,
        key::MEAS => Action::Screen(app::Screen::Functions),
        key::UTILITY => Action::SettingsToggle,
        key::HELP => Action::SettingsOpen(Page::section(SettingsSection::Help)),
        key::POWER => Action::PowerKey,
        key::OK => Action::NoFunction("OK"),
        key::SAVE => Action::NoFunction("SAVE"),
        _ => Action::NoFunction("This key"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, App, ListKind, Screen};
    use opendm858_dmm::Function;
    use opendm858_hal::dm858::panel::{get_group, key, Frame};

    #[test]
    fn a_function_key_measures_its_own_and_after_shift_its_second() {
        let app = App::new();
        let press = |code, shift: &mut bool| panel_action(&app, Frame::new(get_group::KEYCODE, code, 0x0a), shift);
        let mut shift = false;
        for (k, alone, shifted) in [
            (key::DCV, Function::Dcv, Function::Dcv),
            (key::TWO_WIRE, Function::Ohm2, Function::Ohm4),
            (key::CONT, Function::Cont, Function::Diode),
            (key::CAP, Function::Cap, Function::Sensor),
            (key::FREQ, Function::Freq, Function::Period),
        ] {
            assert_eq!(press(k, &mut shift), Some(Action::Function(alone)));
            assert_eq!((press(key::SHIFT, &mut shift), shift), (None, true));
            // another key leaves SHIFT on, the function takes it
            assert_eq!((press(key::UP, &mut shift), shift), (Some(Action::RangeUp), true));
            assert_eq!((press(k, &mut shift), shift), (Some(Action::Function(shifted)), false));
        }
        press(key::SHIFT, &mut shift);
        assert_eq!((press(key::SHIFT, &mut shift), shift), (None, false), "SHIFT again");
        let up = Frame::new(get_group::KEYCODE, key::DCV, 0x0b);
        assert_eq!(panel_action(&app, up, &mut shift), None, "let go");
    }

    #[test]
    fn the_other_keys_do_as_the_screen_does_or_say_they_have_no_function() {
        let mut app = App::new();
        let press =
            |app: &App, code| panel_action(app, Frame::new(get_group::KEYCODE, code, 0x0a), &mut false).unwrap();
        // the range steps with its list open too
        for _ in 0..2 {
            assert_eq!((press(&app, key::UP), press(&app, key::DOWN)), (Action::RangeUp, Action::RangeDown));
            app.run(Action::RangeDropdown);
        }
        assert!(!app.list_open(ListKind::Range));
        // HELP opens the settings on their Help, UTILITY closes them; the arrows have nothing to step there
        let help = press(&app, key::HELP);
        app.run(help);
        assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Help)));
        assert_eq!(press(&app, key::UP), Action::NoFunction("This key"));
        let utility = press(&app, key::UTILITY);
        app.run(utility);
        assert_eq!((app.settings_page(), app.screen), (None, Screen::Main));
        for (k, name) in [(key::OK, "OK"), (key::SAVE, "SAVE"), (key::RIGHT, "This key"), (0x7f, "This key")] {
            assert_eq!(press(&app, k), Action::NoFunction(name));
        }
    }

    #[test]
    fn the_cancel_is_the_frame_seen_to_keep_the_meter_on() {
        assert_eq!(super::power_cancel_frame().encode(), [0xfa, 0x03, 0x02, 0x00, 0x67, 0xaf]);
    }
}
