// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visual themes for the meter UI. Colors are the primary customization point; layout is shared.

use oos_render::{rgb, Rgb};

/// Identifies a built-in theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeId {
    Oos,
    NewMain,
    Stock,
    Noir,
    CandyClub,
    PinkGlam,
}

impl ThemeId {
    pub const ALL: [Self; 6] = [Self::Oos, Self::NewMain, Self::Stock, Self::Noir, Self::CandyClub, Self::PinkGlam];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Oos => "OOS",
            Self::NewMain => "New Main",
            Self::Stock => "Stock",
            Self::Noir => "Noir",
            Self::CandyClub => "Candy Club",
            Self::PinkGlam => "Pink Glam",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Oos => "oos",
            Self::NewMain => "new_main",
            Self::Stock => "stock",
            Self::Noir => "noir",
            Self::CandyClub => "candy_club",
            Self::PinkGlam => "pink_glam",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "oos" | "oss" => Some(Self::Oos),
            "new_main" | "new main" | "newmain" | "new" => Some(Self::NewMain),
            "stock" => Some(Self::Stock),
            "noir" => Some(Self::Noir),
            "candy_club" | "candy club" | "candyclub" | "candy" => Some(Self::CandyClub),
            "pink_glam" | "pink glam" | "pinkglam" | "pink" => Some(Self::PinkGlam),
            _ => None,
        }
    }

    pub fn theme(self) -> Theme {
        match self {
            Self::Oos => Theme::oos(),
            Self::NewMain => Theme::new_main(),
            Self::Stock => Theme::stock(),
            Self::Noir => Theme::noir(),
            Self::CandyClub => Theme::candy_club(),
            Self::PinkGlam => Theme::pink_glam(),
        }
    }
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::Oos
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
    pub text: Rgb,
    pub label: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub reading: Rgb,
    pub ok: Rgb,
    pub danger: Rgb,
    pub warn: Rgb,
    pub unit: Rgb,
    pub radius: i32,
}

impl Theme {
    pub fn oos() -> Self {
        // OOS-inspired dark scope style: neutral dark surfaces, subtle borders, white accent.
        Self {
            id: ThemeId::Oos,
            bg: rgb(0x0a, 0x0a, 0x0b),
            bar: rgb(0x15, 0x15, 0x16),
            panel: rgb(0x12, 0x12, 0x13),
            panel_border: rgb(0x2c, 0x2c, 0x2e),
            btn: rgb(0x1e, 0x1e, 0x20),
            btn_border: rgb(0x34, 0x34, 0x37),
            btn_active: rgb(0x24, 0x24, 0x28),
            btn_active_border: rgb(0xf4, 0xf4, 0xf4),
            text: rgb(0xf2, 0xf2, 0xf2),
            label: rgb(0xc8, 0xc8, 0xc8),
            dim: rgb(0x90, 0x90, 0x92),
            accent: rgb(0xf4, 0xf4, 0xf4),
            reading: rgb(0xf2, 0xf2, 0xf2),
            ok: rgb(0x3f, 0xb9, 0x50),
            danger: rgb(0xf8, 0x51, 0x49),
            warn: rgb(0xe3, 0xb3, 0x41),
            unit: rgb(0xc8, 0xc8, 0xc8),
            radius: 6,
        }
    }

    pub fn new_main() -> Self {
        // Dark modern style aligned with "New Main Styles": near-black surfaces, subtle borders,
        // green-teal accent, bright white reading, clean contrast.
        Self {
            id: ThemeId::NewMain,
            bg: rgb(0x0a, 0x0a, 0x0b),
            bar: rgb(0x15, 0x15, 0x16),
            panel: rgb(0x0d, 0x0d, 0x0e),
            panel_border: rgb(0x24, 0x25, 0x28),
            btn: rgb(0x18, 0x18, 0x1a),
            btn_border: rgb(0x2e, 0x2f, 0x33),
            btn_active: rgb(0x14, 0x23, 0x1d),
            btn_active_border: rgb(0x34, 0xc7, 0x89),
            text: rgb(0xf4, 0xf4, 0xf5),
            label: rgb(0xd8, 0xd9, 0xdc),
            dim: rgb(0x8f, 0x92, 0x98),
            accent: rgb(0x34, 0xc7, 0x89),
            reading: rgb(0xf7, 0xf7, 0xf8),
            ok: rgb(0x46, 0xd1, 0x7a),
            danger: rgb(0xff, 0x5b, 0x57),
            warn: rgb(0xe3, 0xc0, 0x4a),
            unit: rgb(0xc9, 0xcd, 0xd4),
            radius: 8,
        }
    }

    pub fn stock() -> Self {
        // Inspired by stock DM858: black background, dark panels, cyan accents, yellow readings.
        Self {
            id: ThemeId::Stock,
            bg: rgb(0x00, 0x00, 0x00),
            bar: rgb(0x08, 0x0a, 0x0a),
            panel: rgb(0x04, 0x05, 0x05),
            panel_border: rgb(0x2e, 0x40, 0x40),
            btn: rgb(0x14, 0x16, 0x17),
            btn_border: rgb(0x38, 0x48, 0x48),
            btn_active: rgb(0x18, 0x1a, 0x12),
            btn_active_border: rgb(0xf0, 0xe0, 0x20),
            text: rgb(0xf0, 0xf2, 0xee),
            label: rgb(0xc8, 0xd4, 0xd4),
            dim: rgb(0x78, 0x8c, 0x8c),
            accent: rgb(0x30, 0xc8, 0xc8),
            reading: rgb(0xf2, 0xf0, 0x20),
            ok: rgb(0x40, 0xd0, 0x60),
            danger: rgb(0xff, 0x50, 0x40),
            warn: rgb(0xf0, 0xd0, 0x20),
            unit: rgb(0xd8, 0xd8, 0xa8),
            radius: 4,
        }
    }

    pub fn noir() -> Self {
        // Dark with magenta accent.
        Self {
            id: ThemeId::Noir,
            bg: rgb(0x0e, 0x0e, 0x10),
            bar: rgb(0x16, 0x15, 0x18),
            panel: rgb(0x11, 0x10, 0x13),
            panel_border: rgb(0x2f, 0x2b, 0x33),
            btn: rgb(0x1c, 0x1b, 0x1f),
            btn_border: rgb(0x38, 0x35, 0x3d),
            btn_active: rgb(0x2a, 0x16, 0x22),
            btn_active_border: rgb(0xff, 0x3f, 0x8f),
            text: rgb(0xf6, 0xf4, 0xf6),
            label: rgb(0xd0, 0xcb, 0xd2),
            dim: rgb(0x95, 0x8f, 0x99),
            accent: rgb(0xff, 0x3f, 0x8f),
            reading: rgb(0xfa, 0xf8, 0xfa),
            ok: rgb(0x58, 0xd8, 0x9a),
            danger: rgb(0xff, 0x5c, 0x66),
            warn: rgb(0xe0, 0xb4, 0x54),
            unit: rgb(0xd6, 0xcc, 0xd4),
            radius: 8,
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
            text: rgb(0xff, 0xf6, 0xff),
            label: rgb(0xe9, 0xd6, 0xf8),
            dim: rgb(0xb2, 0x90, 0xcc),
            accent: rgb(0xff, 0xe8, 0x5e),
            reading: rgb(0xb8, 0xff, 0x4a),
            ok: rgb(0x72, 0xff, 0xc8),
            danger: rgb(0xff, 0x66, 0x98),
            warn: rgb(0xff, 0xe8, 0x5e),
            unit: rgb(0xf2, 0xd8, 0xf6),
            radius: 12,
        }
    }

    pub fn pink_glam() -> Self {
        // Light pink/white glamorous style.
        Self {
            id: ThemeId::PinkGlam,
            bg: rgb(0xff, 0xf4, 0xf9),
            bar: rgb(0xff, 0xe8, 0xf1),
            panel: rgb(0xff, 0xfb, 0xfd),
            panel_border: rgb(0xf1, 0xbf, 0xd6),
            btn: rgb(0xff, 0xee, 0xf6),
            btn_border: rgb(0xf2, 0xb0, 0xd0),
            btn_active: rgb(0xff, 0xdc, 0xec),
            btn_active_border: rgb(0xff, 0x34, 0x98),
            text: rgb(0x2e, 0x16, 0x22),
            label: rgb(0x64, 0x32, 0x4a),
            dim: rgb(0x9f, 0x66, 0x82),
            accent: rgb(0xff, 0x34, 0x98),
            reading: rgb(0x24, 0x12, 0x1c),
            ok: rgb(0x1a, 0xa4, 0x64),
            danger: rgb(0xdc, 0x24, 0x44),
            warn: rgb(0xd2, 0x94, 0x24),
            unit: rgb(0x5c, 0x2a, 0x42),
            radius: 12,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::oos()
    }
}
