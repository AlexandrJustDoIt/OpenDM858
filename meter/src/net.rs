// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Network configuration state and (on Linux) runtime apply helpers for Ethernet/SSH.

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

/// What the top bar shows for one interface: link up and the address it has.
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
    /// WiFi (a USB dongle): on/off, and the network it joins - what wpa_supplicant is started with on Apply.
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
            "wifi_ssid" => self.wifi_ssid = v.trim().to_string(),
            "wifi_psk" => self.wifi_psk = v.trim().to_string(),
            _ => {}
        }
    }

    pub fn apply_runtime(&self) -> Result<String, String> {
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

    pub fn status_text(&self) -> String {
        #[cfg(target_os = "linux")]
        {
            linux::status_text(self)
        }
        #[cfg(not(target_os = "linux"))]
        {
            format!("Mode: {}\nSSH: {}", self.mode.name(), if self.ssh_enabled { "on" } else { "off" })
        }
    }

    /// The wired interface as the top bar shows it.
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

/// The networks of an `iw ... scan`: one a name, the strongest of its access points, the strongest first (those
/// without a signal last). A network is secured when it says RSN or WPA, or its capabilities say Privacy.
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
            net.ssid = s.trim().to_string();
        } else if l.starts_with("RSN:") || l.starts_with("WPA:") || (l.starts_with("capability:") && l.contains("Privacy")) {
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
            // the scan needs the interface up; iw may also sit outside the app's PATH
            let _ = std::process::Command::new("ip").args(["link", "set", &wlan, "up"]).status();
            for iw in ["iw", "/usr/sbin/iw"] {
                if let Ok(out) = std::process::Command::new(iw).args(["dev", &wlan, "scan"]).output() {
                    if out.status.success() {
                        return parse_scan(&String::from_utf8_lossy(&out.stdout));
                    }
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
    vec![net("MyWiFi", -48, true), net("Lab-2G", -60, true), net("Lab-5G", -67, true), net("Home", -74, true), net("Guest", -81, false)]
}

/// What the settings say of the wire: whether it is a USB adapter's, whether a cable is in, its hardware address, and
/// the subnet mask, gateway and DNS server it has (DHCP's, or the static ones in use).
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

/// The gateway of `iface` in `/proc/net/route`: its default route's. The kernel writes an address as the number its
/// four bytes are in the machine's own order.
pub fn route_gateway(route: &str, iface: &str) -> Option<String> {
    route.lines().skip(1).find_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        (f.len() > 2 && f[0] == iface && f[1] == "00000000").then(|| u32::from_str_radix(f[2], 16).ok()).flatten()
    })
    .map(|gw| std::net::Ipv4Addr::from(gw.to_ne_bytes()).to_string())
}

/// The first name server of a `resolv.conf`.
pub fn resolv_dns(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("nameserver").map(|s| s.trim().to_string())).filter(|s| !s.is_empty())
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

/// The Wi-Fi stick dropping off USB again and again. On a hub without power of its own the radio's start takes the
/// hub down, and wpa_supplicant starts the radio again each time the stick comes back: a loop with no end. A look a
/// second at the stick's interface - gone, or back as another one (its index changes) - counts a drop; three in a
/// minute stop Wi-Fi until it is applied again.
#[derive(Debug, Default)]
pub struct StickDrops {
    index: Option<u32>,
    drops: Vec<u64>,
}

impl StickDrops {
    /// The drops in a minute that stop Wi-Fi.
    pub const STOP_AT: usize = 3;
    const WINDOW_MS: u64 = 60_000;

    /// A look at `now_ms`: the stick's interface index, `None` without a stick. True when the stick has dropped
    /// often enough to stop Wi-Fi; the count starts again from there.
    pub fn look(&mut self, index: Option<u32>, now_ms: u64) -> bool {
        if self.index.is_some() && index != self.index {
            self.drops.push(now_ms);
        }
        self.index = index;
        self.drops.retain(|t| now_ms.saturating_sub(*t) < Self::WINDOW_MS);
        if self.drops.len() < Self::STOP_AT {
            return false;
        }
        self.drops.clear();
        true
    }
}

/// Whether a process started with these words is the DHCP client (busybox's udhcpc) of `iface`.
pub fn is_dhcp_client_of(words: &[&[u8]], iface: &str) -> bool {
    let Some(first) = words.first() else { return false };
    let name = first.rsplit(|b| *b == b'/').next().unwrap_or(first);
    name == b"udhcpc" && words.windows(2).any(|w| w[0] == b"-i" && w[1] == iface.as_bytes())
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

/// Watches the Wi-Fi stick (the meter only, [`StickDrops`]): `tx` hears when Wi-Fi was stopped for it.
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
    Applied(Result<String, String>),
    Scanned(Vec<WifiNet>),
    /// The cable moved: the wire is a USB adapter's interface now, or the meter's own.
    Wire { usb: bool },
    /// Wi-Fi was stopped: its stick kept dropping off USB ([`StickDrops`]).
    WifiStopped,
}

/// Runs the blocking network work (the whole Apply: the wire, WiFi, SSH) off the UI thread.
pub fn spawn_apply(cfg: NetConfig, tx: std::sync::mpsc::Sender<NetEvent>) {
    std::thread::spawn(move || {
        let _ = tx.send(NetEvent::Applied(cfg.apply_runtime()));
    });
}

/// Runs the dongle's scan (`iw` takes a couple of seconds on the meter) off the UI thread.
pub fn spawn_scan(tx: std::sync::mpsc::Sender<NetEvent>) {
    std::thread::spawn(move || {
        let _ = tx.send(NetEvent::Scanned(scan_wifi_networks()));
    });
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{NetConfig, NetMode};
    use std::process::Command;

    fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
        let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("{cmd} {} failed", args.join(" ")))
        }
    }

    fn run_ok(cmd: &str, args: &[&str]) {
        let _ = Command::new(cmd).args(args).status();
    }

    /// Where udhcpc's script lives: busybox udhcpc configures nothing itself - the lease reaches an
    /// interface through this script on its events.
    const UDHCPC_SCRIPT: &str = "/etc/udhcpc.script";

    /// Writes the minimal udhcpc script once; the wire's DHCP and the dongle's both need it. Without
    /// `-s` udhcpc runs a default path the image does not carry and the interface never gets an address.
    fn ensure_udhcpc_script() {
        if std::path::Path::new(UDHCPC_SCRIPT).exists() {
            return;
        }
        let body = b"#!/bin/sh\ncase \"$1\" in\n  deconfig) ip addr flush dev \"$interface\" ;; \n  bound|renew) ip addr flush dev \"$interface\"; ip addr add \"$ip/${mask:-24}\" dev \"$interface\"; [ -n \"$router\" ] && ip route add default via \"$router\" dev \"$interface\"; if [ -n \"$dns\" ]; then : > /etc/resolv.conf; for ns in $dns; do echo nameserver $ns >> /etc/resolv.conf; done; fi ;; \nesac\n";
        let _ = std::fs::write(UDHCPC_SCRIPT, body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(UDHCPC_SCRIPT, std::fs::Permissions::from_mode(0o755));
        }
    }

    /// The wired interfaces there are: Ethernet ones (type 1) that are no WiFi dongle's.
    pub(super) fn wired_ifaces() -> Vec<super::Wired> {
        let Ok(entries) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
        let mut found: Vec<super::Wired> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                let dir = format!("/sys/class/net/{n}");
                let ethernet = std::fs::read_to_string(format!("{dir}/type")).is_ok_and(|t| t.trim() == "1");
                let wireless = ["wireless", "phy80211"].iter().any(|d| std::path::Path::new(&format!("{dir}/{d}")).exists());
                ethernet && !wireless && n != "lo"
            })
            .map(|name| {
                let dir = format!("/sys/class/net/{name}");
                // the device behind it: an adapter's sits under the USB host's (.../usb1/1-1/1-1.4/...)
                let usb = std::fs::canonicalize(format!("{dir}/device"))
                    .is_ok_and(|d| d.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.starts_with("usb") && c[3..].parse::<u32>().is_ok())));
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

    /// The wire's facts (`super::WireFacts`): reads of `/sys`, `/proc` and `resolv.conf`, and one ioctl.
    pub(super) fn wire_facts() -> Option<super::WireFacts> {
        let found = wired_ifaces();
        let name = super::pick_wire(&found)?.to_string();
        let w = found.iter().find(|w| w.name == name)?;
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Some(super::WireFacts {
            usb: w.usb,
            carrier: w.carrier,
            mac: read(&format!("/sys/class/net/{name}/address")).trim().to_ascii_uppercase(),
            mask: read_iface_mask(&name).unwrap_or_default(),
            gateway: super::route_gateway(&read("/proc/net/route"), &name).unwrap_or_default(),
            dns: super::resolv_dns(&read("/etc/resolv.conf")).unwrap_or_default(),
        })
    }

    /// The subnet mask of `iface` (SIOCGIFNETMASK), as `read_iface_ipv4` reads its address.
    fn read_iface_mask(iface: &str) -> Option<String> {
        #[repr(C)]
        struct SockAddrIn {
            sin_family: libc::sa_family_t,
            sin_port: u16,
            sin_addr: libc::in_addr,
            sin_zero: [u8; 8],
        }
        #[repr(C)]
        struct IfReq {
            ifr_name: [libc::c_char; libc::IFNAMSIZ],
            ifr_addr: SockAddrIn,
        }
        // SAFETY: a socket of our own, a request on the stack the size the ioctl writes, and the socket closed
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
            if fd < 0 {
                return None;
            }
            let mut req: IfReq = std::mem::zeroed();
            let name = iface.as_bytes();
            let n = name.len().min(libc::IFNAMSIZ - 1);
            for (dst, &b) in req.ifr_name.iter_mut().zip(&name[..n]) {
                *dst = b as libc::c_char;
            }
            const SIOCGIFNETMASK: libc::c_ulong = 0x891b;
            let rc = libc::ioctl(fd, SIOCGIFNETMASK as _, &mut req as *mut _);
            libc::close(fd);
            if rc != 0 {
                return None;
            }
            Some(std::net::Ipv4Addr::from(u32::from_be(req.ifr_addr.sin_addr.s_addr)).to_string())
        }
    }

    /// The WiFi interface the dongle shows up as (wlan0, or wl*/wlp* with predictable names).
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

    /// One interface as the top bar shows it: carrier (or operstate) and the IPv4 address.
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

    /// Joins the WiFi network (a USB dongle) with wpa_supplicant and brings the interface up. The
    /// addressing is always DHCP: the static settings belong to the wire - the same address on two
    /// interfaces is what switched the LAN off when WiFi went on.
    pub(super) fn apply_wifi(cfg: &super::NetConfig, wlan: &str) -> Result<String, String> {
        if cfg.wifi_ssid.trim().is_empty() {
            return Err("WiFi: no SSID set (Menu -> Network -> WiFi Config)".into());
        }
        // an open network keeps no psk line (key_mgmt NONE), a WPA-PSK one keeps the passphrase;
        // a quote or a backslash in a value escapes, as the conf requires
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut conf = String::from("ctrl_interface=/var/run/wpa_supplicant\nupdate_config=1\nnetwork={\n\tssid=\"");
        conf.push_str(&esc(cfg.wifi_ssid.trim()));
        conf.push_str("\"\n");
        if cfg.wifi_psk.is_empty() {
            conf.push_str("\tkey_mgmt=NONE\n");
        } else {
            conf.push_str(&format!("\tpsk=\"{}\"\n\tkey_mgmt=WPA-PSK\n", esc(&cfg.wifi_psk)));
        }
        conf.push_str("}\n");
        let _ = std::fs::create_dir_all("/etc");
        std::fs::write("/etc/wpa_supplicant.conf", conf).map_err(|e| format!("wpa_supplicant.conf: {e}"))?;
        run_ok("killall", &["wpa_supplicant"]);
        run_ok("ip", &["link", "set", wlan, "up"]);
        run("wpa_supplicant", &["-B", "-i", wlan, "-c", "/etc/wpa_supplicant.conf"])
            .map_err(|e| format!("{e} - is wpa_supplicant in the image?"))?;
        run_ok("ip", &["addr", "flush", "dev", wlan]);
        // without its script udhcpc gets a lease and throws it away: the interface keeps no address
        ensure_udhcpc_script();
        let wpid = format!("/var/run/udhcpc.{wlan}.pid");
        // -A 3: the client asks at once, before the dongle has joined (a dongle starting cold takes ten seconds
        // and more), and its own pause before it asks again is twenty seconds - the address came half a minute late
        run("udhcpc", &["-i", wlan, "-s", UDHCPC_SCRIPT, "-p", &wpid, "-b", "-A", "3"]).map_err(|e| format!("WiFi DHCP: {e}"))?;
        Ok(wlan.to_string())
    }

    /// Leaves the WiFi network when WiFi is switched off: the supplicant stopped, the dongle's address and its
    /// routes gone, its radio off (a scan for the SSID list brings the interface up again by itself). Without it
    /// the dongle stayed joined, with its address, until the meter restarted.
    fn leave_wifi(wlan: &str) {
        run_ok("killall", &["wpa_supplicant"]);
        run_ok("ip", &["addr", "flush", "dev", wlan]);
        run_ok("ip", &["link", "set", wlan, "down"]);
    }

    /// Written by the boot when it has set the wire up (initramfs.sh).
    const BOOT_SETTLED: &str = "/var/run/opendm858-wire";
    /// One hand on the network at a time: Apply (a worker thread) and the cable's follower.
    static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// The settings in force, for the follower: what the boot applied, then what each Apply did.
    static IN_FORCE: std::sync::Mutex<Option<NetConfig>> = std::sync::Mutex::new(None);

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
        for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
            let Ok(line) = std::fs::read(entry.path().join("cmdline")) else { continue };
            let words: Vec<&[u8]> = line.split(|b| *b == 0).collect();
            if super::is_dhcp_client_of(&words, iface) {
                unsafe { libc::kill(pid, signal); }
            }
        }
    }

    /// Gives the wire to `iface` as the settings say: DHCP, or the static address with its gateway and DNS.
    fn raise_wire(cfg: &NetConfig, iface: &str) -> Result<(), String> {
        stop_dhcp(iface);
        run_ok("ip", &["addr", "flush", "dev", iface]);
        run_ok("ip", &["link", "set", iface, "up"]);
        match cfg.mode {
            NetMode::Dhcp => {
                ensure_udhcpc_script();
                // as the boot asks (initramfs.sh): under the meter's name, and for the network's NTP servers
                let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
                let name = format!("hostname:{}", name.trim());
                let pid = format!("/var/run/udhcpc.{iface}.pid");
                let mut args = vec!["-i", iface, "-s", UDHCPC_SCRIPT, "-p", &pid, "-b", "-O", "ntpsrv"];
                if name.len() > "hostname:".len() {
                    args.extend(["-x", &name]);
                }
                run("udhcpc", &args).map_err(|e| format!("DHCP start: {e}"))?;
            }
            NetMode::Static => {
                let cidr = mask_to_prefix(&cfg.mask).unwrap_or(24);
                let addr = format!("{}/{}", cfg.ip.trim(), cidr);
                run("ip", &["addr", "add", &addr, "dev", iface]).map_err(|e| format!("set IP: {e}"))?;
                if !cfg.gw.trim().is_empty() {
                    run_ok("ip", &["route", "del", "default"]);
                    run_ok("ip", &["route", "add", "default", "via", cfg.gw.trim(), "dev", iface]);
                }
                let mut resolv = String::new();
                for ns in cfg.dns.split(|c: char| c == ',' || c.is_whitespace()) {
                    let ns = ns.trim();
                    if !ns.is_empty() {
                        resolv.push_str("nameserver ");
                        resolv.push_str(ns);
                        resolv.push('\n');
                    }
                }
                if !resolv.is_empty() {
                    let _ = std::fs::write("/etc/resolv.conf", resolv);
                }
            }
        }
        Ok(())
    }

    /// Takes the wire from `iface`: its DHCP client stopped, its address and with it its routes gone - an address
    /// left on a socket without a cable keeps the routes that lead nowhere. The interface stays up: that is how a
    /// cable shows.
    fn drop_wire(iface: &str) {
        stop_dhcp(iface);
        run_ok("ip", &["addr", "flush", "dev", iface]);
    }

    /// The wired interface the settings sit on now: the one with a DHCP client of its own, or with an address.
    fn settled_wire(found: &[super::Wired]) -> Option<String> {
        let has = |w: &&super::Wired| {
            std::path::Path::new(&format!("/var/run/udhcpc.{}.pid", w.name)).exists() || read_iface_ipv4(&w.name).is_some()
        };
        found.iter().find(has).map(|w| w.name.clone())
    }

    /// Follows the cable, a look a second: every wired interface is kept up (a cable shows on no other), and when
    /// the wire moves - the cable into a USB adapter, back into the meter, an adapter pulled out - the interface
    /// it left gives up the settings and the one it went to takes them. A cable put into the interface that has
    /// them already makes its DHCP client ask at once.
    pub(super) fn watch_wire(cfg: NetConfig, tx: std::sync::mpsc::Sender<super::NetEvent>) {
        *IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(cfg);
        let _ = std::thread::Builder::new().name("wire".into()).spawn(move || {
            // The boot gives the wire its settings itself, beside the meter's start (initramfs.sh), and says so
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
                let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(from) = &from {
                    drop_wire(from);
                }
                let Some(to) = to else { continue };
                let cfg = IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
                if let Err(e) = raise_wire(&cfg, &to) {
                    eprintln!("opendm858: the wire on {to}: {e}");
                }
                eprintln!("opendm858: the wire moved from {} to {to}", from.as_deref().unwrap_or("nowhere"));
                // (the first look after the start finds the boot's choice or makes one: no news to anyone)
                if from.is_some() {
                    let usb = found.iter().any(|w| w.name == to && w.usb);
                    let _ = tx.send(super::NetEvent::Wire { usb });
                }
            }
        });
    }

    /// The Wi-Fi stick's interface index, when there is a stick.
    fn wifi_index() -> Option<u32> {
        let wlan = wifi_iface()?;
        std::fs::read_to_string(format!("/sys/class/net/{wlan}/ifindex")).ok()?.trim().parse().ok()
    }

    /// Watches the Wi-Fi stick, a look a second ([`super::StickDrops`]): when it keeps dropping off USB while Wi-Fi
    /// is on, the supplicant stops, the stick's client and radio with it, so the hub stays up; the app hears of it.
    /// The next Apply starts Wi-Fi again.
    pub(super) fn watch_wifi(tx: std::sync::mpsc::Sender<super::NetEvent>) {
        let _ = std::thread::Builder::new().name("wifi-stick".into()).spawn(move || {
            let start = std::time::Instant::now();
            let mut drops = super::StickDrops::default();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let stop = drops.look(wifi_index(), start.elapsed().as_millis() as u64);
                let on = IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|c| c.wifi_on);
                if !(stop && on) {
                    continue;
                }
                let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
                run_ok("killall", &["wpa_supplicant"]);
                if let Some(wlan) = wifi_iface() {
                    stop_dhcp(&wlan);
                    run_ok("ip", &["link", "set", &wlan, "down"]);
                }
                eprintln!("opendm858: Wi-Fi stopped: its stick dropped off USB {} times in a minute", super::StickDrops::STOP_AT);
                let _ = tx.send(super::NetEvent::WifiStopped);
            }
        });
    }

    pub fn apply(cfg: &NetConfig) -> Result<String, String> {
        let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        *IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(cfg.clone());
        let found = wired_ifaces();
        let iface = super::pick_wire(&found).map(str::to_string).ok_or_else(|| "no network interface found".to_string())?;
        let _ = std::fs::create_dir_all("/etc");
        let _ = std::fs::create_dir_all("/var/run");

        // every DHCP client stops (the dongle's starts again below), and no other wired interface keeps an address
        run_ok("killall", &["udhcpc"]);
        for w in found.iter().filter(|w| w.name != iface) {
            drop_wire(&w.name);
        }
        raise_wire(cfg, &iface)?;

        // a WiFi dongle joins the same way as the wire, when WiFi is on
        let mut done = iface;
        if cfg.wifi_on {
            let wlan = wifi_iface().ok_or("no WiFi interface (dongle not present)")?;
            let wlan = apply_wifi(cfg, &wlan)?;
            done.push('+');
            done.push_str(&wlan);
        } else if let Some(wlan) = wifi_iface() {
            leave_wifi(&wlan);
        }

        apply_ssh(cfg.ssh_enabled)?;
        Ok(done)
    }

    pub fn apply_ssh(enabled: bool) -> Result<(), String> {
        run_ok("killall", &["dropbear"]);
        if !enabled {
            return Ok(());
        }
        if !std::path::Path::new("/usr/sbin/dropbear").exists() && !std::path::Path::new("/bin/dropbear").exists() {
            return Err("dropbear binary not found".into());
        }
        let dropbear = if std::path::Path::new("/usr/sbin/dropbear").exists() { "/usr/sbin/dropbear" } else { "/bin/dropbear" };
        let dropbearkey = if std::path::Path::new("/usr/bin/dropbearkey").exists() { "/usr/bin/dropbearkey" } else if std::path::Path::new("/bin/dropbearkey").exists() { "/bin/dropbearkey" } else { "" };
        let _ = std::fs::create_dir_all("/etc/dropbear");
        let _ = std::fs::create_dir_all("/root");
        let _ = std::fs::create_dir_all("/var/log");
        // ensure root account allows login in minimal env
        ensure_root_auth_files();
        // host keys
        if !std::path::Path::new("/etc/dropbear/dropbear_ed25519_host_key").exists() && !dropbearkey.is_empty() {
            run_ok(dropbearkey, &["-t", "ed25519", "-f", "/etc/dropbear/dropbear_ed25519_host_key"]);
        }
        if !std::path::Path::new("/etc/dropbear/dropbear_rsa_host_key").exists() && !dropbearkey.is_empty() {
            run_ok(dropbearkey, &["-t", "rsa", "-f", "/etc/dropbear/dropbear_rsa_host_key"]);
        }
        // start server (allow blank password via our patched build behavior if configured)
        let status = Command::new(dropbear)
            .args(["-R", "-B", "-p", "22"])
            .status()
            .map_err(|e| format!("start dropbear: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("failed to start dropbear".into())
        }
    }

    fn ensure_root_auth_files() {
        // Minimal passwd/group/shadow entries so dropbear can resolve root; best-effort.
        let _ = std::fs::write("/etc/passwd", "root::0:0:root:/root:/bin/sh\n");
        let _ = std::fs::write("/etc/group", "root:x:0:\n");
        let _ = std::fs::write("/etc/shadow", "root::19000:0:99999:7:::\n");
        let _ = std::fs::write("/etc/shells", "/bin/sh\n");
        let _ = std::fs::create_dir_all("/root/.ssh");
    }

    pub fn status_text(cfg: &NetConfig) -> String {
        let iface = wire().unwrap_or_else(|| "(no iface)".into());
        let ip = read_iface_ipv4(&iface).unwrap_or_else(|| "-".into());
        let mut s = format!("Iface: {iface}\nMode: {}\nIP: {ip}", cfg.mode.name());
        if cfg.mode == NetMode::Static {
            s.push_str(&format!("\nCfg IP: {}\nMask: {}\nGW: {}\nDNS: {}", cfg.ip, cfg.mask, cfg.gw, cfg.dns));
        }
        s.push_str(&format!("\nSSH: {} (port 22)", if cfg.ssh_enabled { "on" } else { "off" }));
        // the dongle's line: the interface it got and its address
        match wifi_iface() {
            Some(w) => {
                let ip = read_iface_ipv4(&w).unwrap_or_else(|| "-".into());
                s.push_str(&format!("\nWLAN: {w} {ip}"));
            }
            None => match super::fake_wlan() {
                Some(f) => s.push_str(&format!("\nWLAN: (simulated) {}", f.ip)),
                None => s.push_str("\nWLAN: (no dongle)"),
            },
        }
        s
    }

    fn read_iface_ipv4(iface: &str) -> Option<String> {
        if iface == "(no iface)" || iface.is_empty() {
            return None;
        }
        // Avoid spawning external commands in UI/status path; use ioctl(SIOCGIFADDR).
        #[repr(C)]
        struct SockAddrIn {
            sin_family: libc::sa_family_t,
            sin_port: u16,
            sin_addr: libc::in_addr,
            sin_zero: [u8; 8],
        }
        #[repr(C)]
        struct IfReq {
            ifr_name: [libc::c_char; libc::IFNAMSIZ],
            ifr_addr: SockAddrIn,
        }
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
            if fd < 0 { return None; }
            let mut req: IfReq = std::mem::zeroed();
            let name = iface.as_bytes();
            let n = name.len().min(libc::IFNAMSIZ - 1);
            for (dst, &b) in req.ifr_name.iter_mut().zip(&name[..n]) {
                *dst = b as libc::c_char;
            }
            // SIOCGIFADDR = 0x8915 on Linux
            const SIOCGIFADDR: libc::c_ulong = 0x8915;
            let rc = libc::ioctl(fd, SIOCGIFADDR as _, &mut req as *mut _);
            libc::close(fd);
            if rc != 0 { return None; }
            let ip = std::net::Ipv4Addr::from(u32::from_be(req.ifr_addr.sin_addr.s_addr));
            Some(ip.to_string())
        }
    }

    fn mask_to_prefix(mask: &str) -> Option<u8> {
        let parts: Vec<u8> = mask.trim().split('.').filter_map(|p| p.parse().ok()).collect();
        if parts.len() != 4 { return None; }
        let mut n: u32 = 0;
        for p in parts { n = (n << 8) | p as u32; }
        Some(n.count_ones() as u8)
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
        assert_eq!(pick_wire(&[wired("eth0", false, false), wired("eth1", true, true)]), Some("eth1"), "the cable is in the adapter");
        assert_eq!(pick_wire(&[wired("eth0", false, true), wired("eth1", true, true)]), Some("eth0"), "both: the meter's own");
        assert_eq!(pick_wire(&[wired("eth0", false, false), wired("eth1", true, false)]), Some("eth0"), "neither: the meter's own");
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
        let moved = |from: Option<&str>, to: &str| Some(WireNews::Moved { from: from.map(str::to_string), to: name(to) });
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

    /// A stick that drops off USB three times in a minute stops Wi-Fi: gone between two looks, or back as another
    /// interface within one, each is a drop; a stick plugged in, or one that stays, is none; drops a minute apart
    /// are not a loop.
    #[test]
    fn a_stick_that_keeps_dropping_off_stops_wifi() {
        let mut d = StickDrops::default();
        // none, then one plugged in, which stays
        assert!(!d.look(None, 0));
        for t in 1..10 {
            assert!(!d.look(Some(5), t * 1000));
        }
        // the hub drops: gone for a look and back as another interface, then back within a look - two drops
        assert!(!d.look(None, 10_000));
        assert!(!d.look(Some(6), 11_000));
        assert!(!d.look(Some(7), 12_000));
        // the third in the minute stops it, once: the count starts again
        assert!(d.look(None, 20_000));
        assert!(!d.look(None, 21_000));
        assert!(!d.look(Some(8), 22_000));
        // drops spread wider than a minute never add up to three in one
        let mut d = StickDrops::default();
        for (i, t) in (0..6).map(|i| (i, 40_000 * i as u64)) {
            assert!(!d.look(Some(10 + i), t), "drop {i}");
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

    /// A DHCP client is known by what it was started with: busybox's udhcpc, by any path, for this interface.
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
";
        let net = |ssid: &str, dbm, secured| WifiNet { ssid: ssid.into(), dbm, secured };
        assert_eq!(
            parse_scan(scan),
            [net("lab-net", Some(-48), true), net("guest", Some(-62), false), net("no-signal", None, true)],
            "the hidden network (no name) is left out"
        );
        assert!(parse_scan("").is_empty());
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
        assert_eq!(resolv_dns("# by udhcpc\nsearch lan\nnameserver 192.0.2.53\nnameserver 192.0.2.54\n").as_deref(), Some("192.0.2.53"));
        assert_eq!(resolv_dns("search lan\n"), None);
    }

    #[test]
    fn a_dhcp_client_is_known_by_its_interface() {
        let words = |line: &'static str| -> Vec<&'static [u8]> { line.split(' ').map(str::as_bytes).collect() };
        assert!(is_dhcp_client_of(&words("udhcpc -i eth0 -s /etc/udhcpc.script -p /var/run/udhcpc.eth0.pid -b"), "eth0"));
        assert!(is_dhcp_client_of(&words("/sbin/udhcpc -x hostname:DM858 -i eth1 -b"), "eth1"));
        assert!(!is_dhcp_client_of(&words("udhcpc -i eth0 -b"), "eth1"), "another interface's");
        assert!(!is_dhcp_client_of(&words("udhcpc -i eth10 -b"), "eth1"), "a longer name is another interface");
        assert!(!is_dhcp_client_of(&words("udhcpc -i wlan0 -b -A 3"), "eth0"));
        assert!(!is_dhcp_client_of(&words("sh -c udhcpc -i eth0"), "eth0"), "a shell that names it is not it");
        assert!(!is_dhcp_client_of(&words("udhcpd -i eth0"), "eth0"));
        assert!(!is_dhcp_client_of(&[], "eth0"));
        assert!(!is_dhcp_client_of(&words("udhcpc -i"), "eth0"));
    }
}
