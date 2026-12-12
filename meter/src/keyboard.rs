// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The on-screen keyboard of the touch screen: a number pad for the IPv4 fields, a QWERTY pad for text
//! and a symbols pad that covers every printable symbol of a WPA passphrase (ABC / 123 / Sym switch
//! pages). It types into one named target; `ui/pages.slint` draws it as a bottom sheet.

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
    /// The date, `2026-01-15` (the Clock page).
    Date,
    /// The time of day, `14:05` or `14:05:30`.
    Time,
    /// The meter's offset from UTC, `+02:00`.
    UtcOffset,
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
            Self::Date => "Date (year-month-day)",
            Self::Time => "Time (hour:minute)",
            Self::UtcOffset => "UTC offset (hours:minutes)",
        }
    }
}

/// The page of keys on screen: the number pad, the QWERTY pad and the symbols pad - a WPA passphrase
/// mixes case, digits and symbols, so the password keyboard offers all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KbPage {
    /// Digits and the dot of an IPv4 address (the default for the numeric fields).
    Numbers,
    /// QWERTY (the default for the text fields: the SSID and the password).
    Letters,
    /// Every printable ASCII symbol a password may carry.
    Symbols,
}

/// A keyboard on screen: its target, the buffer it types and the key states.
#[derive(Clone, Debug)]
pub struct Keyboard {
    pub target: KbTarget,
    pub buf: String,
    /// The letter keys type upper case.
    pub shift: bool,
    /// The pad on show.
    pub page: KbPage,
}

impl Keyboard {
    pub fn new(target: KbTarget, buf: String) -> Self {
        // the SSID and the password are words: start on the letters, not on the number pad
        let page = match target {
            KbTarget::WifiSsid | KbTarget::WifiPsk => KbPage::Letters,
            _ => KbPage::Numbers,
        };
        Self { target, buf, shift: false, page }
    }

    /// The keys of the current page over `area` (after the entry line).
    pub fn buttons(&self, area: Rect) -> Vec<Button> {
        match self.page {
            KbPage::Numbers => self.number_keys(area),
            KbPage::Letters => self.text_keys(area),
            KbPage::Symbols => self.symbol_keys(area),
        }
    }

    /// Key `c` of `cols` in row `r` of `rows` over `area`: the keys 8 px apart, the outer ones on the area's edges.
    fn key(area: Rect, (c, cols): (usize, usize), (r, rows): (usize, usize)) -> Rect {
        const GAP: i32 = 8;
        let x = |c: usize| area.x + c as i32 * (area.w + GAP) / cols as i32;
        let y = |r: usize| area.y + r as i32 * (area.h + GAP) / rows as i32;
        Rect::new(x(c), y(r), x(c + 1) - x(c) - GAP, y(r + 1) - y(r) - GAP)
    }

    fn key_grid(rows: &[&[&str]], area: Rect) -> Vec<Button> {
        let mut out = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, label) in row.iter().enumerate() {
                out.push(Button {
                    rect: Self::key(area, (c, row.len()), (r, rows.len())),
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
            "ABC" => Action::KbPage(KbPage::Letters),
            "123" => Action::KbPage(KbPage::Numbers),
            "Sym" => Action::KbPage(KbPage::Symbols),
            _ => Action::KbInput(label.chars().next().unwrap_or(' ')),
        }
    }

    /// The number pad: digits and the dot of an IPv4 address; for a time the colon in the dot's place, and for an
    /// offset the plus sign in the letters' as well.
    fn number_keys(&self, area: Rect) -> Vec<Button> {
        let mark = if matches!(self.target, KbTarget::Time | KbTarget::UtcOffset) { ":" } else { "." };
        let third = if self.target == KbTarget::UtcOffset { "+" } else { "ABC" };
        Self::key_grid(
            &[
                &["1", "2", "3", mark],
                &["4", "5", "6", "-"],
                &["7", "8", "9", "Del"],
                &["C", "0", third, "OK", "Cancel"],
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
        for (r, row) in lower.iter().enumerate() {
            for (c, label) in row.iter().enumerate() {
                let label = if self.shift { label.to_uppercase() } else { (*label).to_string() };
                out.push(Button {
                    rect: Self::key(area, (c, row.len()), (r, 5)),
                    action: Action::KbInput(label.chars().next().unwrap_or(' ')),
                    label,
                    value: String::new(),
                    active: false,
                });
            }
        }
        // the bottom row: Shift, Space, Del, Sym, OK, Cancel
        let row = ["Shift", "Sym", "Space", "Del", "OK", "Cancel"];
        for (c, label) in row.iter().enumerate() {
            out.push(Button {
                rect: Self::key(area, (c, row.len()), (4, 5)),
                label: (*label).to_string(),
                value: String::new(),
                action: Self::key_action(label),
                active: *label == "Shift" && self.shift,
            });
        }
        out
    }

    /// The symbols pad: every printable ASCII symbol a WPA passphrase may carry (the letters are on
    /// the QWERTY page; the digits are on the number pad).
    fn symbol_keys(&self, area: Rect) -> Vec<Button> {
        Self::key_grid(
            &[
                &["!", "@", "#", "$", "%", "^", "&", "*"],
                &["(", ")", "_", "-", "+", "=", "[", "]"],
                &["{", "}", "\\", "|", ":", ";", "\"", "'"],
                &["<", ">", ",", ".", "?", "/", "`", "~"],
                &["ABC", "123", "Space", "Del", "OK", "Cancel"],
            ],
            area,
        )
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
        for page in [KbPage::Numbers, KbPage::Letters, KbPage::Symbols] {
            let mut k = kb.clone();
            k.page = page;
            let keys = k.buttons(area);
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
    fn the_password_keyboard_offers_letters_and_every_symbol() {
        let kb = Keyboard::new(KbTarget::WifiPsk, String::new());
        assert_eq!(kb.page, KbPage::Letters);
        let area = Rect::new(0, 0, 400, 200);
        let mut keys: Vec<String> = Vec::new();
        for page in [KbPage::Numbers, KbPage::Letters, KbPage::Symbols] {
            for shift in [false, true] {
                let mut k = kb.clone();
                k.page = page;
                k.shift = shift;
                keys.extend(k.buttons(area).into_iter().map(|b| {
                    if b.label == "Space" { " ".to_string() } else { b.label }
                }));
            }
        }
        for c in "AaZz09!@#$%^&*()_-+=[]{}\\|:;\"'<> ,.?/`~".chars() {
            assert!(keys.iter().any(|l| l == &c.to_string()), "no key for {:?}", c);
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
