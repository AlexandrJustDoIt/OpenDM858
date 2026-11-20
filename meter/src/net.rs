// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Network configuration state and (on Linux) runtime apply helpers for Ethernet/SSH.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetMode {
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

impl Default for NetMode {
    fn default() -> Self {
        Self::Dhcp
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
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            mode: NetMode::Static,
            ip: "192.168.50.147".into(),
            mask: "255.255.255.0".into(),
            gw: "192.168.50.1".into(),
            dns: "8.8.8.8".into(),
            ssh_enabled: true,
        }
    }
}

impl NetConfig {
    pub fn save_lines(&self) -> String {
        format!(
            "net_mode={}\nnet_ip={}\nnet_mask={}\nnet_gw={}\nnet_dns={}\nssh_enabled={}\n",
            self.mode.key(),
            self.ip,
            self.mask,
            self.gw,
            self.dns,
            if self.ssh_enabled { 1 } else { 0 }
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

    fn first_eth_iface() -> Option<String> {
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
                let script = "/etc/udhcpc.script";
                if !std::path::Path::new(script).exists() {
                    // try to run without script? busybox udhcpc usually needs a script; create minimal
                    let body = b"#!/bin/sh\ncase \"$1\" in\n  deconfig) ip addr flush dev \"$interface\" ;; \n  bound|renew) ip addr flush dev \"$interface\"; ip addr add \"$ip/${mask:-24}\" dev \"$interface\"; [ -n \"$router\" ] && ip route add default via \"$router\" dev \"$interface\"; if [ -n \"$dns\" ]; then : > /etc/resolv.conf; for ns in $dns; do echo nameserver $ns >> /etc/resolv.conf; done; fi ;; \nesac\n";
                    let _ = std::fs::write(script, body);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o755));
                    }
                }
                run("udhcpc", &["-i", &iface, "-s", script, "-p", &pid, "-b"]).map_err(|e| format!("DHCP start: {e}"))?;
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

        apply_ssh(cfg.ssh_enabled)?;
        Ok(iface)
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
            for i in 0..n {
                req.ifr_name[i] = name[i] as libc::c_char;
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
