// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The OOS software renderer, without a toolkit and without a GPU.
//!
//! `gfx` draws into an XRGB8888 canvas (rectangles, anti-aliased lines and text), `font` loads the Roboto atlas that
//! `tools/mkfont.py` generates, and `png` writes a canvas as a PNG for screenshots and the web remote. The scope UI
//! (`oos-ui`) and the meter UI (`opendm858`) share this crate so that both look and behave the same.

pub mod font;
pub mod gfx;
pub mod png;

pub use font::{Font, Fonts};
pub use gfx::{rgb, Canvas, Rect, Rgb};
