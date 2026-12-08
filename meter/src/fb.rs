// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The framebuffer: putting a frame on the panel.

use crate::screen;

/// Puts a canvas on a 24-bit framebuffer (stride = 3 bytes per pixel, bytes B G R, as the stock panel expects).
/// The disp2 fbdev has no fb_write, so the frame reaches the panel through an mmap of the framebuffer.
pub(super) fn present(path: &str, cv: &opendm858_render::Canvas) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let frame = (screen::W * screen::H * 3) as usize;
    let size = frame * 2; // double-buffered fb: write both so the pan always shows the meter
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            f.as_raw_fd(),
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    let dst = unsafe { std::slice::from_raw_parts_mut(ptr as *mut u8, size) };
    for (i, p) in cv.px.iter().enumerate() {
        let o = i * 3;
        let r = (*p >> 16) as u8;
        let g = (*p >> 8) as u8;
        let b = *p as u8;
        dst[o] = r;
        dst[o + 1] = g;
        dst[o + 2] = b;
        let o2 = frame + o;
        dst[o2] = r;
        dst[o2 + 1] = g;
        dst[o2 + 2] = b;
    }
    unsafe { libc::munmap(ptr, size) };
    Ok(())
}

/// Four bands, red green blue white, for two seconds: shows the colour order of the panel.
pub(super) fn fb_test(path: &str) {
    let mut cv = opendm858_render::Canvas::new(screen::W, screen::H);
    let colors = [opendm858_render::rgb(255, 0, 0), opendm858_render::rgb(0, 255, 0), opendm858_render::rgb(0, 0, 255), opendm858_render::rgb(255, 255, 255)];
    for (i, c) in colors.iter().enumerate() {
        let w = screen::W / 4;
        cv.fill(opendm858_render::Rect::new(i as i32 * w, 0, w, screen::H), *c);
    }
    if let Err(e) = present(path, &cv) {
        eprintln!("opendm858: {path}: {e}");
        std::process::exit(2);
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
}
