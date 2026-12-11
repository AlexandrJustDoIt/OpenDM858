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

impl LinkStatus {
    /// The line the top bar's chip shows: the address, or "not connected".
    pub fn value(&self) -> &str {
        if self.up && !self.ip.is_empty() {
            self.ip.as_str()
        } else {
            "not connected"
        }
    }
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
            linux::link_status(linux::first_eth_iface().as_deref())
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

/// Makes the wire and the WiFi dongle work side by side, also in the same subnet (a DHCP lease next to
/// a static wire address, say). Without this, the kernel keeps the unplugged wire's subnet route, which
/// comes first, and sends every reply into the dead port: the meter could not be reached over WiFi.
/// It also answered ARP for both addresses on both interfaces, so the traffic came in on one interface
/// and went out on the other. Loopback comes up too, since the init script never raised it.
/// Only for the meter itself (`--live` on its front end, or PID 1); a desktop simulator leaves its host's network alone.
pub fn harden_links() {
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("ip").args(["link", "set", "lo", "up"]).status();
        let mut confs = vec!["all".to_string(), "default".to_string()];
        if let Ok(dir) = std::fs::read_dir("/proc/sys/net/ipv4/conf") {
            for e in dir.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if !confs.contains(&n) {
                    confs.push(n);
                }
            }
        }
        for c in &confs {
            for (key, val) in [("ignore_routes_with_linkdown", "1"), ("arp_ignore", "1"), ("arp_announce", "2")] {
                let _ = std::fs::write(format!("/proc/sys/net/ipv4/conf/{c}/{key}"), val);
            }
        }
    }
}

/// The networks the WiFi dongle can see, for the SSID list: `iw`'s scan (the strongest first), or the
/// pretend list with `OPEN_DM_FAKE_WLAN`. Empty when there is no dongle - the list then offers typing
/// the SSID by hand.
pub fn scan_wifi_networks() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        if let Some(wlan) = linux::wifi_iface() {
            // the scan needs the interface up; iw may also sit outside the app's PATH
            let _ = std::process::Command::new("ip").args(["link", "set", &wlan, "up"]).status();
            for iw in ["iw", "/usr/sbin/iw"] {
                if let Ok(out) = std::process::Command::new(iw).args(["dev", &wlan, "scan"]).output() {
                    if out.status.success() {
                        let text = String::from_utf8_lossy(&out.stdout);
                        let mut names: Vec<String> = text
                            .lines()
                            .filter_map(|l| l.trim().strip_prefix("SSID: ").map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect();
                        names.sort();
                        names.dedup();
                        return names;
                    }
                }
            }
        }
    }
    if std::env::var("OPEN_DM_FAKE_WLAN").is_ok() {
        ["MyWiFi", "Lab-2G", "Lab-5G", "Home", "Guest"].iter().map(|s| s.to_string()).collect()
    } else {
        Vec::new()
    }
}

/// What a background network worker finished. Apply and the WiFi scan take seconds (wpa_supplicant,
/// udhcpc, `iw`) and must not freeze the UI thread, so they run in worker threads and report back
/// through the channel `App` keeps; `App::poll_net` picks the events up on its next pass.
#[derive(Debug)]
pub enum NetEvent {
    Applied(Result<String, String>),
    Scanned(Vec<String>),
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

    pub(super) fn first_eth_iface() -> Option<String> {
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n != "lo")
                .collect();
            names.sort();
            // prefer eth*/en*/end*
            if let Some(n) = names.iter().find(|n| n.starts_with("eth") || n.starts_with("en") || n.starts_with("end")).cloned() {
                return Some(n);
            }
            if let Some(n) = names.into_iter().next() {
                return Some(n);
            }
        }
        std::path::Path::new("/sys/class/net/eth0").exists().then(|| "eth0".to_string())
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
        run("udhcpc", &["-i", wlan, "-s", UDHCPC_SCRIPT, "-p", &wpid, "-b"]).map_err(|e| format!("WiFi DHCP: {e}"))?;
        Ok(wlan.to_string())
    }

    pub fn apply(cfg: &NetConfig) -> Result<String, String> {
        let iface = first_eth_iface().ok_or_else(|| "no network interface found".to_string())?;
        let _ = std::fs::create_dir_all("/etc");
        let _ = std::fs::create_dir_all("/var/run");

        // stop DHCP client if running
        run_ok("killall", &["udhcpc"]);
        let pid = format!("/var/run/udhcpc.{iface}.pid");
        if let Ok(s) = std::fs::read_to_string(&pid) {
            if let Ok(p) = s.trim().parse::<i32>() {
                unsafe { libc::kill(p, libc::SIGTERM); }
            }
        }
        let _ = std::fs::remove_file(&pid);

        match cfg.mode {
            NetMode::Dhcp => {
                run_ok("ip", &["addr", "flush", "dev", &iface]);
                run_ok("ip", &["link", "set", &iface, "up"]);
                ensure_udhcpc_script();
                run("udhcpc", &["-i", &iface, "-s", UDHCPC_SCRIPT, "-p", &pid, "-b"]).map_err(|e| format!("DHCP start: {e}"))?;
            }
            NetMode::Static => {
                run_ok("ip", &["addr", "flush", "dev", &iface]);
                run_ok("ip", &["link", "set", &iface, "up"]);
                let cidr = mask_to_prefix(&cfg.mask).unwrap_or(24);
                let addr = format!("{}/{}", cfg.ip.trim(), cidr);
                run("ip", &["addr", "add", &addr, "dev", &iface]).map_err(|e| format!("set IP: {e}"))?;
                if !cfg.gw.trim().is_empty() {
                    run_ok("ip", &["route", "del", "default"]);
                    run_ok("ip", &["route", "add", "default", "via", cfg.gw.trim(), "dev", &iface]);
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

        // a WiFi dongle joins the same way as the wire, when WiFi is on
        let mut done = iface;
        if cfg.wifi_on {
            let wlan = wifi_iface().ok_or("no WiFi interface (dongle not present)")?;
            let wlan = apply_wifi(cfg, &wlan)?;
            done.push('+');
            done.push_str(&wlan);
        }

        apply_ssh(cfg.ssh_enabled)?;
        super::harden_links();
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
        let iface = first_eth_iface().unwrap_or_else(|| "(no iface)".into());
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
