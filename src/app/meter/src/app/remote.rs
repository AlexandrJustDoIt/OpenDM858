// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter as SCPI drives it: the app behind `opendm858_dmm::scpi::Instrument`.
//!
//! A program changes a setting the way the screen's controls do - through the same calls on the core and the same
//! fields of the app - so what the screen shows, what is saved and what a query answers never disagree. A program's
//! changes come in bursts; they are saved once a burst is over, and when the meter goes back to the panel.

use std::time::{Duration, Instant};

use opendm858_dmm::scpi::error::code;
use opendm858_dmm::scpi::{Change, Error, Identity, ImageFormat, Instrument, Lan, Owned, RemoteMode, Result};

use super::{clock, App};

/// How long the settings wait for a program's changes to stop before they are saved.
const SAVE_AFTER: Duration = Duration::from_secs(3);

/// The app, with the screen as last drawn (for `HCOPy:SDUMp:DATA?`).
pub struct Remote<'a> {
    pub app: &'a mut App,
    /// The frame's pixels (XRGB) and its width.
    pub frame: Option<(&'a [u32], usize)>,
}

fn refused(e: &str) -> Error {
    Error::with(code::SETTINGS_CONFLICT, e.to_string())
}

impl App {
    /// LOCAL: the panel takes the meter back from the program (refused while a program has locked it out).
    pub fn ask_local(&mut self) {
        self.programs.local_asked = true;
    }

    /// Whether LOCAL was asked for since the last look.
    pub fn take_local_ask(&mut self) -> bool {
        std::mem::take(&mut self.programs.local_asked)
    }

    /// A program changed a setting: saved once the changes stop.
    pub(super) fn save_soon(&mut self) {
        self.save_after = Some(Instant::now() + SAVE_AFTER);
    }

    /// Saves what a program changed, once its burst of changes is over (or at once, `now`).
    pub(super) fn save_remote_changes(&mut self, now: bool) {
        if self.save_after.is_some_and(|t| now || Instant::now() >= t) {
            self.save_after = None;
            self.save_state();
        }
    }
}

impl App {
    /// The mDNS service name asked for: the setting's, or the meter's own.
    pub fn service_name(&self) -> String {
        // (a name a program set wins; else the one the user gave the meter; else its model and serial number)
        if !self.programs.mdns.name.is_empty() {
            self.programs.mdns.name.clone()
        } else if !self.network.host_name_set.is_empty() {
            self.network.host_name_set.clone()
        } else {
            default_service_name()
        }
    }

    /// The host name the meter should have: the user's, else its own (`DM858-<serial>`, as the boot makes it).
    pub fn wanted_host_name(&self) -> String {
        if self.network.host_name_set.is_empty() {
            auto_host_name()
        } else {
            self.network.host_name_set.clone()
        }
    }

    /// Gives the meter the name the user typed (blank: its own back): on the network at once - the kernel's host name,
    /// `<name>.local` and what VISA tools list - and to the DHCP server when the meter next asks for an address.
    pub fn set_host_name(&mut self, name: String) {
        self.network.host_name_set = name;
        let want = self.wanted_host_name();
        if !self.clock.is_sim() && !self.network.pinned {
            let _ = std::fs::write("/proc/sys/kernel/hostname", &want);
        }
        self.network.host_name = want;
        self.save_state();
    }

    /// What `*IDN?` says: the hardware's maker and model, its serial number, OpenDM858 and its version.
    pub fn identity(&self) -> Identity {
        let serial = opendm858_hal::dm858::model::serial();
        Identity {
            manufacturer: "RIGOL TECHNOLOGIES".into(),
            model: opendm858_hal::dm858::model::model().name().into(),
            serial: if serial.is_empty() { "0".into() } else { serial.into() },
            firmware: format!("OpenDM858 {}", env!("CARGO_PKG_VERSION")),
        }
    }

    /// The network as the meter has it: the wire's address and what goes with it, or the Wi-Fi's - always DHCP's - when
    /// the wire has none.
    pub fn lan_facts(&self) -> Lan {
        let net = &self.network;
        let ip = net.address().unwrap_or_default().to_string();
        let by_wifi = net.wifi_link().is_some_and(|w| w.ip == ip);
        let link = if by_wifi { &net.wifi } else { &net.wire }.clone().unwrap_or_default();
        Lan {
            hostname: net.host_name.clone(),
            domain: String::new(),
            ip,
            mask: link.mask,
            gateway: link.gateway,
            dns: link.dns.split_whitespace().map(String::from).collect(),
            mac: link.mac,
            dhcp: by_wifi || net.config.mode == crate::net::NetMode::Dhcp,
        }
    }

    /// The LXI identification document (the LXI Device Specification's `LXIIdentification` schema) discovery tools
    /// read at `/lxi/identification`: who the meter is and how to reach it. The meter is not LXI-certified; the
    /// document is the common way tools learn an instrument's details.
    pub fn lxi_identification(&self) -> String {
        let id = self.identity();
        let lan = self.lan_facts();
        let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let mut addresses = String::new();
        if !lan.ip.is_empty() {
            for a in [format!("TCPIP::{}::INSTR", lan.ip), format!("TCPIP::{}::5025::SOCKET", lan.ip)] {
                addresses.push_str(&format!("    <InstrumentAddressString>{}</InstrumentAddressString>\n", x(&a)));
            }
        }
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<LXIDevice xmlns="http://www.lxistandard.org/InstrumentIdentification/1.0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:schemaLocation="http://www.lxistandard.org/InstrumentIdentification/1.0 http://www.lxistandard.org/InstrumentIdentification/1.0/LXIIdentification.xsd">
  <Manufacturer>{maker}</Manufacturer>
  <Model>{model}</Model>
  <SerialNumber>{serial}</SerialNumber>
  <FirmwareRevision>{firmware}</FirmwareRevision>
  <ManufacturerDescription>Digital multimeter running OpenDM858</ManufacturerDescription>
  <HomepageURL>https://github.com/AlexandrJustDoIt/OpenDM858</HomepageURL>
  <DriverURL>https://github.com/AlexandrJustDoIt/OpenDM858</DriverURL>
  <UserDescription>{host}</UserDescription>
  <IdentificationURL>http://{ip}/lxi/identification</IdentificationURL>
  <Interface xsi:type="NetworkInformation" InterfaceType="LXI" IPType="IPv4" InterfaceName="eth0">
{addresses}    <Hostname>{host}</Hostname>
    <IPAddress>{ip}</IPAddress>
    <SubnetMask>{mask}</SubnetMask>
    <MACAddress>{mac}</MACAddress>
    <Gateway>{gateway}</Gateway>
    <DHCPEnabled>{dhcp}</DHCPEnabled>
    <AutoIPEnabled>false</AutoIPEnabled>
  </Interface>
  <LXIVersion>1.4</LXIVersion>
</LXIDevice>
"#,
            maker = x(&id.manufacturer),
            model = x(&id.model),
            serial = x(&id.serial),
            firmware = x(&id.firmware),
            host = x(&lan.hostname),
            ip = x(&lan.ip),
            mask = x(&lan.mask),
            mac = x(&lan.mac),
            gateway = x(&lan.gateway),
            dhcp = lan.dhcp,
        )
    }
}

/// A Windows bitmap of an XRGB frame: 24 bits, bottom-up rows padded to four bytes.
pub fn bmp(px: &[u32], w: usize) -> Vec<u8> {
    let h = px.len().checked_div(w).unwrap_or(0);
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&((row * h) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in (0..h).rev() {
        let start = out.len();
        for &p in &px[y * w..(y + 1) * w] {
            out.extend_from_slice(&[(p & 0xff) as u8, (p >> 8 & 0xff) as u8, (p >> 16 & 0xff) as u8]);
        }
        out.resize(start + row, 0);
    }
    out
}

impl Instrument for Remote<'_> {
    fn core(&self) -> &dyn opendm858_dmm::core::runtime::Core {
        self.app.meter.core()
    }

    fn apply(&mut self, change: Change) -> Result<()> {
        let app = &mut *self.app;
        let mut saved = true;
        match change {
            Change::Function(f) => {
                app.remember_key(f);
                if f != app.meter.settings().function {
                    app.meter.set_function(f);
                    // a reading carries its function's unit: the one on show goes, as for the panel's key
                    app.last = None;
                    app.display.reset();
                }
            }
            Change::Range(r) => app.meter.set_range(r).map_err(refused)?,
            Change::Rate(r) => app.meter.set_rate(r),
            Change::Gate(r) => {
                app.meter.set_gate(r);
                saved = false;
            }
            Change::Rel(on) => {
                app.meter.set_rel(on).map_err(refused)?;
                saved = false;
            }
            Change::Reference(v) => {
                app.meter.set_reference(v);
                saved = false;
            }
            Change::Calc(c) => {
                app.meter.set_calculation(c).map_err(refused)?;
                saved = false;
            }
            Change::DbRef(v) => app.meter.set_db_ref(v),
            Change::DbmOhm(v) => app.meter.set_dbm_ohm(v),
            Change::Limits(l) => {
                if !l.on {
                    app.limit.pass = None;
                }
                app.meter.set_limits(l);
            }
            Change::Filter(f) => app.meter.set_filter(f),
            Change::InputZ(z) => app.meter.set_input_z(z),
            Change::Chop(on) => {
                if app.meter.settings().chop != on {
                    app.meter.set_chop(on);
                }
            }
            Change::Sensor(t) => app.meter.set_sensor_type(t),
            Change::SensorParams(p) => app.meter.set_sensor_params(p),
            Change::Beeper(on) => {
                app.beeper = on;
                app.meter.set_beeper(on);
            }
            Change::TempUnit(u) => app.set_temp_unit(u),
            Change::Display(on) => {
                app.programs.display_on = on;
                saved = false;
            }
            Change::Identify(on) => {
                app.programs.identify = on;
                saved = false;
            }
            Change::Mdns(on) => app.programs.mdns.on = on,
            Change::MdnsName(n) => app.programs.mdns.name = n,
        }
        if saved {
            app.save_soon();
        }
        Ok(())
    }

    fn owned(&self) -> Owned {
        let app = &*self.app;
        let name = app.service_name();
        let resolved =
            if app.programs.mdns.resolved.is_empty() { name.clone() } else { app.programs.mdns.resolved.clone() };
        Owned {
            beeper: app.beeper,
            display: app.programs.display_on,
            // the integration times are counted in cycles of 50 Hz, as the stock counts them
            line_hz: 50.0,
            identify: app.programs.identify,
            mdns: app.programs.mdns.on,
            mdns_name: name,
            mdns_resolved: resolved,
            mdns_host: if app.network.host_name.is_empty() {
                String::new()
            } else {
                format!("{}.local", app.network.host_name)
            },
        }
    }

    fn beep(&mut self) {
        self.app.meter.beep_once();
    }

    fn screen(&mut self, format: ImageFormat) -> Result<Vec<u8>> {
        let Some((px, w)) = self.frame else {
            return Err(Error::with(code::EXECUTION, "no screen drawn yet"));
        };
        let h = px.len() / w.max(1);
        Ok(match format {
            ImageFormat::Png => opendm858_render::png::png(w as u32, h as u32, px),
            ImageFormat::Bmp => bmp(px, w),
        })
    }

    fn identity(&self) -> Identity {
        self.app.identity()
    }

    fn lan(&self) -> Lan {
        self.app.lan_facts()
    }

    fn set_remote(&mut self, mode: RemoteMode) {
        let was = self.app.programs.mode;
        self.app.programs.mode = mode;
        if mode == RemoteMode::Local && was != RemoteMode::Local {
            let text = match self.app.programs.peers.as_slice() {
                [] => "The program let go: the panel has the meter again".to_string(),
                [(at, _)] => format!("The panel has the meter again: {at} stays connected"),
                more => format!("The panel has the meter again: {} programs stay connected", more.len()),
            };
            self.app.note(super::Severity::Info, text, Some(super::Pane::Network));
        }
        if mode == RemoteMode::Local {
            // the panel's again: what the program left is kept now, and the read-out shows again
            self.app.programs.display_on = true;
            self.app.programs.identify = false;
            self.app.save_remote_changes(true);
        }
    }

    fn now(&self) -> (i32, u32, u32, u32, u32, f64) {
        let ns = self.app.clock.unix_ns();
        let s = ns.div_euclid(1_000_000_000) as i64;
        // (whole milliseconds, as they are written: rounded there, a minute's last would be second 60)
        let ms = (ns.rem_euclid(1_000_000_000) / 1_000_000) as f64;
        let c = clock::Civil::local(s, self.app.utc_offset_min);
        (c.year, c.month, c.day, c.hour, c.minute, f64::from(c.second) + ms / 1000.0)
    }

    fn set_now(&mut self, date: Option<(i32, u32, u32)>, time: Option<(u32, u32, f64)>) -> Result<()> {
        let s = self.app.clock.unix_ns().div_euclid(1_000_000_000) as i64;
        let mut c = clock::Civil::local(s, self.app.utc_offset_min);
        if let Some((y, m, d)) = date {
            if d > clock::days_in(y, m) {
                return Err(Error::new(code::DATA_OUT_OF_RANGE));
            }
            (c.year, c.month, c.day) = (y, m, d);
        }
        if let Some((h, m, sec)) = time {
            (c.hour, c.minute, c.second) = (h, m, sec as u32);
        }
        self.app.set_clock(c).map_err(|e| Error::with(code::EXECUTION, e))
    }

    fn uptime_s(&self) -> u64 {
        std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
            .map_or(0, |s| s as u64)
    }
}

/// The meter's own name on the network, as the boot makes it (rcS): its model and serial number,
/// `DM858-<serial>`, in the letters, digits and hyphens a host name takes.
pub fn auto_host_name() -> String {
    let serial: String =
        opendm858_hal::dm858::model::serial().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let model = opendm858_hal::dm858::model::model().name();
    let name = if serial.is_empty() { model.to_string() } else { format!("{model}-{serial}") };
    name.chars().take(63).collect()
}

/// A name a host can have on the network: 1 to 63 letters, digits and hyphens, no hyphen at either end (RFC 1123).
pub fn valid_host_name(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

pub fn default_service_name() -> String {
    let serial = opendm858_hal::dm858::model::serial();
    let model = opendm858_hal::dm858::model::model().name();
    if serial.is_empty() {
        format!("OpenDM858 {model}")
    } else {
        format!("OpenDM858 {model} {serial}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name the user gives the meter: what a host name may be, and what then calls the meter by it - the service
    /// VISA tools list (unless a program named it), the state it is saved in; blank gives the meter its own back.
    #[test]
    fn the_meter_takes_the_name_it_is_given() {
        for ok in ["bench-dmm", "DM858-2", "a", &"x".repeat(63)] {
            assert!(valid_host_name(ok), "{ok}");
        }
        for bad in ["", "-bench", "bench-", "bench dmm", "bench_dmm", "b\u{e9}nch", &"x".repeat(64)] {
            assert!(!valid_host_name(bad), "{bad}");
        }
        let mut app = App::new();
        assert_eq!(app.wanted_host_name(), auto_host_name());
        app.set_host_name("bench-dmm".into());
        assert_eq!((app.network.host_name.as_str(), app.service_name()), ("bench-dmm", "bench-dmm".to_string()));
        app.programs.mdns.name = "From a program".into();
        assert_eq!(app.service_name(), "From a program", "a program's name wins");
        app.programs.mdns.name.clear();
        app.set_host_name(String::new());
        assert_eq!((app.network.host_name.clone(), app.service_name()), (auto_host_name(), default_service_name()));
    }

    /// What programs hear of the network is the link they reach the meter by: all of the wire's facts, or all of
    /// Wi-Fi's.
    #[test]
    fn the_facts_are_those_of_the_link_in_use() {
        use crate::net::{NetMode, WireFacts};
        let facts = |mac: &str, gateway: &str| WireFacts {
            mac: mac.into(),
            mask: "255.255.255.0".into(),
            gateway: gateway.into(),
            dns: gateway.into(),
            ..Default::default()
        };
        let mut app = super::App::new();
        app.network.wire = Some(facts("02:00:00:00:00:01", "192.0.2.1"));
        app.network.wifi = Some(facts("02:00:00:00:00:02", "198.51.100.1"));
        app.network.config.mode = NetMode::Static;
        let wifi = Some(("bench", "198.51.100.20", None));
        app.network.pin(Some("192.0.2.10"), wifi);
        let lan = app.lan_facts();
        assert_eq!(
            (&*lan.ip, &*lan.mac, &*lan.gateway, lan.dhcp),
            ("192.0.2.10", "02:00:00:00:00:01", "192.0.2.1", false)
        );
        app.network.pin(None, wifi);
        let lan = app.lan_facts();
        assert_eq!(
            (&*lan.ip, &*lan.mac, &*lan.gateway, lan.dhcp),
            ("198.51.100.20", "02:00:00:00:00:02", "198.51.100.1", true),
            "Wi-Fi alone: its own, by DHCP whatever the wire is set to"
        );
        assert_eq!((lan.mask, lan.dns), ("255.255.255.0".to_string(), vec!["198.51.100.1".to_string()]));
    }

    #[test]
    fn a_bitmap_is_bottom_up_and_padded() {
        let px = [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0x00ff_ffff, 0, 0];
        let b = bmp(&px, 3);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(b.len(), 54 + 12 * 2);
        // the last row first: white, black, black, and the padding to twelve bytes
        assert_eq!(&b[54..66], &[0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        // then the first row: red, green, blue, each in BGR order
        assert_eq!(&b[66..75], &[0x00, 0x00, 0xff, 0x00, 0xff, 0x00, 0xff, 0x00, 0x00]);
    }

    /// The seconds told to a program stay under 60 in the three decimals they are written with.
    #[test]
    fn a_minute_ends_before_second_60() {
        let mut app = App::new();
        app.clock = clock::Clock::sim(std::time::Duration::from_nanos(59_999_600_000));
        app.clock.tick();
        let (.., minute, second) = Remote { app: &mut app, frame: None }.now();
        assert_eq!((minute, format!("{second:.3}")), (30, "59.999".to_string()));
    }
}
