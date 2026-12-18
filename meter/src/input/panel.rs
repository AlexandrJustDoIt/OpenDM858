// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The front panel: key frames from the panel MCU's serial port, and its LEDs.

use crate::app;

pub(crate) struct PanelInput {
    fd: Option<i32>,
    parser: opendm858_hal::dm858::panel::FrameParser,
    buf: [u8; 256],
}

impl PanelInput {
    pub(crate) fn open(path: &str) -> Self {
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

    pub(crate) fn poll(&mut self) -> Vec<opendm858_hal::dm858::panel::Frame> {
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
            match self.parser.next_frame() {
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
        self.send(&power_cancel_frame());
        eprintln!("opendm858: panel: power menu cancelled, POWER_CMD CANCEL sent");
    }
}

pub(crate) fn panel_led_sync(panel: &PanelInput, app: &app::App, last: &mut u32, shift: bool, single: bool) {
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
        // the stock has no power: no LED of its own
        opendm858_dmm::Function::DcPower | opendm858_dmm::Function::AcPower => {}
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

pub(crate) fn panel_action(app: &app::App, f: opendm858_hal::dm858::panel::Frame, shift: &mut bool) -> Option<app::Action> {
    use opendm858_hal::dm858::panel::{get_group, key};
    if f.group != get_group::KEYCODE {
        return None;
    }
    // DM858 panel: observed short press = 0x0a then 0x0b (release). Dispatch on press only.
    // Hold/repeat semantics not yet confirmed on hardware.
    if f.event != 0x0a {
        return None;
    }
    let menu_open = app.settings_page().is_some();
    let range_open = app.list_open(app::ListKind::Range);

    // a program has the meter: SHIFT is LOCAL, as on Keysight's meters; every other key is locked and says so
    if app.program_has_meter() {
        *shift = false;
        return Some(if f.code == key::SHIFT { app::Action::Local } else { app::Action::Locked });
    }
    if f.code == key::SHIFT {
        *shift = !*shift;
        return None;
    }

    let shift_active = *shift;
    // Clear shift on mode change/combo; keep for non-mode keys? "2nd/mode change off".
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
        // the trigger key takes one reading, as SINGLE does (RUN, SINGLE and HOLD are on the rail)
        key::TRIG => app::Action::Single,
        key::UTILITY => app::Action::SettingsToggle,
        key::MATH => app::Action::MathDropdown,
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
        key::POWER => app::Action::PowerKey,
        _ => return Some(app::Action::Unsupported("unknown panel key")),
    };
    if clear_shift {
        *shift = false;
    }
    Some(action)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cancel_is_the_frame_seen_to_keep_the_meter_on() {
        assert_eq!(super::power_cancel_frame().encode(), [0xfa, 0x03, 0x02, 0x00, 0x67, 0xaf]);
    }
}
