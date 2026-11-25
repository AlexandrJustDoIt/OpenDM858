// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The software renderer, without a toolkit and without a GPU.
//!
//! `gfx` draws into an XRGB8888 canvas (rectangles, anti-aliased lines and text), `font` loads the Roboto atlas that
//! `tools/mkfont.py` generates, and `png` writes a canvas as a PNG for screenshots and the web remote. The meter UI
//! (`opendm858`) draws with it.

pub mod font;
pub mod gfx;
pub mod png;

pub use font::{Font, Fonts};
pub use gfx::{rgb, Canvas, Rect, Rgb};
