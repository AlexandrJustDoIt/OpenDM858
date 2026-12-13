// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visual themes for the meter UI. Colors are the primary customization point; layout is shared.

use opendm858_render::{rgb, Rgb};

/// Identifies a built-in theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeId {
    #[default]
    Dark,
    CandyClub,
    Light,
    Amber,
    Night,
    Ocean,
}

impl ThemeId {
    pub const ALL: [Self; 6] = [Self::Dark, Self::CandyClub, Self::Light, Self::Amber, Self::Night, Self::Ocean];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::CandyClub => "Candy Club",
            Self::Light => "Light",
            Self::Amber => "Amber",
            Self::Night => "Night (red)",
            Self::Ocean => "Ocean",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::CandyClub => "candy_club",
            Self::Light => "light",
            Self::Amber => "amber",
            Self::Night => "night",
            Self::Ocean => "ocean",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "candy_club" | "candy club" | "candyclub" | "candy" => Some(Self::CandyClub),
            "light" | "lite" | "day" => Some(Self::Light),
            "amber" | "vfd" | "retro" => Some(Self::Amber),
            "night" | "red" | "night (red)" => Some(Self::Night),
            "ocean" | "blue" => Some(Self::Ocean),
            _ => None,
        }
    }

    pub fn theme(self) -> Theme {
        match self {
            Self::Dark => Theme::dark(),
            Self::CandyClub => Theme::candy_club(),
            Self::Light => Theme::light(),
            Self::Amber => Theme::amber(),
            Self::Night => Theme::night(),
            Self::Ocean => Theme::ocean(),
        }
    }
}

/// Color palette and basic visual parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: ThemeId,
    pub bg: Rgb,
    pub bar: Rgb,
    pub panel: Rgb,
    pub panel_border: Rgb,
    pub btn: Rgb,
    pub btn_border: Rgb,
    pub btn_active: Rgb,
    pub btn_active_border: Rgb,
    pub btn_on: Rgb,
    pub btn_on_fg: Rgb,
    pub btn_on_border: Rgb,
    pub text: Rgb,
    pub label: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub reading: Rgb,
    pub value: Rgb,
    /// The settings' values at the right edge of a menu row: green on the dark themes, the light
    /// theme's dark blue on paper (green does not read on white).
    pub value_fg: Rgb,
    pub plot: Rgb,
    pub gauge: Rgb,
    pub bar_fill: Rgb,
    pub ok: Rgb,
    pub danger: Rgb,
    pub warn: Rgb,
    pub unit: Rgb,
    pub radius: i32,
}

impl Theme {
    pub fn dark() -> Self {
        // Dark scope style: neutral dark surfaces, subtle borders, white accent.
        Self {
            id: ThemeId::Dark,
            bg: rgb(0x0a, 0x0a, 0x0b),
            bar: rgb(0x15, 0x15, 0x16),
            panel: rgb(0x12, 0x12, 0x13),
            panel_border: rgb(0x2c, 0x2c, 0x2e),
            btn: rgb(0x1e, 0x1e, 0x20),
            btn_border: rgb(0x34, 0x34, 0x37),
            btn_active: rgb(0x24, 0x24, 0x28),
            btn_active_border: rgb(0xf4, 0xf4, 0xf4),
            btn_on: rgb(0x00, 0x80, 0xc8),
            btn_on_fg: rgb(0xf2, 0xf2, 0xf2),
            btn_on_border: rgb(0xf2, 0xf2, 0xf2),
            text: rgb(0xf2, 0xf2, 0xf2),
            label: rgb(0xc8, 0xc8, 0xc8),
            dim: rgb(0x90, 0x90, 0x92),
            accent: rgb(0xf4, 0xf4, 0xf4),
            reading: rgb(0xf2, 0xf0, 0x20),
            value: rgb(0xf2, 0xf0, 0x20),
            value_fg: rgb(0x40, 0xff, 0x40),
            plot: rgb(0xf2, 0xf0, 0x20),
            gauge: rgb(0x33, 0xa8, 0xe6),
            bar_fill: rgb(0x35, 0xb0, 0xee),
            ok: rgb(0x3f, 0xb9, 0x50),
            danger: rgb(0xf8, 0x51, 0x49),
            warn: rgb(0xe3, 0xb3, 0x41),
            unit: rgb(0xc8, 0xc8, 0xc8),
            radius: 6,
        }
    }

    pub fn candy_club() -> Self {
        // Vibrant purple with neon accents.
        Self {
            id: ThemeId::CandyClub,
            bg: rgb(0x14, 0x08, 0x26),
            bar: rgb(0x1f, 0x0c, 0x36),
            panel: rgb(0x18, 0x09, 0x2d),
            panel_border: rgb(0x4e, 0x1c, 0x6c),
            btn: rgb(0x27, 0x12, 0x40),
            btn_border: rgb(0x64, 0x2e, 0x84),
            btn_active: rgb(0x38, 0x12, 0x4a),
            btn_active_border: rgb(0xff, 0x5f, 0xe3),
            btn_on: rgb(0xff, 0x5f, 0xe3),
            btn_on_fg: rgb(0x14, 0x08, 0x26),
            btn_on_border: rgb(0x14, 0x08, 0x26),
            text: rgb(0xff, 0xf6, 0xff),
            label: rgb(0xe9, 0xd6, 0xf8),
            dim: rgb(0xb2, 0x90, 0xcc),
            accent: rgb(0xff, 0xe8, 0x5e),
            reading: rgb(0xb8, 0xff, 0x4a),
            value: rgb(0xb8, 0xff, 0x4a),
            value_fg: rgb(0x40, 0xff, 0x40),
            plot: rgb(0xff, 0xe8, 0x5e),
            gauge: rgb(0x66, 0xd9, 0xef),
            bar_fill: rgb(0x66, 0xd9, 0xef),
            ok: rgb(0x72, 0xff, 0xc8),
            danger: rgb(0xff, 0x66, 0x98),
            warn: rgb(0xff, 0xe8, 0x5e),
            unit: rgb(0xf2, 0xd8, 0xf6),
            radius: 12,
        }
    }

    pub fn light() -> Self {
        // Light counterpart of Dark: paper-white surfaces, ink text, one blue accent.
        Self {
            id: ThemeId::Light,
            bg: rgb(0xf2, 0xf3, 0xf5),
            bar: rgb(0xe7, 0xe9, 0xec),
            panel: rgb(0xff, 0xff, 0xff),
            panel_border: rgb(0xc9, 0xcf, 0xd6),
            btn: rgb(0xe8, 0xea, 0xee),
            btn_border: rgb(0xbd, 0xc4, 0xcc),
            btn_active: rgb(0xd8, 0xe4, 0xf8),
            btn_active_border: rgb(0x26, 0x57, 0xc9),
            btn_on: rgb(0x26, 0x57, 0xc9),
            btn_on_fg: rgb(0xff, 0xff, 0xff),
            btn_on_border: rgb(0xbd, 0xc4, 0xcc),
            text: rgb(0x1b, 0x1f, 0x25),
            label: rgb(0x49, 0x50, 0x5a),
            dim: rgb(0x7a, 0x83, 0x8e),
            accent: rgb(0x26, 0x57, 0xc9),
            reading: rgb(0x26, 0x57, 0xc9),
            value: rgb(0x3d, 0x2b, 0x1f),
            value_fg: rgb(0x3d, 0x2b, 0x1f),
            plot: rgb(0x26, 0x57, 0xc9),
            gauge: rgb(0x2b, 0x86, 0xc2),
            bar_fill: rgb(0xb2, 0xb8, 0xbf),
            ok: rgb(0x1c, 0x8a, 0x3f),
            danger: rgb(0xc6, 0x28, 0x28),
            warn: rgb(0xb0, 0x72, 0x06),
            unit: rgb(0x49, 0x50, 0x5a),
            radius: 6,
        }
    }
}

impl Theme {
    pub fn amber() -> Self {
        // An old amber display: warm black, everything in one amber hue and its dimmer shades.
        Self {
            id: ThemeId::Amber,
            bg: rgb(0x0d, 0x09, 0x04),
            bar: rgb(0x18, 0x10, 0x08),
            panel: rgb(0x12, 0x0c, 0x06),
            panel_border: rgb(0x3c, 0x2a, 0x14),
            btn: rgb(0x1f, 0x15, 0x0b),
            btn_border: rgb(0x4c, 0x35, 0x18),
            btn_active: rgb(0x2b, 0x1d, 0x0e),
            btn_active_border: rgb(0xff, 0xb0, 0x00),
            btn_on: rgb(0xff, 0xb0, 0x00),
            btn_on_fg: rgb(0x12, 0x0c, 0x06),
            btn_on_border: rgb(0x12, 0x0c, 0x06),
            text: rgb(0xff, 0xd9, 0xa0),
            label: rgb(0xe8, 0xb8, 0x78),
            dim: rgb(0xa0, 0x7a, 0x48),
            accent: rgb(0xff, 0xb0, 0x00),
            reading: rgb(0xff, 0xb0, 0x00),
            value: rgb(0xff, 0xb0, 0x00),
            value_fg: rgb(0xff, 0xc8, 0x40),
            plot: rgb(0xff, 0xb0, 0x00),
            gauge: rgb(0xff, 0x8c, 0x1a),
            bar_fill: rgb(0xe0, 0x90, 0x20),
            ok: rgb(0xc8, 0xd0, 0x40),
            danger: rgb(0xff, 0x50, 0x30),
            warn: rgb(0xff, 0xd0, 0x40),
            unit: rgb(0xe8, 0xb8, 0x78),
            radius: 4,
        }
    }

    pub fn night() -> Self {
        // For a dark lab: only reds on black, nothing that spoils eyes used to the dark. Danger is the one bright
        // colour, so it still stands out.
        Self {
            id: ThemeId::Night,
            bg: rgb(0x00, 0x00, 0x00),
            bar: rgb(0x0c, 0x03, 0x03),
            panel: rgb(0x08, 0x02, 0x02),
            panel_border: rgb(0x3a, 0x0e, 0x0e),
            btn: rgb(0x14, 0x05, 0x05),
            btn_border: rgb(0x4a, 0x14, 0x14),
            btn_active: rgb(0x1e, 0x07, 0x07),
            btn_active_border: rgb(0xff, 0x30, 0x30),
            btn_on: rgb(0xa0, 0x16, 0x16),
            btn_on_fg: rgb(0xff, 0xa0, 0x90),
            btn_on_border: rgb(0xff, 0x30, 0x30),
            text: rgb(0xff, 0x6a, 0x5a),
            label: rgb(0xd8, 0x50, 0x40),
            dim: rgb(0x8a, 0x30, 0x28),
            accent: rgb(0xff, 0x40, 0x30),
            reading: rgb(0xff, 0x3a, 0x2a),
            value: rgb(0xff, 0x3a, 0x2a),
            value_fg: rgb(0xff, 0x7a, 0x60),
            plot: rgb(0xff, 0x3a, 0x2a),
            gauge: rgb(0xc0, 0x28, 0x18),
            bar_fill: rgb(0xc0, 0x28, 0x18),
            ok: rgb(0xff, 0x8a, 0x50),
            danger: rgb(0xff, 0xe0, 0xd0),
            warn: rgb(0xff, 0x9a, 0x40),
            unit: rgb(0xd8, 0x50, 0x40),
            radius: 6,
        }
    }

    pub fn ocean() -> Self {
        // Deep blue-grey surfaces, a cyan reading and a warm trace that stands apart from it.
        Self {
            id: ThemeId::Ocean,
            bg: rgb(0x0b, 0x16, 0x22),
            bar: rgb(0x10, 0x20, 0x30),
            panel: rgb(0x0e, 0x1b, 0x29),
            panel_border: rgb(0x24, 0x40, 0x5a),
            btn: rgb(0x15, 0x28, 0x3a),
            btn_border: rgb(0x2c, 0x4c, 0x68),
            btn_active: rgb(0x1a, 0x32, 0x48),
            btn_active_border: rgb(0x5c, 0xe1, 0xe6),
            btn_on: rgb(0x1e, 0x9b, 0xb0),
            btn_on_fg: rgb(0xf0, 0xfb, 0xff),
            btn_on_border: rgb(0xf0, 0xfb, 0xff),
            text: rgb(0xe6, 0xf1, 0xf8),
            label: rgb(0xb4, 0xca, 0xd8),
            dim: rgb(0x78, 0x91, 0xa6),
            accent: rgb(0x5c, 0xe1, 0xe6),
            reading: rgb(0x5c, 0xe1, 0xe6),
            value: rgb(0x6f, 0xf2, 0xe6),
            value_fg: rgb(0x7e, 0xe7, 0x87),
            plot: rgb(0xff, 0xcf, 0x5c),
            gauge: rgb(0x3f, 0xa7, 0xd6),
            bar_fill: rgb(0x3f, 0xa7, 0xd6),
            ok: rgb(0x4c, 0xd8, 0x8a),
            danger: rgb(0xff, 0x6b, 0x6b),
            warn: rgb(0xff, 0xcf, 0x5c),
            unit: rgb(0xb4, 0xca, 0xd8),
            radius: 10,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

#[cfg(test)]
mod tests {
    use super::ThemeId;

    #[test]
    fn every_theme_is_found_by_its_key_and_its_name() {
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::parse(id.key()), Some(id));
            assert_eq!(ThemeId::parse(id.name()), Some(id), "{}", id.name());
            assert_eq!(id.theme().id, id);
        }
    }
}
