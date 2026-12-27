// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Compiles the Slint UI (ui/*.slint) into Rust. With the elements' debug info, so the scripts' `press` can find a
//! control by its label. Also names the commit the binary was built from (`OPENDM858_GIT`), which the About screen
//! shows: a screenshot then identifies the exact build on GitHub.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_debug_info(true);
    slint_build::compile_with_config("ui/main.slint", config).expect("the Slint UI compiles");
    println!("cargo:rustc-env=OPENDM858_GIT={}", git_id());
    println!("cargo:rustc-env=OPENDM858_BUILT={}", commit_time());
    // the commit changes whenever HEAD or the branch it points at does
    if let Ok(head) = std::fs::read_to_string("../../../.git/HEAD") {
        println!("cargo:rerun-if-changed=../../../.git/HEAD");
        if let Some(r) = head.trim().strip_prefix("ref: ") {
            println!("cargo:rerun-if-changed=../../../.git/{r}");
        }
    }
}

/// When the commit this was built from was made, in seconds since 1970; 0 outside a git checkout. A clock that has a
/// time never reads earlier: the meter says "the clock is not set" when it does.
fn commit_time() -> u64 {
    std::process::Command::new("git")
        .args(["log", "-1", "--format=%ct"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

/// The short commit id of the tree this was built from, `-dirty` when it was not clean; `unknown` outside a git
/// checkout (a source tarball).
fn git_id() -> String {
    let id = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let Some(id) = id else { return "unknown".to_string() };
    let dirty =
        std::process::Command::new("git").args(["diff", "--quiet"]).status().map(|s| !s.success()).unwrap_or(false);
    if dirty {
        format!("{id}-dirty")
    } else {
        id
    }
}
