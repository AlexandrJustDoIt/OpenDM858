// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Files the meter keeps - its settings, the user's calibration, the crystal's timing, the loaders' copies - written
//! whole or not at all: to a new file beside the old one, flushed to the disk, then renamed over it, and the folder
//! flushed too. A power cut or a crash in the middle leaves the old file, never half of the new one.

use std::io::Write;
use std::path::Path;

/// Writes `data` to `path` whole (the folder made where it is missing).
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let tmp = dir.join(name);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data).and_then(|()| f.sync_all())?;
    std::fs::rename(&tmp, path)?;
    // (the rename is the folder's change: flushed, it survives a power cut; a folder that cannot be opened to flush
    // it - not every filesystem lets one - is left to the kernel)
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_replaced_whole_and_no_new_file_is_left() {
        let dir = std::env::temp_dir().join(format!("opendm858-fsio-{}", std::process::id()));
        let path = dir.join("sub").join("state.txt");
        write_atomic(&path, b"first\n").unwrap();
        write_atomic(&path, b"second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second\n");
        let left: Vec<_> =
            std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["state.txt"], "only the file, no .new beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
