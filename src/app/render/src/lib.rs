// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pixels for the meter (`opendm858`): `gfx` holds a plain XRGB8888 canvas, and `png` writes one as a PNG for the
//! screenshots. The screen itself is drawn by Slint (src/app/meter/ui).

#![forbid(unsafe_code)]

pub mod gfx;
pub mod png;

pub use gfx::{rgb, Canvas, Rect, Rgb};
