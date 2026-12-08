// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The faces the value can be drawn in: the bundled DSEG7 Classic (ui/fonts, imported by the .slint files), and the
//! TrueType or OpenType files a user puts in the fonts folder, registered with Slint when the UI starts. A face is
//! known by its family name, which the readout's `font-family` takes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slint::fontique_012::fontique;

use crate::app::DEFAULT_VALUE_FACE;

/// Where the meter looks for a user's faces.
pub const FONTS_DIR: &str = "/data/opendm858/fonts";

/// The folder to load faces from: `OPEN_DM_FONTS_DIR` if set; else the meter's folder, but not for a script or a
/// shot (`scripted`), which draw the same on every machine.
pub fn dir(scripted: bool) -> Option<PathBuf> {
    match std::env::var_os("OPEN_DM_FONTS_DIR") {
        Some(d) if !d.is_empty() => Some(PathBuf::from(d)),
        _ if scripted => None,
        _ => Some(PathBuf::from(FONTS_DIR)),
    }
}

/// Registers the `.ttf` and `.otf` files of `dir` (by name order) with Slint; returns the faces there are, the
/// bundled one first, each family once. A file that is no font is skipped with a note.
pub fn register(dir: Option<&Path>) -> Vec<String> {
    let mut faces = vec![DEFAULT_VALUE_FACE.to_string()];
    let Some(dir) = dir else { return faces };
    let Ok(entries) = std::fs::read_dir(dir) else { return faces };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("otf"))
        })
        .collect();
    files.sort();
    let mut collection = slint::fontique_012::shared_collection();
    for path in files {
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("opendm858: {}: {e}", path.display());
                continue;
            }
        };
        let found = collection.register_fonts(fontique::Blob::new(Arc::new(data)), None);
        if found.is_empty() {
            eprintln!("opendm858: {}: not a font", path.display());
        }
        for (family, _) in found {
            if let Some(name) = collection.family_name(family) {
                if !faces.iter().any(|f| f.eq_ignore_ascii_case(name)) {
                    faces.push(name.to_string());
                }
            }
        }
    }
    faces
}
