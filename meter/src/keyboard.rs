// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The on-screen keyboard of the touch screen: a number pad for the IPv4 fields and a QWERTY pad for
//! text (toggled with ABC / 123). It types into one named target; `ui/pages.slint` draws it as a bottom sheet.

use crate::app::Action;
use crate::ui::layout::Button;
use opendm858_render::Rect;

/// What the keyboard types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KbTarget {
    Ip,
    Mask,
    Gw,
    Dns,
    /// The continuity threshold in ohm (0.000 … 1000.000).
    ContThreshold,
    /// Pass/fail limit low bound.
    LimitLo,
    /// Pass/fail limit high bound.
    LimitHi,
    /// The WiFi network's name (SSID).
    WifiSsid,
    /// The WiFi network's password (WPA-PSK passphrase).
    WifiPsk,
}

impl KbTarget {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ip => "IP address",
            Self::Mask => "Subnet mask",
            Self::Gw => "Gateway",
            Self::Dns => "DNS server",
            Self::ContThreshold => "CONT threshold",
            Self::LimitLo => "Limit low",
            Self::LimitHi => "Limit high",
            Self::WifiSsid => "WiFi SSID",
            Self::WifiPsk => "WiFi password",
        }
    }
}

/// A keyboard on screen: its target, the buffer it types and the key states.
#[derive(Clone, Debug)]
pub struct Keyboard {
    pub target: KbTarget,
    pub buf: String,
    /// The letter keys type upper case.
    pub shift: bool,
    /// The QWERTY page is up (the number pad is the default).
    pub letters: bool,
}

impl Keyboard {
    pub fn new(target: KbTarget, buf: String) -> Self {
        Self { target, buf, shift: false, letters: false }
    }

    /// The keys of the current page over `area` (after the entry line).
    pub fn buttons(&self, area: Rect) -> Vec<Button> {
        if self.letters {
            self.text_keys(area)
        } else {
            self.number_keys(area)
        }
    }

    fn key_grid(rows: &[&[&str]], area: Rect) -> Vec<Button> {
        let mut out = Vec::new();
        let h = area.h / rows.len() as i32;
        for (r, row) in rows.iter().enumerate() {
            let w = area.w / row.len() as i32;
            for (c, label) in row.iter().enumerate() {
                out.push(Button {
                    rect: Rect::new(area.x + c as i32 * w, area.y + r as i32 * h, w - 4, h - 4),
                    label: (*label).to_string(),
                    value: String::new(),
                    action: Self::key_action(label),
                    active: false,
                });
            }
        }
        out
    }

    fn key_action(label: &str) -> Action {
        match label {
            "Del" => Action::KbDel,
            "C" | "Clr" => Action::KbClear,
            "OK" => Action::KbOk,
            "Cancel" => Action::KbCancel,
            "Shift" => Action::KbShift,
            "Space" => Action::KbInput(' '),
            "ABC" | "123" => Action::KbToggleLetters,
            _ => Action::KbInput(label.chars().next().unwrap_or(' ')),
        }
    }

    /// The number pad: digits and the dot of an IPv4 address.
    fn number_keys(&self, area: Rect) -> Vec<Button> {
        Self::key_grid(
            &[
                &["1", "2", "3", "."],
                &["4", "5", "6", "-"],
                &["7", "8", "9", "Del"],
                &["C", "0", "OK", "Cancel"],
            ],
            area,
        )
    }

    /// The QWERTY page (the shift key takes the letters upper case).
    fn text_keys(&self, area: Rect) -> Vec<Button> {
        let lower = [
            &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"][..],
            &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"][..],
            &["a", "s", "d", "f", "g", "h", "j", "k", "l", "."][..],
            &["z", "x", "c", "v", "b", "n", "m", "@", "-", "_"][..],
        ];
        let mut out = Vec::new();
        let h = area.h / 5;
        for (r, row) in lower.iter().enumerate() {
            let w = area.w / row.len() as i32;
            for (c, label) in row.iter().enumerate() {
                let label = if self.shift { label.to_uppercase() } else { (*label).to_string() };
                out.push(Button {
                    rect: Rect::new(area.x + c as i32 * w, area.y + r as i32 * h, w - 4, h - 4),
                    action: Action::KbInput(label.chars().next().unwrap_or(' ')),
                    label,
                    value: String::new(),
                    active: false,
                });
            }
        }
        // the bottom row: Shift, Space, Del, 123, OK, Cancel
        let row = ["Shift", "Space", "Del", "123", "OK", "Cancel"];
        let y = area.y + 4 * h;
        let mut x = area.x;
        for label in row.iter() {
            let w = area.w / row.len() as i32;
            out.push(Button {
                rect: Rect::new(x, y, w - 4, h - 4),
                label: (*label).to_string(),
                value: String::new(),
                action: Self::key_action(label),
                active: *label == "Shift" && self.shift,
            });
            x += w;
        }
        out
    }
}

/// An IPv4 address: four decimal bytes with dots.
pub fn valid_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_cover_their_area_without_overlap() {
        let kb = Keyboard::new(KbTarget::Ip, "192.168.50.1".into());
        let area = Rect::new(0, 0, 400, 200);
        for keys in [kb.buttons(area), {
            let mut k = kb.clone();
            k.letters = true;
            k.buttons(area)
        }] {
            assert!(!keys.is_empty());
            for (i, a) in keys.iter().enumerate() {
                assert!(area.x <= a.rect.x && a.rect.x + a.rect.w <= area.x + area.w + 4, "{}", a.label);
                for b in &keys[i + 1..] {
                    let overlap = a.rect.x < b.rect.x + b.rect.w
                        && b.rect.x < a.rect.x + a.rect.w
                        && a.rect.y < b.rect.y + b.rect.h
                        && b.rect.y < a.rect.y + a.rect.h;
                    assert!(!overlap, "{} and {} overlap", a.label, b.label);
                }
            }
        }
    }

    #[test]
    fn an_ipv4_address_is_four_decimal_bytes() {
        assert!(valid_ipv4("192.168.50.1"));
        assert!(valid_ipv4("255.255.255.0"));
        assert!(!valid_ipv4("256.0.0.1"));
        assert!(!valid_ipv4("192.168.50"));
        assert!(!valid_ipv4("192.168.50.1.2"));
        assert!(!valid_ipv4("192.168.50.a"));
        assert!(!valid_ipv4(""));
    }
}
