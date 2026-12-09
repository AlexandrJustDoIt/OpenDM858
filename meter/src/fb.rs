// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The framebuffer: putting a frame on the panel.
//!
//! The panel's framebuffer is the display driver's fbdev emulation: 32 bits a pixel, XRGB8888 (in memory blue, green,
//! red, unused), rows as far apart as the driver says. The geometry is read from the driver, and anything else is
//! refused rather than drawn wrong.

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;

#[repr(C)]
#[derive(Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

/// `struct fb_var_screeninfo` (linux/fb.h).
#[repr(C)]
#[derive(Default)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    timing: [u32; 11],
    reserved: [u32; 4],
}

/// `struct fb_fix_screeninfo` (linux/fb.h).
#[repr(C)]
#[derive(Default)]
struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

/// Converts a row of the frame (three bytes a pixel: red, green, blue) to the framebuffer's (four: blue, green, red,
/// unused).
fn xrgb_row(src: &[u8], dst: &mut [u8]) {
    // one 32-bit store a pixel: the framebuffer is mapped write-combined, where byte stores are slow
    let (src, _) = src.as_chunks::<3>();
    let (dst, _) = dst.as_chunks_mut::<4>();
    for (s, d) in src.iter().zip(dst) {
        *d = u32::from_le_bytes([s[2], s[1], s[0], 0]).to_le_bytes();
    }
}

/// The panel's framebuffer, mapped once for the life of the program.
pub struct Framebuffer {
    ptr: *mut u8,
    size: usize,
    stride: usize,
    w: usize,
    h: usize,
}

impl Framebuffer {
    pub fn open(path: &str) -> std::io::Result<Self> {
        use std::os::unix::io::AsRawFd;
        let f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        let mut var = FbVarScreeninfo::default();
        let mut fix = FbFixScreeninfo::default();
        // SAFETY: both ioctls fill the struct they are given, which matches the kernel's layout.
        if unsafe { libc::ioctl(f.as_raw_fd(), FBIOGET_VSCREENINFO as _, &mut var) } < 0
            || unsafe { libc::ioctl(f.as_raw_fd(), FBIOGET_FSCREENINFO as _, &mut fix) } < 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let xrgb = var.bits_per_pixel == 32 && var.red.offset == 16 && var.green.offset == 8 && var.blue.offset == 0;
        if !xrgb {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!(
                    "{} bits a pixel, red at bit {}, green at {}, blue at {}: not XRGB8888",
                    var.bits_per_pixel, var.red.offset, var.green.offset, var.blue.offset
                ),
            ));
        }
        let stride = fix.line_length as usize;
        let size = fix.smem_len as usize;
        let ptr = unsafe {
            libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0)
        };
        if ptr == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        // the mapping stays valid after the file is closed
        let w = (var.xres as usize).min(stride / 4);
        let h = (var.yres as usize).min(size / stride.max(1));
        Ok(Self { ptr: ptr as *mut u8, size, stride, w, h })
    }

    /// Copies the rectangles `rects` of `src` (a whole frame, three bytes a pixel: red, green, blue) to the panel.
    pub fn write_rects(&mut self, src: &[u8], rects: &[opendm858_render::Rect]) {
        let dst = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.size) };
        let (fw, fh) = (crate::ui::layout::W, crate::ui::layout::H);
        let src_stride = fw as usize * 3;
        let w = self.w.min(fw as usize) as i32;
        let h = self.h.min(fh as usize) as i32;
        for r in rects {
            let (x0, x1) = (r.x.clamp(0, w) as usize, (r.x + r.w).clamp(0, w) as usize);
            for y in r.y.clamp(0, h)..(r.y + r.h).clamp(0, h) {
                let (s, d) = (y as usize * src_stride, y as usize * self.stride);
                xrgb_row(&src[s + x0 * 3..s + x1 * 3], &mut dst[d + x0 * 4..d + x1 * 4]);
            }
        }
    }

    /// Puts a whole canvas on the panel: its pixels are already 0x00RRGGBB, the framebuffer's XRGB8888.
    pub fn write_canvas(&mut self, cv: &opendm858_render::Canvas) {
        let dst = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.size) };
        let cw = cv.w as usize;
        let w = self.w.min(cw);
        for y in 0..self.h.min(cv.h as usize) {
            let row = &cv.px[y * cw..y * cw + w];
            let d = &mut dst[y * self.stride..y * self.stride + w * 4];
            let (d, _) = d.as_chunks_mut::<4>();
            for (p, out) in row.iter().zip(d) {
                *out = p.to_le_bytes();
            }
        }
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.ptr as *mut libc::c_void, self.size) };
    }
}

/// Puts a canvas on the framebuffer at `path`.
pub(super) fn present(path: &str, cv: &opendm858_render::Canvas) -> std::io::Result<()> {
    Framebuffer::open(path)?.write_canvas(cv);
    Ok(())
}

/// Four bands, red green blue white, for two seconds: shows the colour order of the panel.
pub(super) fn fb_test(path: &str) {
    let mut cv = opendm858_render::Canvas::new(crate::ui::layout::W, crate::ui::layout::H);
    let colors = [opendm858_render::rgb(255, 0, 0), opendm858_render::rgb(0, 255, 0), opendm858_render::rgb(0, 0, 255), opendm858_render::rgb(255, 255, 255)];
    for (i, c) in colors.iter().enumerate() {
        let w = crate::ui::layout::W / 4;
        cv.fill(opendm858_render::Rect::new(i as i32 * w, 0, w, crate::ui::layout::H), *c);
    }
    if let Err(e) = present(path, &cv) {
        eprintln!("opendm858: {path}: {e}");
        std::process::exit(2);
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_row_becomes_xrgb8888() {
        let src = [0x11, 0x22, 0x33, 0xff, 0x00, 0x80];
        let mut dst = [0xaa; 8];
        xrgb_row(&src, &mut dst);
        assert_eq!(dst, [0x33, 0x22, 0x11, 0x00, 0x80, 0x00, 0xff, 0x00]);
    }

    #[test]
    fn the_kernel_structs_have_the_kernels_sizes() {
        assert_eq!(std::mem::size_of::<FbVarScreeninfo>(), 160);
        // 68 bytes on 32-bit ARM, 80 with the 64-bit unsigned longs of the host
        let longs = std::mem::size_of::<libc::c_ulong>();
        assert_eq!(std::mem::size_of::<FbFixScreeninfo>(), if longs == 4 { 68 } else { 80 });
    }
}
