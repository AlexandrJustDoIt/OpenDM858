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
    Classic,
    Amber,
    Cyan,
    HighContrast,
    Phosphor,
    Paper,
    HmiGrey,
    Blueprint,
    Graphite,
    TrueBlack,
    Teal,
    Night,
}

impl ThemeId {
    pub const ALL: [Self; 15] = [
        Self::Dark,
        Self::CandyClub,
        Self::Light,
        Self::Classic,
        Self::Amber,
        Self::Cyan,
        Self::HighContrast,
        Self::Phosphor,
        Self::Paper,
        Self::HmiGrey,
        Self::Blueprint,
        Self::Graphite,
        Self::TrueBlack,
        Self::Teal,
        Self::Night,
    ];

    /// Its name in the theme list.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::CandyClub => "Candy Club",
            Self::Light => "Light",
            Self::Classic => "Classic",
            Self::Amber => "Amber",
            Self::Cyan => "Cyan",
            Self::HighContrast => "High contrast",
            Self::Phosphor => "Phosphor",
            Self::Paper => "Paper",
            Self::HmiGrey => "HMI grey",
            Self::Blueprint => "Blueprint",
            Self::Graphite => "Graphite",
            Self::TrueBlack => "True black",
            Self::Teal => "Teal",
            Self::Night => "Night",
        }
    }

    /// The word the settings file and the scripts use.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::CandyClub => "candy_club",
            Self::Light => "light",
            Self::Classic => "classic",
            Self::Amber => "amber",
            Self::Cyan => "cyan",
            Self::HighContrast => "high_contrast",
            Self::Phosphor => "phosphor",
            Self::Paper => "paper",
            Self::HmiGrey => "hmi_grey",
            Self::Blueprint => "blueprint",
            Self::Graphite => "graphite",
            Self::TrueBlack => "true_black",
            Self::Teal => "teal",
            Self::Night => "night",
        }
    }

    /// A theme by its key, its name, or another word it goes by.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        let also: &[(&str, Self)] = &[
            ("candy club", Self::CandyClub),
            ("candyclub", Self::CandyClub),
            ("candy", Self::CandyClub),
            ("lite", Self::Light),
            ("day", Self::Light),
            ("today_dark", Self::Classic),
            ("high contrast", Self::HighContrast),
            ("hc", Self::HighContrast),
            ("hmi grey", Self::HmiGrey),
            ("hmi", Self::HmiGrey),
            ("true black", Self::TrueBlack),
            ("oled", Self::TrueBlack),
            ("fresh", Self::Teal),
            ("red", Self::Night),
            ("night (red)", Self::Night),
        ];
        Self::ALL
            .into_iter()
            .find(|id| id.key() == s || id.name().eq_ignore_ascii_case(&s))
            .or_else(|| also.iter().find(|(word, _)| *word == s).map(|&(_, id)| id))
    }

    pub fn theme(self) -> Theme {
        Theme::of(self, &self.palette())
    }

    /// The theme's colours as its palette gives them: the design's (design/demo/palettes.js; a test holds the two
    /// together).
    const fn palette(self) -> Palette {
        match self {
            // Neutral dark surfaces, a yellow reading, one blue for what is on.
            Self::Dark => Palette {
                bg: 0x0a0a0b,
                bar: 0x141416,
                panel: 0x121214,
                line: 0x2e2e32,
                btn: 0x1d1d21,
                bl: 0x63636a,
                on: 0x1565c0,
                onl: 0x1565c0,
                onfg: 0xffffff,
                act: 0x262a33,
                actl: 0xe8e8ea,
                text: 0xf2f2f2,
                label: 0xc4c4c8,
                dim: 0xa2a2a8,
                value: 0xf2f020,
                acc: 0xf2f2f2,
                plot: 0xf2f020,
                fill: 0x3fb4f0,
                unlit: 0x2c2c32,
                ok: 0x3fb950,
                warn: 0xe3b341,
                danger: 0xff5a52,
                pass: 0x4ade80,
                fail: 0xff5a52,
                limit: 0xadfec2,
                value_fg: 0x40ff40,
            },
            // Vibrant purple with neon accents.
            Self::CandyClub => Palette {
                bg: 0x140826,
                bar: 0x1f0c36,
                panel: 0x18092d,
                line: 0x4e1c6c,
                btn: 0x271240,
                bl: 0x8a4cb0,
                on: 0xff5fe3,
                onl: 0xff5fe3,
                onfg: 0x140826,
                act: 0x38124a,
                actl: 0xff5fe3,
                text: 0xfff6ff,
                label: 0xe9d6f8,
                dim: 0xc4a6dc,
                value: 0xb8ff4a,
                acc: 0xffe85e,
                plot: 0xffe85e,
                fill: 0x66d9ef,
                unlit: 0x3a1a56,
                ok: 0x72ffc8,
                warn: 0xffe85e,
                danger: 0xff6698,
                pass: 0x7ee787,
                fail: 0xff6698,
                limit: 0x6aff7c,
                value_fg: 0x40ff40,
            },
            // Dark's counterpart by day: paper-white cards on a grey ground, ink text, one blue.
            Self::Light => Palette {
                bg: 0xeef0f3,
                bar: 0xe3e6ea,
                panel: 0xffffff,
                line: 0xc3c9d1,
                btn: 0xeef0f4,
                bl: 0x79828f,
                on: 0x1f5fd6,
                onl: 0x1f5fd6,
                onfg: 0xffffff,
                act: 0xdbe6fb,
                actl: 0x1f5fd6,
                text: 0x14181e,
                label: 0x3e4652,
                dim: 0x5b6573,
                value: 0x14181e,
                acc: 0x1f5fd6,
                plot: 0x1f5fd6,
                fill: 0x1f5fd6,
                unlit: 0xd5dae1,
                ok: 0x157a37,
                warn: 0x8a5a00,
                danger: 0xb3261e,
                pass: 0x157a37,
                fail: 0x7f1d1d,
                limit: 0x024b1d,
                value_fg: 0x14181e,
            },
            // Flat near-black surfaces with white outlines on what is on, and an azure blue - as deep as its near-white
            // text needs to read on it.
            Self::Classic => Palette {
                bg: 0x0a0a0b,
                bar: 0x151516,
                panel: 0x121213,
                line: 0x2c2c2e,
                btn: 0x1e1e20,
                bl: 0x343437,
                on: 0x0073b5,
                onl: 0xf2f2f2,
                onfg: 0xf2f2f2,
                act: 0x242428,
                actl: 0xf4f4f4,
                text: 0xf2f2f2,
                label: 0xc8c8c8,
                dim: 0x909092,
                value: 0xf2f020,
                acc: 0xf4f4f4,
                plot: 0xf2f020,
                fill: 0x35b0ee,
                unlit: 0x343437,
                ok: 0x3fb950,
                warn: 0xe3b341,
                danger: 0xf85149,
                pass: 0x56d364,
                fail: 0xf85149,
                limit: 0xbeffc1,
                value_fg: 0x40ff40,
            },
            // A warm dark ground and one amber for the reading, the trace and what is on.
            Self::Amber => Palette {
                bg: 0x0b0906,
                bar: 0x15120d,
                panel: 0x13100b,
                line: 0x2f281d,
                btn: 0x1d1913,
                bl: 0x706148,
                on: 0xffb000,
                onl: 0xffb000,
                onfg: 0x1a1205,
                act: 0x2a2318,
                actl: 0xffb000,
                text: 0xf3ead9,
                label: 0xcbbfa8,
                dim: 0xa8987c,
                value: 0xffb000,
                acc: 0xffb000,
                plot: 0xffb000,
                fill: 0xffb000,
                unlit: 0x3a3122,
                ok: 0x8fd16a,
                warn: 0xffd25a,
                danger: 0xff6b4a,
                pass: 0x7ee787,
                fail: 0xff6b4a,
                limit: 0xbeffc1,
                value_fg: 0xffb000,
            },
            // Neutral greys with a white reading and one cyan accent.
            Self::Cyan => Palette {
                bg: 0x0c0d0f,
                bar: 0x15171a,
                panel: 0x121417,
                line: 0x2a2e34,
                btn: 0x1b1e22,
                bl: 0x5e6671,
                on: 0x2bc4e0,
                onl: 0x2bc4e0,
                onfg: 0x04151a,
                act: 0x1f2a30,
                actl: 0x2bc4e0,
                text: 0xeef1f4,
                label: 0xc3c9d1,
                dim: 0x98a1ad,
                value: 0xffffff,
                acc: 0x2bc4e0,
                plot: 0x2bc4e0,
                fill: 0x2bc4e0,
                unlit: 0x2a2e34,
                ok: 0x4cc38a,
                warn: 0xf2b84b,
                danger: 0xff5f57,
                pass: 0x4ade80,
                fail: 0xff5f57,
                limit: 0xadfec2,
                value_fg: 0x2bc4e0,
            },
            // White on black with colours that tell apart for colour-blind eyes.
            Self::HighContrast => Palette {
                bg: 0x000000,
                bar: 0x0a0a0a,
                panel: 0x000000,
                line: 0x8c8c8c,
                btn: 0x000000,
                bl: 0xbfbfbf,
                on: 0xffffff,
                onl: 0xffffff,
                onfg: 0x000000,
                act: 0x1a1a1a,
                actl: 0xffffff,
                text: 0xffffff,
                label: 0xe6e6e6,
                dim: 0xd0d0d0,
                value: 0xffffff,
                acc: 0x56b4e9,
                plot: 0x56b4e9,
                fill: 0x56b4e9,
                unlit: 0x3a3a3a,
                ok: 0x2ec4a0,
                warn: 0xe69f00,
                danger: 0xff7a33,
                pass: 0x7ee787,
                fail: 0xff7a33,
                limit: 0xbeffc1,
                value_fg: 0x56b4e9,
            },
            // A green phosphor tube: every tone a green.
            Self::Phosphor => Palette {
                bg: 0x020604,
                bar: 0x06100a,
                panel: 0x040b07,
                line: 0x134023,
                btn: 0x07150c,
                bl: 0x2a8a4c,
                on: 0x39ff7a,
                onl: 0x39ff7a,
                onfg: 0x021007,
                act: 0x0b2414,
                actl: 0x39ff7a,
                text: 0xb9ffd0,
                label: 0x7fdc9e,
                dim: 0x64ba83,
                value: 0x39ff7a,
                acc: 0x39ff7a,
                plot: 0x39ff7a,
                fill: 0x39ff7a,
                unlit: 0x0f3a1f,
                ok: 0x39ff7a,
                warn: 0xe8ff5a,
                danger: 0xff5a5a,
                pass: 0xa7f3d0,
                fail: 0xff5a5a,
                limit: 0x62bd96,
                value_fg: 0x39ff7a,
            },
            // Warm paper with black ink and one red for the trace.
            Self::Paper => Palette {
                bg: 0xece8df,
                bar: 0xe2ddd1,
                panel: 0xf7f4ec,
                line: 0xc9c2b2,
                btn: 0xefebe1,
                bl: 0x847b6a,
                on: 0x1a1a1a,
                onl: 0x1a1a1a,
                onfg: 0xf7f4ec,
                act: 0xe4ddcc,
                actl: 0x1a1a1a,
                text: 0x1a1a1a,
                label: 0x4a4639,
                dim: 0x655f50,
                value: 0x141414,
                acc: 0xb03222,
                plot: 0xb03222,
                fill: 0x1a1a1a,
                unlit: 0xd8d1c0,
                ok: 0x2e7d32,
                warn: 0x8a5f00,
                danger: 0xb03222,
                pass: 0x1e6b52,
                fail: 0xb03222,
                limit: 0x017254,
                value_fg: 0x1a1a1a,
            },
            // A control room's grey: quiet until something is wrong; PASS is blue, apart from its grey bar.
            Self::HmiGrey => Palette {
                bg: 0xcfd2d6,
                bar: 0xc3c7cc,
                panel: 0xdfe1e4,
                line: 0xa7adb5,
                btn: 0xd4d7db,
                bl: 0x666d78,
                on: 0x2f3640,
                onl: 0x2f3640,
                onfg: 0xffffff,
                act: 0xc8ccd2,
                actl: 0x2f3640,
                text: 0x15191e,
                label: 0x353b44,
                dim: 0x4a525d,
                value: 0x0d1014,
                acc: 0x1f5fbf,
                plot: 0x2f3640,
                fill: 0x4a525d,
                unlit: 0xb9bec5,
                ok: 0x2f3640,
                warn: 0x8a5a00,
                danger: 0xb81c1c,
                pass: 0x1d4ed8,
                fail: 0xb81c1c,
                limit: 0x010292,
                value_fg: 0x15191e,
            },
            // White lines on drafting blue.
            Self::Blueprint => Palette {
                bg: 0x0b2547,
                bar: 0x0e2c55,
                panel: 0x0f3061,
                line: 0x3d6aa8,
                btn: 0x123a72,
                bl: 0x7aa5de,
                on: 0xffffff,
                onl: 0xffffff,
                onfg: 0x0b2547,
                act: 0x17457f,
                actl: 0xffffff,
                text: 0xffffff,
                label: 0xcfe0f7,
                dim: 0xa9c4ea,
                value: 0xffffff,
                acc: 0x7fd3ff,
                plot: 0x7fd3ff,
                fill: 0x7fd3ff,
                unlit: 0x1d4a86,
                ok: 0x7ff0b4,
                warn: 0xffd36b,
                danger: 0xff8a7a,
                pass: 0x7ff0b4,
                fail: 0xff8a7a,
                limit: 0x1bfea5,
                value_fg: 0x7fd3ff,
            },
            // Graphite greys with one orange (a menu row's value in the text colour: the orange is short of it there).
            Self::Graphite => Palette {
                bg: 0x161718,
                bar: 0x1d1f21,
                panel: 0x1a1c1e,
                line: 0x34383c,
                btn: 0x232629,
                bl: 0x646b71,
                on: 0xff7a1a,
                onl: 0xff7a1a,
                onfg: 0x1a0d02,
                act: 0x2b2e31,
                actl: 0xff7a1a,
                text: 0xeceef0,
                label: 0xc2c7cc,
                dim: 0x9aa1a8,
                value: 0xeceef0,
                acc: 0xff7a1a,
                plot: 0xff7a1a,
                fill: 0xff7a1a,
                unlit: 0x34383c,
                ok: 0x6fcf73,
                warn: 0xffc24a,
                danger: 0xff5c5c,
                pass: 0x00d68f,
                fail: 0xe11d48,
                limit: 0xa7fed1,
                value_fg: 0xeceef0,
            },
            // A black ground with one teal. Its cards the ground 6 % of the way to the text: a step further and its
            // quiet text no longer reads on them.
            Self::TrueBlack => Palette {
                bg: 0x000000,
                bar: 0x050707,
                panel: 0x3e4544,
                line: 0x1d2b2b,
                btn: 0x0a1212,
                bl: 0x3a6e6a,
                on: 0x2de2c6,
                onl: 0x2de2c6,
                onfg: 0x002a24,
                act: 0x0d1f1d,
                actl: 0x2de2c6,
                text: 0xe8fffb,
                label: 0xa8d8d2,
                dim: 0x86beb7,
                value: 0x2de2c6,
                acc: 0x2de2c6,
                plot: 0x2de2c6,
                fill: 0x2de2c6,
                unlit: 0x133b37,
                ok: 0x2de2c6,
                warn: 0xffd166,
                danger: 0xff6b6b,
                pass: 0xa3e635,
                fail: 0xff6b6b,
                limit: 0xaffe06,
                value_fg: 0x2de2c6,
            },
            // Cool graphite with one teal and a near-white reading.
            Self::Teal => Palette {
                bg: 0x121416,
                bar: 0x181b1e,
                panel: 0x16191c,
                line: 0x2c3237,
                btn: 0x1d2125,
                bl: 0x5f6972,
                on: 0x2dd4bf,
                onl: 0x2dd4bf,
                onfg: 0x04201c,
                act: 0x1f2a2a,
                actl: 0x2dd4bf,
                text: 0xeef2f4,
                label: 0xc3cbd2,
                dim: 0x9aa4ad,
                value: 0xf4f7f9,
                acc: 0x2dd4bf,
                plot: 0x2dd4bf,
                fill: 0x2dd4bf,
                unlit: 0x2c3237,
                ok: 0x5dd39e,
                warn: 0xf5b94a,
                danger: 0xff6b61,
                pass: 0xa3e635,
                fail: 0xff6b61,
                limit: 0xd6ffa7,
                value_fg: 0x2dd4bf,
            },
            // For a dark room: reds and oranges on black, nothing green or blue. FAIL and an overload are the one pale
            // colour, so they stand out; PASS is orange, the bar's fill a deep red.
            Self::Night => Palette {
                bg: 0x000000,
                bar: 0x070101,
                panel: 0x120303,
                line: 0x3a0d0a,
                btn: 0x1a0504,
                bl: 0x6a1d16,
                on: 0xa8190f,
                onl: 0xff4a3a,
                onfg: 0xffd6cc,
                act: 0x2a0706,
                actl: 0xff5a48,
                text: 0xff9686,
                label: 0xff7a68,
                dim: 0xf0533f,
                value: 0xff3d2e,
                acc: 0xff5a48,
                plot: 0xff3d2e,
                fill: 0xb3261b,
                unlit: 0x2a0907,
                ok: 0xff8a3d,
                warn: 0xffad5c,
                danger: 0xffd9cf,
                pass: 0xff9a4a,
                fail: 0xffd9cf,
                limit: 0xffc0a8,
                value_fg: 0xff3d2e,
            },
        }
    }
}

/// A palette: its colours by what they are for, under the names the design's sheet has them by.
struct Palette {
    /// the ground, the bars on it, a card, a line on a card
    bg: Rgb,
    bar: Rgb,
    panel: Rgb,
    line: Rgb,
    /// a button and its outline; one that is on, its outline and its text; the current choice and its outline
    btn: Rgb,
    bl: Rgb,
    on: Rgb,
    onl: Rgb,
    onfg: Rgb,
    act: Rgb,
    actl: Rgb,
    /// text in three strengths
    text: Rgb,
    label: Rgb,
    dim: Rgb,
    /// the reading, the accent, the trend's trace, the bar graph's fill and its unlit track
    value: Rgb,
    acc: Rgb,
    plot: Rgb,
    fill: Rgb,
    unlit: Rgb,
    ok: Rgb,
    warn: Rgb,
    danger: Rgb,
    /// the limit test: PASS, FAIL and the limit lines, picked to tell apart from one another and from the bar's fill
    /// for every viewer
    pass: Rgb,
    fail: Rgb,
    limit: Rgb,
    /// a setting's value in a menu row
    value_fg: Rgb,
}

/// Color palette and basic visual parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: ThemeId,
    /// The screen's ground, the rail's and the keys'.
    pub bg: Rgb,
    pub bar: Rgb,
    /// The cards on the ground (the reading's, the tabbed section's panel) and the panels of menus and pages.
    pub panel: Rgb,
    pub panel_border: Rgb,
    /// A button's fill and its outline: the fill a step toward the text, the outline quiet, so the fill carries the
    /// shape.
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
    /// theme's ink on paper (green does not read on white).
    pub value_fg: Rgb,
    pub plot: Rgb,
    pub bar_fill: Rgb,
    /// The bar graph's unlit track.
    pub unlit: Rgb,
    pub ok: Rgb,
    pub danger: Rgb,
    pub warn: Rgb,
    /// The limit test: PASS and FAIL as filled buttons, and the limit lines on the bar graph and the charts.
    pub pass: Rgb,
    pub fail: Rgb,
    pub limit: Rgb,
    pub radius: i32,
}

/// `pct` percent of `a` with the rest of `b`, a channel at a time (as CSS mixes in sRGB).
const fn mix(a: Rgb, b: Rgb, pct: u32) -> Rgb {
    const fn ch(a: Rgb, b: Rgb, shift: u32, pct: u32) -> u32 {
        (((a >> shift) & 0xff) * pct + ((b >> shift) & 0xff) * (100 - pct) + 50) / 100
    }
    (ch(a, b, 16, pct) << 16) | (ch(a, b, 8, pct) << 8) | ch(a, b, 0, pct)
}

/// A theme's buttons from its palette: the fill 12 % toward the text, the outline 38 % toward the ground.
const fn button(fill: Rgb, outline: Rgb, text: Rgb, bg: Rgb) -> (Rgb, Rgb) {
    (mix(fill, text, 88), mix(outline, bg, 62))
}

impl Theme {
    pub fn dark() -> Self {
        ThemeId::Dark.theme()
    }

    /// A theme from its palette: the buttons a step quieter than the palette's (`button`), and a card in the
    /// palette's panel colour - or, where that is the ground itself (the palettes on true black), the ground 8 %
    /// of the way to the text, so a card still stands on it.
    fn of(id: ThemeId, p: &Palette) -> Self {
        let (btn, btn_border) = button(p.btn, p.bl, p.text, p.bg);
        Self {
            id,
            bg: p.bg,
            bar: p.bar,
            panel: if p.panel == p.bg { blend(p.bg, p.text, 0.08) } else { p.panel },
            panel_border: p.line,
            btn,
            btn_border,
            btn_active: p.act,
            btn_active_border: p.actl,
            btn_on: p.on,
            btn_on_fg: p.onfg,
            btn_on_border: p.onl,
            text: p.text,
            label: p.label,
            dim: p.dim,
            accent: p.acc,
            reading: p.value,
            value: p.value,
            value_fg: p.value_fg,
            plot: p.plot,
            bar_fill: p.fill,
            unlit: p.unlit,
            ok: p.ok,
            danger: p.danger,
            warn: p.warn,
            pass: p.pass,
            fail: p.fail,
            limit: p.limit,
            radius: 6,
        }
    }

    /// HOLD's colour: the warning colour 40 % of the way to the danger colour in linear light, an orange where the
    /// warning is amber.
    pub fn hold(&self) -> Rgb {
        blend(self.warn, self.danger, 0.4)
    }

    /// The text on a PASS or FAIL button: black or white, whichever stands out more on `fill`.
    pub fn on_fill(fill: Rgb) -> Rgb {
        let lin = linear;
        let l = 0.2126 * lin((fill >> 16) & 0xff) + 0.7152 * lin((fill >> 8) & 0xff) + 0.0722 * lin(fill & 0xff);
        // WCAG contrast against black is (l + 0.05) / 0.05, against white 1.05 / (l + 0.05)
        if (l + 0.05) / 0.05 >= 1.05 / (l + 0.05) {
            rgb(0, 0, 0)
        } else {
            rgb(0xff, 0xff, 0xff)
        }
    }
}

/// An sRGB channel (0 to 255) in linear light.
fn linear(c: u32) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `a` a share `t` of the way to `b`, in linear light.
fn blend(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let ch = |shift: u32| {
        let l = (1.0 - t) * linear((a >> shift) & 0xff) + t * linear((b >> shift) & 0xff);
        let c = if l <= 0.003_130_8 { 12.92 * l } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
        (c * 255.0).round().clamp(0.0, 255.0) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast of two colours as WCAG has it: 1 for none, 21 for black on white.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let l =
            |c: Rgb| 0.2126 * linear((c >> 16) & 0xff) + 0.7152 * linear((c >> 8) & 0xff) + 0.0722 * linear(c & 0xff);
        let (hi, lo) = (l(a).max(l(b)), l(a).min(l(b)));
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn the_derived_colours() {
        let d = Theme::dark();
        // the button's fill 12 % toward the text, its outline 38 % toward the ground
        assert_eq!((d.btn, d.btn_border), (0x37373a, 0x414146));
        assert_eq!(d.hold(), 0xef9748, "amber toward red is an orange");
        // black on the dark theme's green PASS, white on the light theme's
        assert_eq!((Theme::on_fill(d.pass), Theme::on_fill(ThemeId::Light.theme().pass)), (0x000000, 0xffffff));
        // a card on true black is a step toward the text, not the ground itself
        let hc = ThemeId::HighContrast.theme();
        assert_eq!((hc.bg, hc.panel), (0x000000, 0x505050));
    }

    #[test]
    fn every_theme_is_found_by_its_key_and_its_name() {
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::parse(id.key()), Some(id), "{}", id.key());
            assert_eq!(ThemeId::parse(id.name()), Some(id), "{}", id.name());
            assert_eq!(id.theme().id, id);
        }
        assert_eq!(ThemeId::parse(" Candy "), Some(ThemeId::CandyClub));
        assert_eq!(ThemeId::parse("oled"), Some(ThemeId::TrueBlack));
        assert_eq!(ThemeId::parse("sepia"), None);
        let mut keys: Vec<&str> = ThemeId::ALL.iter().map(|id| id.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ThemeId::ALL.len(), "no two themes share a key");
    }

    #[test]
    fn the_themes_are_the_designs_palettes() {
        // design/demo/palettes.js: a palette a line, `key: { name: '...', role: '#rrggbb', ... }`
        let sheet = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../design/demo/palettes.js"));
        let mut seen = Vec::new();
        for line in sheet.lines().filter(|l| l.starts_with("  ") && l.contains(": { name: '")) {
            let (key, rest) = line.trim().split_once(": {").unwrap();
            let id = ThemeId::parse(key).unwrap_or_else(|| panic!("the design's palette {key} is no theme"));
            assert_eq!(id.key(), key, "its key");
            let field = |name: &str| {
                let from =
                    rest.find(&format!(" {name}: '")).unwrap_or_else(|| panic!("{key}: no {name}")) + name.len() + 4;
                &rest[from..from + rest[from..].find('\'').unwrap()]
            };
            assert_eq!(field("name"), id.name(), "{key}: its name");
            let p = id.palette();
            let hex = |name: &str| Rgb::from_str_radix(field(name).trim_start_matches('#'), 16).unwrap();
            for (name, ours) in [
                ("bg", p.bg),
                ("bar", p.bar),
                ("panel", p.panel),
                ("line", p.line),
                ("btn", p.btn),
                ("bl", p.bl),
                ("on", p.on),
                ("onl", p.onl),
                ("onfg", p.onfg),
                ("act", p.act),
                ("actl", p.actl),
                ("text", p.text),
                ("label", p.label),
                ("dim", p.dim),
                ("value", p.value),
                ("acc", p.acc),
                ("plot", p.plot),
                ("fill", p.fill),
                ("unlit", p.unlit),
                ("ok", p.ok),
                ("warn", p.warn),
                ("danger", p.danger),
                ("pass", p.pass),
                ("fail", p.fail),
                ("lim", p.limit),
            ] {
                assert_eq!(ours, hex(name), "{key}: {name} is {ours:06x} here and {} in the design", field(name));
            }
            seen.push(id);
        }
        assert_eq!(seen, ThemeId::ALL, "every theme, in the design's order");
    }

    #[test]
    fn every_theme_reads() {
        // what must be read at a glance stands out on what it stands on: 4.5:1 for the texts, 3:1 for the large
        // reading and for the shapes (a card on the ground only needs to be another colour)
        let mut short = Vec::new();
        for id in ThemeId::ALL {
            let t = id.theme();
            let name = id.name();
            assert_ne!(t.panel, t.bg, "{name}: a card on the ground");
            for (what, fg, bg, least) in [
                ("the text on a card", t.text, t.panel, 4.5),
                ("the labels on a card", t.label, t.panel, 4.5),
                ("the quiet text on a card", t.dim, t.panel, 4.5),
                ("the quiet text on the ground", t.dim, t.bg, 4.5),
                ("the reading", t.value, t.panel, 3.0),
                ("the trend's trace", t.plot, t.panel, 3.0),
                ("a button's text", t.text, t.btn, 4.5),
                ("the text of what is on", t.btn_on_fg, t.btn_on, 4.5),
                ("PASS's text", Theme::on_fill(t.pass), t.pass, 4.5),
                ("FAIL's text", Theme::on_fill(t.fail), t.fail, 4.5),
                ("the limit lines on a card", t.limit, t.panel, 4.5),
                ("the warning on a card", t.warn, t.panel, 3.0),
                ("an overload on a card", t.danger, t.panel, 3.0),
                ("a menu row's value", t.value_fg, t.btn, 4.5),
            ] {
                let c = contrast(fg, bg);
                if c < least {
                    short.push(format!("{name}: {what} is {c:.2}:1, under {least}:1 ({fg:06x} on {bg:06x})"));
                }
            }
        }
        assert!(short.is_empty(), "{}", short.join("\n"));
    }
}
