// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Compiles the Slint UI (ui/*.slint) into Rust. With the elements' debug info, so the scripts' `press` can find a
//! control by its label.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_debug_info(true);
    slint_build::compile_with_config("ui/main.slint", config).expect("the Slint UI compiles");
}
