// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The network's settings and, on Linux, what applies them: the wire (it follows the cable), Wi-Fi, SSH.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetMode {
    #[default]
    Dhcp,
    Static,
}

impl NetMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Dhcp => "dhcp",
            Self::Static => "static",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dhcp => "DHCP",
            Self::Static => "Static",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dhcp" => Some(Self::Dhcp),
            "static" => Some(Self::Static),
            _ => None,
        }
    }
}

/// What the rail and the curtain show for one interface: link up and the address it has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStatus {
    pub up: bool,
    pub ip: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetConfig {
    pub mode: NetMode,
    pub ip: String,
    pub mask: String,
    pub gw: String,
    pub dns: String,
    pub ssh_enabled: bool,
    /// Wi-Fi (a USB stick): on or off, and the network it joins - its name and its password as they are, a space at
    /// either end included.
    pub wifi_on: bool,
    pub wifi_ssid: String,
    pub wifi_psk: String,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            // DHCP on a fresh install: the static values below are the template a Static switch uses
            mode: NetMode::Dhcp,
            ip: "192.168.50.147".into(),
            mask: "255.255.255.0".into(),
            gw: "192.168.50.1".into(),
            dns: "8.8.8.8".into(),
            ssh_enabled: true,
            wifi_on: false,
            wifi_ssid: String::new(),
            wifi_psk: String::new(),
        }
    }
}

impl NetConfig {
    pub fn save_lines(&self) -> String {
        format!(
            "net_mode={}\nnet_ip={}\nnet_mask={}\nnet_gw={}\nnet_dns={}\nssh_enabled={}\nwifi_on={}\nwifi_ssid={}\nwifi_psk={}\n",
            self.mode.key(),
            self.ip,
            self.mask,
            self.gw,
            self.dns,
            if self.ssh_enabled { 1 } else { 0 },
            if self.wifi_on { 1 } else { 0 },
            self.wifi_ssid,
            self.wifi_psk
        )
    }

    pub fn apply_kv(&mut self, k: &str, v: &str) {
        match k {
            "net_mode" => {
                if let Some(m) = NetMode::parse(v) {
                    self.mode = m;
                }
            }
            "net_ip" => self.ip = v.trim().to_string(),
            "net_mask" => self.mask = v.trim().to_string(),
            "net_gw" => self.gw = v.trim().to_string(),
            "net_dns" => self.dns = v.trim().to_string(),
            "ssh_enabled" => {
                let v = v.trim().to_ascii_lowercase();
                self.ssh_enabled = matches!(v.as_str(), "1" | "true" | "yes" | "on");
            }
            "wifi_on" => {
                let v = v.trim().to_ascii_lowercase();
                self.wifi_on = matches!(v.as_str(), "1" | "true" | "yes" | "on");
            }
            "wifi_ssid" => self.wifi_ssid = v.to_string(),
            "wifi_psk" => self.wifi_psk = v.to_string(),
            _ => {}
        }
    }

    pub fn apply_runtime(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            linux::apply(self)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = self;
            Err("network apply is only supported on Linux target".into())
        }
    }

    /// The wired interface as the rail and the curtain show it.
    pub fn eth_status(&self) -> LinkStatus {
        #[cfg(target_os = "linux")]
        {
            linux::link_status(linux::wire().as_deref())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = self;
            LinkStatus::default()
        }
    }

    /// The WiFi interface (a USB dongle); `None` when the meter has none. `OPEN_DM_FAKE_WLAN=1` reports one
    /// anyway - for the UI previews and the scripts on a PC.
    pub fn wlan_status(&self) -> Option<LinkStatus> {
        #[cfg(target_os = "linux")]
        {
            match linux::wifi_iface() {
                Some(iface) => Some(linux::link_status(Some(&iface))),
                None => fake_wlan(),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            fake_wlan()
        }
    }
}

/// The pretend dongle for the UI previews: `OPEN_DM_FAKE_WLAN=1` (optionally `=1.2.3.4` for the address).
pub(crate) fn fake_wlan() -> Option<LinkStatus> {
    let v = std::env::var("OPEN_DM_FAKE_WLAN").ok()?;
    let ip = if v.is_empty() || v == "1" { "192.168.50.55".to_string() } else { v };
    Some(LinkStatus { up: true, ip })
}

/// A network the Wi-Fi stick sees: its name, its signal in dBm (where the scan gives one), and whether it asks for a
/// password.
#[derive(Clone, Debug, PartialEq)]
pub struct WifiNet {
    pub ssid: String,
    pub dbm: Option<i32>,
    pub secured: bool,
}

/// The bytes of a name as `iw` spells it: `\xNN` for every one that is no plain character (a space at either end and a
/// backslash among them).
fn unspelled(name: &str) -> Vec<u8> {
    let mut parts = name.split("\\x");
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let hex = part.get(..2).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                bytes.extend(&part.as_bytes()[2..]);
            }
            None => bytes.extend(format!("\\x{part}").bytes()),
        }
    }
    bytes
}

/// A network's name for the screen and the settings: the text it is. A name may be any 32 bytes, though: one that is no
/// text stays as `iw` spells it.
fn name_text(spelled: &str) -> String {
    let text = String::from_utf8(unspelled(spelled)).ok().filter(|t| !t.contains(char::is_control));
    text.unwrap_or_else(|| spelled.to_string())
}

/// The bytes a network's name goes on the air with ([`name_text`]'s other way).
fn name_bytes(name: &str) -> Vec<u8> {
    // (a name typed as `a\x41` spells a text, which a scan would have shown as that text: it is meant as typed)
    if name_text(name) == name {
        unspelled(name)
    } else {
        name.as_bytes().to_vec()
    }
}

/// What wpa_supplicant is started with to join a network. The name and the key are bare hex: between quotes this file
/// has no escapes, and a name or a password with a quote in it breaks out of them. The key is the one WPA makes of the
/// password and the name; a network without a password has none. `scan_ssid`: the network is asked for by its name,
/// which is how a hidden one is found.
fn wpa_conf(name: &str, password: &str) -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let name = name_bytes(name);
    let key = if password.is_empty() {
        "key_mgmt=NONE".to_string()
    } else {
        let (rounds, mut key) = (std::num::NonZeroU32::new(4096).unwrap(), [0; 32]);
        ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA1, rounds, &name, password.as_bytes(), &mut key);
        format!("key_mgmt=WPA-PSK\n\tpsk={}", hex(&key))
    };
    format!("network={{\n\tssid={}\n\tscan_ssid=1\n\t{key}\n}}\n", hex(&name))
}

/// The networks of an `iw ... scan`: one a name, the strongest of its access points, the strongest first (those
/// without a signal last). A network is secured when it says RSN or WPA, or its capabilities say Privacy. A hidden one
/// (no name, or one of zeros) is left out.
pub fn parse_scan(text: &str) -> Vec<WifiNet> {
    let mut seen: Vec<WifiNet> = Vec::new();
    let mut cur: Option<WifiNet> = None;
    let keep = |net: Option<WifiNet>, seen: &mut Vec<WifiNet>| {
        let Some(net) = net.filter(|n| !n.ssid.is_empty()) else { return };
        match seen.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(n) if net.dbm > n.dbm => *n = net,
            Some(_) => {}
            None => seen.push(net),
        }
    };
    for line in text.lines() {
        if line.starts_with("BSS ") {
            keep(cur.take(), &mut seen);
            cur = Some(WifiNet { ssid: String::new(), dbm: None, secured: false });
            continue;
        }
        let Some(net) = cur.as_mut() else { continue };
        let l = line.trim();
        if let Some(s) = l.strip_prefix("signal:") {
            net.dbm = s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()).map(|v| v.round() as i32);
        } else if let Some(s) = l.strip_prefix("SSID:") {
            let name = s.trim();
            net.ssid = if unspelled(name).iter().all(|b| *b == 0) { String::new() } else { name_text(name) };
        } else if l.starts_with("RSN:")
            || l.starts_with("WPA:")
            || (l.starts_with("capability:") && l.contains("Privacy"))
        {
            net.secured = true;
        }
    }
    keep(cur, &mut seen);
    seen.sort_by(|a, b| b.dbm.unwrap_or(i32::MIN).cmp(&a.dbm.unwrap_or(i32::MIN)));
    seen
}

/// The networks the Wi-Fi stick can see: `iw`'s scan, or the pretend list with `OPEN_DM_FAKE_WLAN`. Empty when there
/// is no stick - the page then offers typing the name by hand.
pub fn scan_wifi_networks() -> Vec<WifiNet> {
    #[cfg(target_os = "linux")]
    {
        if let Some(wlan) = linux::wifi_iface() {
            // The scan needs the interface up. While wpa_supplicant looks for its network the stick is busy and
            // refuses: it is asked again (iw ends with the error's number, negative).
            let _ = std::process::Command::new("ip").args(["link", "set", &wlan, "up"]).status();
            for _ in 0..10 {
                match std::process::Command::new("/usr/sbin/iw").args(["dev", &wlan, "scan"]).output() {
                    Ok(out) if out.status.success() => return parse_scan(&String::from_utf8_lossy(&out.stdout)),
                    Ok(out) if out.status.code() == Some(256 - libc::EBUSY) => {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                    }
                    _ => break,
                }
            }
        }
    }
    if std::env::var("OPEN_DM_FAKE_WLAN").is_ok() {
        fake_networks()
    } else {
        Vec::new()
    }
}

/// The pretend stick's networks, for the previews and the scripts.
pub fn fake_networks() -> Vec<WifiNet> {
    let net = |ssid: &str, dbm, secured| WifiNet { ssid: ssid.into(), dbm: Some(dbm), secured };
    vec![
        net("MyWiFi", -48, true),
        net("Lab-2G", -60, true),
        net("Lab-5G", -67, true),
        net("Home", -74, true),
        net("Guest", -81, false),
    ]
}

/// What the settings and remote programs hear of the wire: whether it is a USB adapter's, whether a cable is in, its
/// hardware address, and the subnet mask, gateway and DNS server it has (DHCP's, or the static ones in use). The Wi-Fi
/// stick has the same facts ([`wifi_facts`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WireFacts {
    pub usb: bool,
    pub carrier: bool,
    pub mac: String,
    pub mask: String,
    pub gateway: String,
    pub dns: String,
}

/// The wire's facts on the meter; `None` elsewhere, or with no wired interface.
pub fn wire_facts() -> Option<WireFacts> {
    #[cfg(target_os = "linux")]
    {
        linux::wire_facts()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The Wi-Fi stick's facts on the meter; `None` elsewhere, or without a stick.
pub fn wifi_facts() -> Option<WireFacts> {
    #[cfg(target_os = "linux")]
    {
        linux::wifi_facts()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The gateway of `iface` in `/proc/net/route`: its default route's. The kernel writes an address as the number its
/// four bytes are in the machine's own order.
pub fn route_gateway(route: &str, iface: &str) -> Option<String> {
    route
        .lines()
        .skip(1)
        .find_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            (f.len() > 2 && f[0] == iface && f[1] == "00000000").then(|| u32::from_str_radix(f[2], 16).ok()).flatten()
        })
        .map(|gw| std::net::Ipv4Addr::from(gw.to_ne_bytes()).to_string())
}

/// The first name server of a `resolv.conf`.
pub fn resolv_dns(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("nameserver").map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
}

/// A wired interface as the meter finds it: its name, whether it hangs on USB (an Ethernet adapter and not the
/// meter's own socket), and whether a cable is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wired {
    pub name: String,
    pub usb: bool,
    pub carrier: bool,
}

/// The wire: of the wired interfaces the one with a cable in - the meter's own socket before an adapter, should
/// both have one. With no cable anywhere it is the meter's own socket (an adapter if there is nothing else), so
/// the settings have a home and a cable put in later finds its DHCP client asking.
pub fn pick_wire(found: &[Wired]) -> Option<&str> {
    let mut order: Vec<&Wired> = found.iter().collect();
    order.sort_by(|a, b| (a.usb, &a.name).cmp(&(b.usb, &b.name)));
    order.iter().find(|w| w.carrier).or(order.first()).map(|w| w.name.as_str())
}

/// What a look at the wired interfaces found new (`WireFollow::look`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireNews {
    /// The wire is another interface now: the settings leave `from` for `to`.
    Moved { from: Option<String>, to: Option<String> },
    /// A cable went into the interface that holds the settings: its DHCP client, which may sit in its long pause
    /// after asking into a socket with nothing in it, should ask now.
    CableIn(String),
}

/// Follows the cable from one wired interface to another. A look a second: when the wire (`pick_wire`) is another
/// one than the one in use for two looks in a row - a link that is still settling changes its mind - it says from
/// where to where, once. And it says when a cable goes into the interface in use.
#[derive(Debug, Default)]
pub struct WireFollow {
    active: Option<String>,
    pending: Option<Option<String>>,
    /// Whether the interface in use had a cable in at the last look (not known before the first).
    cable: Option<bool>,
}

impl WireFollow {
    /// `active`: the interface that carries the settings now (what the boot gave them to), if any.
    pub fn new(active: Option<String>) -> Self {
        Self { active, pending: None, cable: None }
    }

    pub fn look(&mut self, found: &[Wired]) -> Option<WireNews> {
        let cable_in = |name: &Option<String>| found.iter().any(|w| Some(&w.name) == name.as_ref() && w.carrier);
        let now = pick_wire(found).map(str::to_string);
        if now == self.active {
            self.pending = None;
            let cable = cable_in(&self.active);
            let rose = self.cable == Some(false) && cable;
            self.cable = Some(cable);
            return self.active.clone().filter(|_| rose).map(WireNews::CableIn);
        }
        if self.pending.as_ref() != Some(&now) {
            self.pending = Some(now);
            return None;
        }
        self.pending = None;
        // (the interface it goes to starts its client with the cable as it is now: no news of that cable later)
        self.cable = Some(cable_in(&now));
        let from = std::mem::replace(&mut self.active, now.clone());
        Some(WireNews::Moved { from, to: now })
    }
}

/// What a look at the Wi-Fi stick found new ([`StickFollow::look`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickNews {
    /// Another stick than at the last look, or none any more.
    Changed,
    /// The stick keeps dropping off USB: Wi-Fi stops until it is applied again.
    Dropping,
}

/// Follows the Wi-Fi stick, a look a second at its interface: put in, pulled out, or back as another one (its index
/// changes). A stick may drop off USB again and again: on a hub without power of its own the radio's start takes the
/// hub down, and the radio is started again each time the stick comes back - a loop with no end. Three drops in a
/// minute end it.
#[derive(Debug, Default)]
pub struct StickFollow {
    index: Option<u32>,
    drops: Vec<u64>,
}

impl StickFollow {
    /// The drops in a minute that stop Wi-Fi.
    pub const STOP_AT: usize = 3;
    const WINDOW_MS: u64 = 60_000;

    /// A look at `now_ms`: the stick's interface index, `None` without a stick. The count of the drops starts again
    /// once they were said.
    pub fn look(&mut self, index: Option<u32>, now_ms: u64) -> Option<StickNews> {
        let was = std::mem::replace(&mut self.index, index);
        if was == index {
            return None;
        }
        if was.is_some() {
            self.drops.push(now_ms);
        }
        self.drops.retain(|t| now_ms.saturating_sub(*t) < Self::WINDOW_MS);
        if self.drops.len() >= Self::STOP_AT {
            self.drops.clear();
            return Some(StickNews::Dropping);
        }
        Some(StickNews::Changed)
    }
}

/// Whether the process started with `cmdline` (`/proc/<pid>/cmdline`: words that end with a zero) is `program`, by any
/// path, at work on `iface`.
pub fn works_on(cmdline: &[u8], program: &str, iface: &str) -> bool {
    let words: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
    let name = words[0].rsplit(|b| *b == b'/').next();
    name == Some(program.as_bytes()) && words.windows(2).any(|w| w[0] == b"-i" && w[1] == iface.as_bytes())
}

/// Starts following the cable (the meter only): `cfg` is what the boot applied, `tx` hears of each move.
pub fn watch_wire(cfg: &NetConfig, tx: std::sync::mpsc::Sender<NetEvent>) {
    #[cfg(target_os = "linux")]
    {
        linux::watch_wire(cfg.clone(), tx);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (cfg, tx);
    }
}

/// Follows the Wi-Fi stick (the meter only, [`StickFollow`]): Wi-Fi joins through it at the start and whenever it is
/// put in; `tx` hears when Wi-Fi was stopped because the stick kept dropping off.
pub fn watch_wifi(tx: std::sync::mpsc::Sender<NetEvent>) {
    #[cfg(target_os = "linux")]
    {
        linux::watch_wifi(tx);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = tx;
    }
}

/// What a background network worker finished. Apply and the WiFi scan take seconds (wpa_supplicant,
/// udhcpc, `iw`) and must not freeze the UI thread, so they run in worker threads and report back
/// through the channel `App` keeps; `App::poll_net` picks the events up on its next pass.
#[derive(Debug)]
pub enum NetEvent {
    Applied(Result<(), String>),
    Scanned(Vec<WifiNet>),
    /// The cable moved: the wire is a USB adapter's interface now, or the meter's own.
    Wire {
        usb: bool,
    },
    /// Wi-Fi was stopped: its stick kept dropping off USB ([`StickNews::Dropping`]).
    WifiStopped,
}

/// Runs the blocking network work (the whole Apply: the wire, WiFi, SSH) off the UI thread.
pub fn spawn_apply(cfg: NetConfig, tx: std::sync::mpsc::Sender<NetEvent>) {
    std::thread::spawn(move || {
        let _ = tx.send(NetEvent::Applied(cfg.apply_runtime()));
    });
}

/// Runs the stick's scan (`iw` takes a couple of seconds on the meter) off the UI thread.
pub fn spawn_scan(tx: std::sync::mpsc::Sender<NetEvent>) {
    std::thread::spawn(move || {
        let _ = tx.send(NetEvent::Scanned(scan_wifi_networks()));
    });
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{NetConfig, NetMode};
    use log::{info, warn};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// Runs `cmd` to its end. What it says goes nowhere: a server it leaves behind (dropbear) keeps the output open,
    /// and to read that to its end is to wait for as long as the server runs.
    fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
        let mut quiet = Command::new(cmd);
        quiet.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if quiet.status().map_err(|e| format!("{cmd}: {e}"))?.success() {
            Ok(())
        } else {
            Err(format!("{cmd} {} failed", args.join(" ")))
        }
    }

    fn run_ok(cmd: &str, args: &[&str]) {
        let _ = Command::new(cmd).args(args).status();
    }

    /// The image's script behind a link's address: the address, the way out, the name and time servers. busybox's
    /// udhcpc, which configures nothing itself, runs it for a lease; [`link_script`] for a static address, and to
    /// clear a link.
    const LINK_SCRIPT: &str = "/etc/udhcpc.script";
    /// The image's script that starts and stops the ssh server.
    const SSH_SERVER: &str = "/sbin/ssh-server";

    fn link_script(event: &str, iface: &str, with: &[(&str, &str)]) {
        let _ = Command::new(LINK_SCRIPT).arg(event).env("interface", iface).envs(with.iter().copied()).status();
    }

    /// The wired interfaces there are: Ethernet ones (type 1) that are no Wi-Fi stick's.
    pub(super) fn wired_ifaces() -> Vec<super::Wired> {
        let Ok(entries) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
        let mut found: Vec<super::Wired> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                let dir = format!("/sys/class/net/{n}");
                let ethernet = std::fs::read_to_string(format!("{dir}/type")).is_ok_and(|t| t.trim() == "1");
                let wireless =
                    ["wireless", "phy80211"].iter().any(|d| std::path::Path::new(&format!("{dir}/{d}")).exists());
                ethernet && !wireless && n != "lo"
            })
            .map(|name| {
                let dir = format!("/sys/class/net/{name}");
                // the device behind it: an adapter's sits under the USB host's (.../usb1/1-1/1-1.4/...)
                let usb = std::fs::canonicalize(format!("{dir}/device")).is_ok_and(|d| {
                    d.components().any(|c| {
                        c.as_os_str().to_str().is_some_and(|c| c.starts_with("usb") && c[3..].parse::<u32>().is_ok())
                    })
                });
                // (an interface that is down has no carrier to read: the file fails)
                let carrier = std::fs::read_to_string(format!("{dir}/carrier")).is_ok_and(|c| c.trim() == "1");
                super::Wired { name, usb, carrier }
            })
            .collect();
        found.sort_by(|a, b| (a.usb, &a.name).cmp(&(b.usb, &b.name)));
        found
    }

    /// The wire: the wired interface in use (`pick_wire`).
    pub(super) fn wire() -> Option<String> {
        super::pick_wire(&wired_ifaces()).map(str::to_string)
    }

    pub(super) fn wire_facts() -> Option<super::WireFacts> {
        let found = wired_ifaces();
        let name = super::pick_wire(&found)?;
        found.iter().find(|w| w.name == name).map(facts)
    }

    pub(super) fn wifi_facts() -> Option<super::WireFacts> {
        wifi_iface().map(|name| facts(&super::Wired { name, usb: true, carrier: true }))
    }

    /// An interface's facts (`super::WireFacts`): reads of `/sys`, `/proc` and its name servers, and one ioctl.
    fn facts(w: &super::Wired) -> super::WireFacts {
        let name = &w.name;
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        super::WireFacts {
            usb: w.usb,
            carrier: w.carrier,
            mac: read(&format!("/sys/class/net/{name}/address")).trim().to_ascii_uppercase(),
            mask: read_iface_mask(name).unwrap_or_default(),
            gateway: super::route_gateway(&read("/proc/net/route"), name).unwrap_or_default(),
            dns: super::resolv_dns(&read(&format!("/run/name-servers/{name}"))).unwrap_or_default(),
        }
    }

    /// The subnet mask of `iface` (SIOCGIFNETMASK).
    fn read_iface_mask(iface: &str) -> Option<String> {
        iface_ipv4(iface, libc::SIOCGIFNETMASK).map(|a| a.to_string())
    }

    /// An IPv4 address of `iface` an `SIOCGIF*` request answers with (its address, its netmask), asked through a
    /// socket of our own. The request is libc's `ifreq`, the kernel's whole struct: the kernel writes all of it back
    /// (40 bytes on a 64-bit machine), more than a name and an address.
    fn iface_ipv4(iface: &str, request: libc::c_ulong) -> Option<std::net::Ipv4Addr> {
        if iface == "(no iface)" || iface.is_empty() {
            return None;
        }
        // SAFETY: a socket of our own, closed again; a zeroed `ifreq` (all of its fields are plain data) the kernel
        // reads the name from and writes the answer into; the answer read as the `sockaddr_in` an AF_INET request
        // gives, unaligned, from within the union it is in.
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
            if fd < 0 {
                return None;
            }
            let mut req: libc::ifreq = std::mem::zeroed();
            for (dst, &b) in req.ifr_name.iter_mut().zip(iface.as_bytes().iter().take(libc::IFNAMSIZ - 1)) {
                *dst = b as libc::c_char;
            }
            let rc = libc::ioctl(fd, request as _, &mut req as *mut libc::ifreq);
            libc::close(fd);
            if rc != 0 {
                return None;
            }
            let sin: libc::sockaddr_in = std::ptr::read_unaligned(std::ptr::addr_of!(req.ifr_ifru).cast());
            Some(std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)))
        }
    }

    /// The interface the Wi-Fi stick shows up as (wlan0, or wl*/wlp* with predictable names).
    pub(super) fn wifi_iface() -> Option<String> {
        let mut names: Vec<String> = std::fs::read_dir("/sys/class/net")
            .ok()?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with("wl"))
            .collect();
        names.sort();
        names.into_iter().next()
    }

    /// One interface as the rail and the curtain show it: carrier (or operstate) and the IPv4 address.
    pub(super) fn link_status(iface: Option<&str>) -> super::LinkStatus {
        let Some(iface) = iface else { return super::LinkStatus::default() };
        let carrier = std::fs::read_to_string(format!("/sys/class/net/{iface}/carrier"))
            .map(|s| s.trim() == "1")
            .unwrap_or(false)
            || std::fs::read_to_string(format!("/sys/class/net/{iface}/operstate"))
                .map(|s| s.trim() == "up")
                .unwrap_or(false);
        let ip = read_iface_ipv4(iface).unwrap_or_default();
        super::LinkStatus { up: carrier && !ip.is_empty(), ip }
    }

    /// Joins the Wi-Fi network through the stick: wpa_supplicant, and a DHCP client - the static settings belong to the
    /// wire: the same address on two interfaces is what switched the LAN off when Wi-Fi went on.
    fn join_wifi(cfg: &NetConfig, wlan: &str) -> Result<(), String> {
        *locked(&JOINED) = stick();
        if cfg.wifi_ssid.is_empty() {
            return Err("Wi-Fi is on, but no network is chosen".into());
        }
        const CONF: &str = "/etc/wpa_supplicant.conf";
        std::fs::write(CONF, super::wpa_conf(&cfg.wifi_ssid, &cfg.wifi_psk)).map_err(|e| format!("{CONF}: {e}"))?;
        run_ok("killall", &["wpa_supplicant"]);
        drop_link(wlan);
        run_ok("ip", &["link", "set", wlan, "up"]);
        run("wpa_supplicant", &["-B", "-i", wlan, "-c", CONF]).map_err(|e| format!("Wi-Fi did not start: {e}"))?;
        // -A 3: the client asks at once, before the stick has joined (one starting cold takes ten seconds and more),
        // and its own pause before it asks again is twenty seconds - the address came half a minute late
        start_dhcp(wlan, &["-A", "3"])
    }

    /// Leaves the Wi-Fi network: wpa_supplicant stopped, the stick's address, routes and name servers gone, its radio
    /// off (a scan brings the interface up again by itself).
    fn leave_wifi() {
        *locked(&JOINED) = None;
        run_ok("killall", &["wpa_supplicant"]);
        if let Some(wlan) = wifi_iface() {
            drop_link(&wlan);
            run_ok("ip", &["link", "set", &wlan, "down"]);
        }
    }

    /// The Wi-Fi interface this program joined through: its name and its index, which another stick has not.
    static JOINED: std::sync::Mutex<Option<(String, u32)>> = std::sync::Mutex::new(None);
    /// Written by the boot when it has set the wire up (rcS).
    const BOOT_SETTLED: &str = "/var/run/opendm858-wire";
    /// One hand on the network at a time: Apply (a worker thread) and the followers of the cable and of the stick.
    static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// The settings in force, for the followers: what the boot applied, then what each Apply did.
    static IN_FORCE: std::sync::Mutex<Option<NetConfig>> = std::sync::Mutex::new(None);

    fn locked<T>(m: &'static std::sync::Mutex<T>) -> std::sync::MutexGuard<'static, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The processes there are: each one's number, and what it was started with (`/proc/<pid>/cmdline`).
    fn processes() -> impl Iterator<Item = (libc::pid_t, Vec<u8>)> {
        std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            Some((pid, std::fs::read(entry.path().join("cmdline")).ok()?))
        })
    }

    /// Whether `program` is at work on `iface` ([`super::works_on`]).
    fn runs_on(program: &str, iface: &str) -> bool {
        processes().any(|(_, line)| super::works_on(&line, program, iface))
    }

    /// Starts the DHCP client of `iface`: it asks under the meter's name, and for the network's NTP servers, as the
    /// boot does (rcS), and goes on asking by itself where nothing answers.
    fn start_dhcp(iface: &str, more: &[&str]) -> Result<(), String> {
        let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        let name = format!("hostname:{}", name.trim());
        let pid = format!("/var/run/udhcpc.{iface}.pid");
        let mut args = vec!["-i", iface, "-s", LINK_SCRIPT, "-p", &pid, "-b", "-O", "ntpsrv"];
        if name.len() > "hostname:".len() {
            args.extend(["-x", &name]);
        }
        args.extend(more);
        run("udhcpc", &args)
    }

    /// Stops every DHCP client of `iface`: by what each process was started with, not by the pid file alone - a
    /// second client on one interface (the boot's and an Apply's) shares the file with the first, and one of the
    /// two would stay.
    fn stop_dhcp(iface: &str) {
        signal_dhcp(iface, libc::SIGTERM);
        let _ = std::fs::remove_file(format!("/var/run/udhcpc.{iface}.pid"));
    }

    /// A signal to every DHCP client of `iface`: SIGTERM ends it, SIGUSR1 makes busybox's udhcpc ask now (renew
    /// the lease it has, or look for one without waiting out its pause).
    fn signal_dhcp(iface: &str, signal: libc::c_int) {
        for (pid, _) in processes().filter(|(_, line)| super::works_on(line, "udhcpc", iface)) {
            // SAFETY: kill takes plain ints; a process gone since the listing only makes it fail (ESRCH)
            unsafe { libc::kill(pid, signal) };
        }
    }

    /// Gives the wire to `iface` as the settings say: DHCP, or the static address with its gateway and DNS.
    fn raise_wire(cfg: &NetConfig, iface: &str) -> Result<(), String> {
        drop_link(iface);
        run_ok("ip", &["link", "set", iface, "up"]);
        match cfg.mode {
            NetMode::Dhcp => start_dhcp(iface, &[]),
            NetMode::Static => {
                let with = [("ip", &cfg.ip), ("subnet", &cfg.mask), ("router", &cfg.gw), ("dns", &cfg.dns)];
                link_script("bound", iface, &with.map(|(name, value)| (name, value.trim())));
                let set = read_iface_ipv4(iface).is_some();
                set.then_some(()).ok_or(format!("{} could not be set: look at the subnet mask", cfg.ip.trim()))
            }
        }
    }

    /// Takes the network from `iface`: its DHCP client stopped, its address, its routes and its name servers gone - an
    /// address left on a socket without a cable keeps the routes that lead nowhere. The interface stays up: that is how
    /// a cable shows.
    fn drop_link(iface: &str) {
        stop_dhcp(iface);
        link_script("deconfig", iface, &[]);
    }

    /// The wired interface the settings sit on now: the one with a DHCP client of its own, or with an address.
    fn settled_wire(found: &[super::Wired]) -> Option<String> {
        let has = |w: &&super::Wired| {
            std::path::Path::new(&format!("/var/run/udhcpc.{}.pid", w.name)).exists()
                || read_iface_ipv4(&w.name).is_some()
        };
        found.iter().find(has).map(|w| w.name.clone())
    }

    /// Follows the cable, a look a second: every wired interface is kept up (a cable shows on no other), and when
    /// the wire moves - the cable into a USB adapter, back into the meter, an adapter pulled out - the interface
    /// it left gives up the settings and the one it went to takes them. A cable put into the interface that has
    /// them already makes its DHCP client ask at once.
    pub(super) fn watch_wire(cfg: NetConfig, tx: std::sync::mpsc::Sender<super::NetEvent>) {
        *locked(&IN_FORCE) = Some(cfg);
        let _ = std::thread::Builder::new().name("wire".into()).spawn(move || {
            // The boot gives the wire its settings itself, beside the meter's start (rcS), and says so
            // with this file. Until then the wire is the boot's: two that set it up at once leave two DHCP
            // clients on it. No file after half a minute: another kind of boot, and the wire is ours.
            let settled = std::path::Path::new(BOOT_SETTLED);
            for _ in 0..30 {
                if settled.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            let mut follow = super::WireFollow::new(settled_wire(&wired_ifaces()));
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let found = wired_ifaces();
                for w in &found {
                    let up = std::fs::read_to_string(format!("/sys/class/net/{}/flags", w.name))
                        .ok()
                        .and_then(|f| u32::from_str_radix(f.trim().trim_start_matches("0x"), 16).ok())
                        .is_some_and(|f| f & 1 != 0);
                    if !up {
                        run_ok("ip", &["link", "set", &w.name, "up"]);
                    }
                }
                let (from, to) = match follow.look(&found) {
                    None => continue,
                    Some(super::WireNews::CableIn(iface)) => {
                        signal_dhcp(&iface, libc::SIGUSR1);
                        continue;
                    }
                    Some(super::WireNews::Moved { from, to }) => (from, to),
                };
                let _busy = locked(&BUSY);
                if let Some(from) = &from {
                    drop_link(from);
                }
                let Some(to) = to else { continue };
                let cfg = locked(&IN_FORCE).clone().unwrap_or_default();
                if let Err(e) = raise_wire(&cfg, &to) {
                    warn!("the wire on {to}: {e}");
                }
                info!("the wire moved from {} to {to}", from.as_deref().unwrap_or("nowhere"));
                // (the first look after the start finds the boot's choice or makes one: no news to anyone)
                if from.is_some() {
                    let usb = found.iter().any(|w| w.name == to && w.usb);
                    let _ = tx.send(super::NetEvent::Wire { usb });
                }
            }
        });
    }

    /// The Wi-Fi stick, when there is one: its interface's name and index.
    fn stick() -> Option<(String, u32)> {
        let wlan = wifi_iface()?;
        let index = std::fs::read_to_string(format!("/sys/class/net/{wlan}/ifindex")).ok()?.trim().parse().ok()?;
        Some((wlan, index))
    }

    /// Follows the Wi-Fi stick, a look a second ([`super::StickFollow`]): one that is there at the start or is put in
    /// later joins the network, one pulled out leaves nothing behind, and one that keeps dropping off USB stops Wi-Fi,
    /// so the hub stays up; the app hears of that, and the next Apply starts Wi-Fi again.
    pub(super) fn watch_wifi(tx: std::sync::mpsc::Sender<super::NetEvent>) {
        let _ = std::thread::Builder::new().name("wifi-stick".into()).spawn(move || {
            // the client asks under the meter's name, which the boot sets beside the program's start (rcS)
            for _ in 0..50 {
                if !std::fs::read_to_string("/proc/sys/kernel/hostname").is_ok_and(|n| n.trim() == "(none)") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let (start, mut follow) = (Instant::now(), super::StickFollow::default());
            loop {
                match follow.look(stick().map(|s| s.1), start.elapsed().as_millis() as u64) {
                    None => {}
                    // (a join takes seconds: the looks go on meanwhile, and count each drop)
                    Some(super::StickNews::Changed) => {
                        std::thread::spawn(settle_wifi);
                    }
                    Some(super::StickNews::Dropping) => {
                        let on = locked(&IN_FORCE).as_mut().is_some_and(|c| std::mem::replace(&mut c.wifi_on, false));
                        if on {
                            let _busy = locked(&BUSY);
                            leave_wifi();
                            let times = super::StickFollow::STOP_AT;
                            warn!("Wi-Fi stopped: its stick dropped off USB {times} times in a minute");
                            let _ = tx.send(super::NetEvent::WifiStopped);
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// Brings Wi-Fi in line with the stick there is now, while Wi-Fi is on: takes away what one that is gone left
    /// behind, and joins through a new one. Nothing to do where an Apply was first, or where the program was started
    /// again and what the one before it started still runs.
    fn settle_wifi() {
        let _busy = locked(&BUSY);
        let Some(cfg) = locked(&IN_FORCE).clone().filter(|c| c.wifi_on && !c.wifi_ssid.is_empty()) else { return };
        let (was, now) = (locked(&JOINED).clone(), stick());
        if was == now {
            return;
        }
        if let Some((gone, _)) = &was {
            run_ok("killall", &["wpa_supplicant"]);
            drop_link(gone);
        }
        match now {
            None => *locked(&JOINED) = None,
            Some((wlan, _)) if was.is_none() && runs_on("wpa_supplicant", &wlan) && runs_on("udhcpc", &wlan) => {
                *locked(&JOINED) = stick();
            }
            Some((wlan, _)) => {
                if let Err(e) = join_wifi(&cfg, &wlan) {
                    warn!("Wi-Fi on {wlan}: {e}");
                }
            }
        }
    }

    pub fn apply(cfg: &NetConfig) -> Result<(), String> {
        let _busy = locked(&BUSY);
        *locked(&IN_FORCE) = Some(cfg.clone());
        let found = wired_ifaces();
        // The wire and Wi-Fi side by side: a DHCP client that nobody answers takes ten seconds to say so. Without a
        // stick Wi-Fi waits for one (`watch_wifi`).
        let (wire, wifi) = std::thread::scope(|s| {
            let wifi = s.spawn(|| match wifi_iface() {
                Some(wlan) if cfg.wifi_on => join_wifi(cfg, &wlan),
                _ => {
                    leave_wifi();
                    Ok(())
                }
            });
            let wire = super::pick_wire(&found).ok_or("no network socket found".to_string()).and_then(|iface| {
                // (no other wired interface keeps an address)
                found.iter().filter(|w| w.name != iface).for_each(|w| drop_link(&w.name));
                raise_wire(cfg, iface)
            });
            (wire, wifi.join().unwrap_or(Ok(())))
        });
        let ssh = run(SSH_SERVER, &[if cfg.ssh_enabled { "on" } else { "off" }]);
        wire.and(wifi).and(ssh)
    }

    /// The address of `iface` (SIOCGIFADDR): an ioctl, not an external command, on the status path.
    fn read_iface_ipv4(iface: &str) -> Option<String> {
        iface_ipv4(iface, libc::SIOCGIFADDR).map(|a| a.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wired(name: &str, usb: bool, carrier: bool) -> Wired {
        Wired { name: name.to_string(), usb, carrier }
    }

    /// The wire is where the cable is; the meter's own socket goes first when both have one, and it is the home of
    /// the settings when nothing has.
    #[test]
    fn the_wire_is_where_the_cable_is() {
        assert_eq!(pick_wire(&[]), None);
        assert_eq!(pick_wire(&[wired("eth0", false, false)]), Some("eth0"), "the only one, cable or not");
        assert_eq!(
            pick_wire(&[wired("eth0", false, false), wired("eth1", true, true)]),
            Some("eth1"),
            "the cable is in the adapter"
        );
        assert_eq!(
            pick_wire(&[wired("eth0", false, true), wired("eth1", true, true)]),
            Some("eth0"),
            "both: the meter's own"
        );
        assert_eq!(
            pick_wire(&[wired("eth0", false, false), wired("eth1", true, false)]),
            Some("eth0"),
            "neither: the meter's own"
        );
        // the names say nothing of which is the meter's: an adapter found first is eth0
        assert_eq!(pick_wire(&[wired("eth0", true, true), wired("eth1", false, true)]), Some("eth1"));
        assert_eq!(pick_wire(&[wired("eth0", true, false), wired("eth1", false, false)]), Some("eth1"));
        // two adapters and no socket of its own (a PC): the first by name, the one with the cable before it
        assert_eq!(pick_wire(&[wired("eth2", true, false), wired("eth1", true, false)]), Some("eth1"));
        assert_eq!(pick_wire(&[wired("eth2", true, true), wired("eth1", true, false)]), Some("eth2"));
    }

    /// The follower says a move once, when it has held for two looks, and nothing while the wire stays.
    #[test]
    fn the_follower_says_a_move_once_it_holds() {
        let own = |c| wired("eth0", false, c);
        let adapter = |c| wired("eth1", true, c);
        let name = |s: &str| Some(s.to_string());
        let moved =
            |from: Option<&str>, to: &str| Some(WireNews::Moved { from: from.map(str::to_string), to: name(to) });
        let mut f = WireFollow::new(name("eth0"));
        // the cable in the meter: nothing to say, however long
        for _ in 0..3 {
            assert_eq!(f.look(&[own(true), adapter(false)]), None);
        }
        // pulled out: no cable anywhere, the settings stay where they are
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        // into the adapter: said at the second look, and only then
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert_eq!(f.look(&[own(false), adapter(true)]), moved(Some("eth0"), "eth1"));
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        // a link that drops for one look and is back moves nothing
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        // out of the adapter for good: back to the meter's own socket, which then waits for a cable
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        assert_eq!(f.look(&[own(false), adapter(false)]), moved(Some("eth1"), "eth0"));
        // the adapter pulled out of the port while it had the wire
        let mut f = WireFollow::new(name("eth1"));
        assert_eq!(f.look(&[own(false)]), None);
        assert_eq!(f.look(&[own(false)]), moved(Some("eth1"), "eth0"));
        // a start with nothing settled: the first choice is made like a move, from nowhere
        let mut f = WireFollow::new(None);
        assert_eq!(f.look(&[own(true)]), None);
        assert_eq!(f.look(&[own(true)]), moved(None, "eth0"));
        // and two different answers in a row are not two looks of one
        let mut f = WireFollow::new(name("eth0"));
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert_eq!(f.look(&[]), None);
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert_eq!(f.look(&[own(false), adapter(true)]), moved(Some("eth0"), "eth1"));
    }

    /// A stick that is there at the start, put in or pulled out is said once; one that drops off USB three times in a
    /// minute stops Wi-Fi: gone between two looks, or back as another interface within one, each is a drop. Drops a
    /// minute apart are not a loop.
    #[test]
    fn a_stick_is_followed_until_it_keeps_dropping_off() {
        use StickNews::{Changed, Dropping};
        let mut f = StickFollow::default();
        // none, then one plugged in, which stays; pulled out, and put back
        assert_eq!(f.look(None, 0), None);
        assert_eq!(f.look(Some(5), 1000), Some(Changed));
        for t in 2..10 {
            assert_eq!(f.look(Some(5), t * 1000), None);
        }
        assert_eq!(f.look(None, 10_000), Some(Changed));
        assert_eq!(f.look(None, 11_000), None);
        assert_eq!(f.look(Some(6), 12_000), Some(Changed));
        // back within a look, as another interface: the second drop in this minute, and one to join through again
        assert_eq!(f.look(Some(7), 13_000), Some(Changed));
        // the third stops it, once: the count starts again
        assert_eq!(f.look(None, 20_000), Some(Dropping));
        assert_eq!(f.look(None, 21_000), None);
        assert_eq!(f.look(Some(8), 22_000), Some(Changed));
        // drops spread wider than a minute never add up to three in one
        let mut f = StickFollow::default();
        for (i, t) in (0..6).map(|i| (i, 40_000 * i as u64)) {
            assert_eq!(f.look(Some(10 + i), t), Some(Changed), "stick {i}");
        }
    }

    /// A cable put into the interface that holds the settings is said once, so its DHCP client asks at once: the
    /// cable back in the meter after the adapter, or pulled and put back in the same socket.
    #[test]
    fn a_cable_into_the_wire_in_use_is_said_once() {
        let own = |c| wired("eth0", false, c);
        let adapter = |c| wired("eth1", true, c);
        let cable_in = |n: &str| Some(WireNews::CableIn(n.to_string()));
        // a start with the cable in: no news (the boot's client has its lease)
        let mut f = WireFollow::new(Some("eth0".to_string()));
        assert_eq!(f.look(&[own(true)]), None);
        assert_eq!(f.look(&[own(true)]), None);
        // pulled out and put back
        assert_eq!(f.look(&[own(false)]), None);
        assert_eq!(f.look(&[own(false)]), None);
        assert_eq!(f.look(&[own(true)]), cable_in("eth0"));
        assert_eq!(f.look(&[own(true)]), None);
        // a start without a cable, and one put in
        let mut f = WireFollow::new(Some("eth0".to_string()));
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        assert_eq!(f.look(&[own(true), adapter(false)]), cable_in("eth0"));
        // from the adapter back to the meter: the settings go to the meter's socket while nothing is in it, and
        // the cable arrives later
        let mut f = WireFollow::new(Some("eth1".to_string()));
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        assert!(matches!(f.look(&[own(false), adapter(false)]), Some(WireNews::Moved { .. })));
        assert_eq!(f.look(&[own(false), adapter(false)]), None);
        assert_eq!(f.look(&[own(true), adapter(false)]), cable_in("eth0"));
        // a move to an interface that has its cable already starts the client with it: no second word
        let mut f = WireFollow::new(Some("eth0".to_string()));
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        assert!(matches!(f.look(&[own(false), adapter(true)]), Some(WireNews::Moved { .. })));
        assert_eq!(f.look(&[own(false), adapter(true)]), None);
        // a cable into the other interface while this one has the wire is no news of this kind (nor a move: the
        // meter's own socket goes first only when it has a cable - and then it is a move)
        let mut f = WireFollow::new(Some("eth0".to_string()));
        assert_eq!(f.look(&[own(true), adapter(false)]), None);
        assert_eq!(f.look(&[own(true), adapter(true)]), None);
        assert_eq!(f.look(&[own(true), adapter(true)]), None);
    }

    #[test]
    fn a_scan_gives_each_network_once_with_its_strongest_signal_and_its_lock() {
        let scan = "\
BSS 00:00:5e:00:53:01(on wlan0)
\tfreq: 2437
\tsignal: -71.00 dBm
\tcapability: ESS Privacy ShortSlotTime (0x0411)
\tSSID: lab-net
\tRSN:\t * Version: 1
BSS 00:00:5e:00:53:02(on wlan0)
\tsignal: -48.00 dBm
\tSSID: lab-net
\tRSN:\t * Version: 1
BSS 00:00:5e:00:53:03(on wlan0) -- associated
\tsignal: -62.40 dBm
\tcapability: ESS ShortSlotTime (0x0401)
\tSSID: guest
BSS 00:00:5e:00:53:04(on wlan0)
\tsignal: -50.00 dBm
\tSSID: 
BSS 00:00:5e:00:53:05(on wlan0)
\tSSID: no-signal
\tWPA:\t * Version: 1
BSS 00:00:5e:00:53:06(on wlan0)
\tsignal: -55.00 dBm
\tSSID: \\x00\\x00\\x00\\x00
";
        let net = |ssid: &str, dbm, secured| WifiNet { ssid: ssid.into(), dbm, secured };
        assert_eq!(
            parse_scan(scan),
            [net("lab-net", Some(-48), true), net("guest", Some(-62), false), net("no-signal", None, true)],
            "the hidden networks (no name, or zeros) are left out"
        );
        assert!(parse_scan("").is_empty());
    }

    /// A network's name is what its bytes say, and goes back to the same bytes: `iw` spells those that are no plain
    /// characters.
    #[test]
    fn a_networks_name_is_read_from_the_scan_and_written_with_the_same_bytes() {
        let names: [(&str, &str, &[u8]); 7] = [
            ("lab-net", "lab-net", b"lab-net"),
            (r"Caf\xc3\xa9", "Caf\u{e9}", b"Caf\xc3\xa9"),
            (r"\x20Guest\x20", " Guest ", b" Guest "),
            (r#"a"b\x5cx41"#, r#"a"b\x41"#, br#"a"b\x41"#),
            // no text: an old router's own alphabet, and a line's end, which would be another line of the settings file
            (r"Caf\xe9", r"Caf\xe9", b"Caf\xe9"),
            (r"a\x0assh_enabled=1", r"a\x0assh_enabled=1", b"a\nssh_enabled=1"),
            (r"\xf0\x9f\x93\xb6", "\u{1f4f6}", b"\xf0\x9f\x93\xb6"),
        ];
        for (spelled, text, bytes) in names {
            let scan = format!("BSS 00:00:5e:00:53:01(on wlan0)\n\tSSID: {spelled}\n");
            assert_eq!(parse_scan(&scan)[0].ssid, text, "{spelled}");
            assert_eq!(name_bytes(text), bytes, "{spelled}");
        }
        // a name typed by hand is meant as typed, a backslash in it too
        assert_eq!(name_bytes(r"a\x41"), br"a\x41");
    }

    /// The key is WPA's own (IEEE 802.11i's examples), and neither the name nor the password can break out of the file.
    #[test]
    fn a_network_is_joined_with_its_name_and_key_in_hex() {
        assert_eq!(
            wpa_conf("IEEE", "password"),
            "network={\n\tssid=49454545\n\tscan_ssid=1\n\tkey_mgmt=WPA-PSK\n\t\
             psk=f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e\n}\n"
        );
        let key = |conf: &str| conf.split("psk=").nth(1).map(|k| k[..64].to_string());
        assert_eq!(
            key(&wpa_conf("ThisIsASSID", "ThisIsAPassword")).as_deref(),
            Some("0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af")
        );
        assert_eq!(wpa_conf("open", ""), "network={\n\tssid=6f70656e\n\tscan_ssid=1\n\tkey_mgmt=NONE\n}\n");
        let odd = wpa_conf("\"}\n#", "\"\\#}\n\t\u{e9}xx");
        assert_eq!(odd.lines().count(), wpa_conf("IEEE", "password").lines().count());
        assert!(!odd.contains(['"', '#', '\\']), "{odd}");
    }

    /// The settings file keeps a name and a password with the spaces they begin and end with.
    #[test]
    fn a_name_and_a_password_are_kept_with_their_spaces() {
        let set = NetConfig { wifi_ssid: " Guest ".into(), wifi_psk: "pass=word ".into(), ..NetConfig::default() };
        let mut read = NetConfig::default();
        for (key, value) in set.save_lines().lines().filter_map(|l| l.split_once('=')) {
            read.apply_kv(key, value);
        }
        assert_eq!(read, set);
    }

    #[test]
    fn the_gateway_and_the_name_server_are_read_from_the_systems_tables() {
        // 192.0.2.1 as the kernel writes it on a little-endian machine: its bytes in memory order
        let gw = u32::from_ne_bytes([192, 0, 2, 1]);
        let route = format!(
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             eth1\t00000000\t{:08X}\t0003\t0\t0\t0\t00000000\t0\t0\t0\n\
             eth0\t0002000A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n\
             eth0\t00000000\t{gw:08X}\t0003\t0\t0\t0\t00000000\t0\t0\t0\n",
            u32::from_ne_bytes([198, 51, 100, 1])
        );
        assert_eq!(route_gateway(&route, "eth0").as_deref(), Some("192.0.2.1"));
        assert_eq!(route_gateway(&route, "eth1").as_deref(), Some("198.51.100.1"));
        assert_eq!(route_gateway(&route, "eth2"), None);
        assert_eq!(
            resolv_dns("# by udhcpc\nsearch lan\nnameserver 192.0.2.53\nnameserver 192.0.2.54\n").as_deref(),
            Some("192.0.2.53")
        );
        assert_eq!(resolv_dns("search lan\n"), None);
    }

    /// The programs behind a link are known by what they were started with, by any path, for this interface.
    #[test]
    fn a_links_programs_are_known_by_their_interface() {
        let on = |line: &str, program: &str, iface: &str| works_on(line.replace(' ', "\0").as_bytes(), program, iface);
        assert!(on("udhcpc -i eth0 -s /etc/udhcpc.script -p /var/run/udhcpc.eth0.pid -b", "udhcpc", "eth0"));
        assert!(on("/sbin/udhcpc -x hostname:DM858 -i eth1 -b", "udhcpc", "eth1"));
        assert!(on("wpa_supplicant -B -i wlan0 -c /etc/wpa_supplicant.conf", "wpa_supplicant", "wlan0"));
        assert!(!on("udhcpc -i eth0 -b", "udhcpc", "eth1"), "another interface's");
        assert!(!on("udhcpc -i eth10 -b", "udhcpc", "eth1"), "a longer name is another interface");
        assert!(!on("udhcpc -i wlan0 -b -A 3", "udhcpc", "eth0"));
        assert!(!on("udhcpc -i wlan0 -b", "wpa_supplicant", "wlan0"), "another program");
        assert!(!on("sh -c udhcpc -i eth0", "udhcpc", "eth0"), "a shell that names it is not it");
        assert!(!on("udhcpd -i eth0", "udhcpc", "eth0"));
        assert!(!on("", "udhcpc", "eth0"));
        assert!(!on("udhcpc -i", "udhcpc", "eth0"));
    }
}
