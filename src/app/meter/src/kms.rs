// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The display through KMS. The meter owns the panel as the DRM master and shows each frame with a page flip at the
//! panel's vblank, from two scanout buffers of its own: a frame is copied into the buffer not on screen, only where it
//! differs from what that buffer holds (what changed in this frame and in the one before), and then flipped in. No
//! tearing, and the console cannot draw over the meter. The buffers are XRGB8888 like the frame, so the copy is plain
//! rows of words. Raw ioctls, as the kernel's uapi headers (drm.h, drm_mode.h) define them.

use log::error;
use std::io;
use std::os::unix::io::AsRawFd;

use opendm858_render::{Canvas, Rect};

const fn drm_iowr(nr: u32, size: usize) -> libc::c_ulong {
    ((3 << 30) | ((size as u32) << 16) | (0x64 << 8) | nr) as libc::c_ulong
}
const fn drm_io(nr: u32) -> libc::c_ulong {
    ((0x64 << 8) | nr) as libc::c_ulong
}

const DRM_IOCTL_SET_MASTER: libc::c_ulong = drm_io(0x1e);
const DRM_IOCTL_MODE_GETRESOURCES: libc::c_ulong = drm_iowr(0xa0, std::mem::size_of::<CardRes>());
const DRM_IOCTL_MODE_SETCRTC: libc::c_ulong = drm_iowr(0xa2, std::mem::size_of::<ModeCrtc>());
const DRM_IOCTL_MODE_GETENCODER: libc::c_ulong = drm_iowr(0xa6, std::mem::size_of::<GetEncoder>());
const DRM_IOCTL_MODE_GETCONNECTOR: libc::c_ulong = drm_iowr(0xa7, std::mem::size_of::<GetConnector>());
const DRM_IOCTL_MODE_ADDFB: libc::c_ulong = drm_iowr(0xae, std::mem::size_of::<FbCmd>());
const DRM_IOCTL_MODE_PAGE_FLIP: libc::c_ulong = drm_iowr(0xb0, std::mem::size_of::<PageFlip>());
const DRM_IOCTL_MODE_CREATE_DUMB: libc::c_ulong = drm_iowr(0xb2, std::mem::size_of::<CreateDumb>());
const DRM_IOCTL_MODE_MAP_DUMB: libc::c_ulong = drm_iowr(0xb3, std::mem::size_of::<MapDumb>());

const DRM_MODE_PAGE_FLIP_EVENT: u32 = 0x01;
const DRM_EVENT_FLIP_COMPLETE: u32 = 0x02;
const DRM_MODE_CONNECTED: u32 = 1;

/// `struct drm_mode_card_res`
#[repr(C)]
#[derive(Default)]
struct CardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

/// `struct drm_mode_modeinfo`
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    type_: u32,
    name: [u8; 32],
}

/// `struct drm_mode_get_connector`
#[repr(C)]
#[derive(Default)]
struct GetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

/// `struct drm_mode_get_encoder`
#[repr(C)]
#[derive(Default)]
struct GetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

/// `struct drm_mode_create_dumb`
#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

/// `struct drm_mode_fb_cmd`
#[repr(C)]
#[derive(Default)]
struct FbCmd {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

/// `struct drm_mode_map_dumb`
#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

/// `struct drm_mode_crtc`
#[repr(C)]
#[derive(Default)]
struct ModeCrtc {
    set_connectors_ptr: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

/// `struct drm_mode_crtc_page_flip`
#[repr(C)]
#[derive(Default)]
struct PageFlip {
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    reserved: u32,
    user_data: u64,
}

fn ioctl<T>(fd: i32, req: libc::c_ulong, arg: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: each request number carries the size of the struct it is given, which matches the kernel's layout.
        if unsafe { libc::ioctl(fd, req as _, arg as *mut T) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if !matches!(e.raw_os_error(), Some(libc::EINTR) | Some(libc::EAGAIN)) {
            return Err(e);
        }
    }
}

/// Copies the rectangles `rects` of a frame (`src`, `w` words a row) into a buffer whose rows are `stride` words
/// apart, inside `w` x `h`.
fn copy_rects(src: &[u32], dst: &mut [u32], stride: usize, w: usize, h: usize, rects: &[Rect]) {
    for r in rects {
        let (x0, x1) = (r.x.clamp(0, w as i32) as usize, (r.x + r.w).clamp(0, w as i32) as usize);
        let (y0, y1) = (r.y.clamp(0, h as i32) as usize, (r.y + r.h).clamp(0, h as i32) as usize);
        for y in y0..y1 {
            dst[y * stride + x0..y * stride + x1].copy_from_slice(&src[y * w + x0..y * w + x1]);
        }
    }
}

/// The rectangles of `last` that no rectangle of `now` covers: the frame before mostly changed in the same places,
/// and what this frame's copy brings over need not be copied twice.
fn not_covered<'a>(last: &'a [Rect], now: &'a [Rect]) -> impl Iterator<Item = &'a Rect> + 'a {
    last.iter().filter(move |l| {
        !now.iter().any(|n| n.x <= l.x && n.y <= l.y && n.x + n.w >= l.x + l.w && n.y + n.h >= l.y + l.h)
    })
}

/// One scanout buffer: a dumb buffer, its framebuffer and its mapping.
struct Buffer {
    fb: u32,
    map: *mut u32,
    bytes: usize,
    stride: usize,
}

impl Buffer {
    fn new(fd: i32, w: u32, h: u32) -> io::Result<Self> {
        let mut cd = CreateDumb { width: w, height: h, bpp: 32, ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &mut cd)?;
        let mut fb =
            FbCmd { width: w, height: h, pitch: cd.pitch, bpp: 32, depth: 24, handle: cd.handle, ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_ADDFB, &mut fb)?;
        let mut md = MapDumb { handle: cd.handle, ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &mut md)?;
        let bytes = cd.size as usize;
        // SAFETY: the offset is the one the kernel gave for this buffer, and the length its size.
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                md.offset as libc::off_t,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fb: fb.fb_id, map: map as *mut u32, bytes, stride: cd.pitch as usize / 4 })
    }

    fn words(&mut self) -> &mut [u32] {
        // SAFETY: the mapping is `bytes` long and lives as long as the buffer.
        unsafe { std::slice::from_raw_parts_mut(self.map, self.bytes / 4) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: the mapping `new` made, unmapped once, here; no slice of it outlives the buffer (`words` borrows it)
        unsafe { libc::munmap(self.map as *mut libc::c_void, self.bytes) };
    }
}

/// The panel, as the DRM master. Closing it (on drop or exit) gives the panel back to the console.
pub struct Display {
    file: std::fs::File,
    crtc: u32,
    connector: u32,
    mode: ModeInfo,
    w: usize,
    h: usize,
    bufs: [Buffer; 2],
    /// The buffer on screen.
    shown: usize,
    /// The CRTC shows one of our buffers.
    started: bool,
    /// A flip is queued and its event not read yet.
    pending: bool,
    /// When the last flip landed: its vblank, in microseconds of CLOCK_MONOTONIC.
    landed_us: Option<u64>,
    /// What changed in the frame on screen: the other buffer lacks it.
    last: Vec<Rect>,
}

impl Display {
    /// The first DRM device with a connected panel, or `path`.
    pub fn open(path: Option<&str>) -> io::Result<Self> {
        let candidates: Vec<String> = match path {
            Some(p) => vec![p.to_string()],
            None => (0..8).map(|i| format!("/dev/dri/card{i}")).collect(),
        };
        let mut last_err = io::Error::new(io::ErrorKind::NotFound, "no DRM device with a connected display");
        for p in &candidates {
            let file = match std::fs::OpenOptions::new().read(true).write(true).open(p) {
                Ok(f) => f,
                Err(e) => {
                    if path.is_some() {
                        last_err = e;
                    }
                    continue;
                }
            };
            match Self::on(file) {
                Ok(d) => return Ok(d),
                Err(e) => last_err = io::Error::new(e.kind(), format!("{p}: {e}")),
            }
        }
        Err(last_err)
    }

    fn on(file: std::fs::File) -> io::Result<Self> {
        let fd = file.as_raw_fd();
        // the first opener is the master already; asking again only matters after another client let go
        // SAFETY: SET_MASTER takes no argument; the descriptor is the card's, open for the call
        let _ = unsafe { libc::ioctl(fd, DRM_IOCTL_SET_MASTER as _, 0) };
        let mut res = CardRes::default();
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res)?;
        if res.count_connectors == 0 || res.count_crtcs == 0 {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no connectors"));
        }
        let mut connectors = vec![0u32; res.count_connectors as usize];
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut res = CardRes {
            connector_id_ptr: connectors.as_mut_ptr() as u64,
            count_connectors: connectors.len() as u32,
            crtc_id_ptr: crtcs.as_mut_ptr() as u64,
            count_crtcs: crtcs.len() as u32,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res)?;
        for &id in &connectors {
            let mut c = GetConnector { connector_id: id, ..Default::default() };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c)?;
            if c.connection != DRM_MODE_CONNECTED || c.count_modes == 0 {
                continue;
            }
            let mut modes = vec![ModeInfo::default(); c.count_modes as usize];
            let mut encoders = vec![0u32; c.count_encoders.max(1) as usize];
            let mut c = GetConnector {
                connector_id: id,
                modes_ptr: modes.as_mut_ptr() as u64,
                count_modes: modes.len() as u32,
                encoders_ptr: encoders.as_mut_ptr() as u64,
                count_encoders: c.count_encoders,
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c)?;
            let mut e = GetEncoder {
                encoder_id: if c.encoder_id != 0 { c.encoder_id } else { encoders[0] },
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &mut e)?;
            let crtc = if e.crtc_id != 0 {
                e.crtc_id
            } else {
                match (0..crtcs.len()).find(|&i| e.possible_crtcs & (1 << i) != 0) {
                    Some(i) => crtcs[i],
                    None => continue,
                }
            };
            let mode = modes[0];
            let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);
            let bufs = [Buffer::new(fd, w, h)?, Buffer::new(fd, w, h)?];
            return Ok(Self {
                file,
                crtc,
                connector: id,
                mode,
                w: w as usize,
                h: h as usize,
                bufs,
                shown: 0,
                started: false,
                pending: false,
                landed_us: None,
                last: Vec::new(),
            });
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "no connected display"))
    }

    /// One frame of the panel (a vblank period), in microseconds.
    pub fn period_us(&self) -> u64 {
        let m = &self.mode;
        (m.htotal as u64 * m.vtotal as u64 * 1000 / (m.clock as u64).max(1)).max(1)
    }

    /// When the frame on screen landed (its vblank, microseconds of CLOCK_MONOTONIC), after reading a landed flip's
    /// event without waiting for one.
    pub fn landed(&mut self) -> Option<u64> {
        if self.pending {
            let _ = self.read_events(0);
        }
        self.landed_us
    }

    /// A flip is on its way: presenting now would wait for it to land.
    pub fn flip_pending(&mut self) -> bool {
        if self.pending {
            let _ = self.read_events(0);
        }
        self.pending
    }

    /// Shows a frame (`frame_w` words a row) in which `rects` changed since the last one: the first frame whole, with
    /// a mode set; then a flip at the next vblank. Waits for the flip before this one to land first.
    pub fn present(&mut self, frame: &[u32], frame_w: usize, rects: &[Rect]) -> io::Result<()> {
        let fd = self.file.as_raw_fd();
        let (w, h) = (self.w.min(frame_w), self.h.min(frame.len() / frame_w.max(1)));
        if !self.started {
            let whole = [Rect::new(0, 0, w as i32, h as i32)];
            for b in &mut self.bufs {
                let stride = b.stride;
                copy_rects(frame, b.words(), stride, w, h, &whole);
            }
            let mut connector = self.connector;
            let mut set = ModeCrtc {
                set_connectors_ptr: &mut connector as *mut u32 as u64,
                count_connectors: 1,
                crtc_id: self.crtc,
                fb_id: self.bufs[0].fb,
                mode_valid: 1,
                mode: self.mode,
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &mut set)?;
            self.started = true;
            self.shown = 0;
            self.last.clear();
            return Ok(());
        }
        if rects.is_empty() {
            return Ok(());
        }
        self.wait_flip()?;
        let back = 1 - self.shown;
        let b = &mut self.bufs[back];
        let stride = b.stride;
        let dst = b.words();
        let older: Vec<Rect> = not_covered(&self.last, rects).copied().collect();
        copy_rects(frame, dst, stride, w, h, &older);
        copy_rects(frame, dst, stride, w, h, rects);
        let mut flip = PageFlip {
            crtc_id: self.crtc,
            fb_id: self.bufs[back].fb,
            flags: DRM_MODE_PAGE_FLIP_EVENT,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_PAGE_FLIP, &mut flip)?;
        self.pending = true;
        self.shown = back;
        self.last = rects.to_vec();
        Ok(())
    }

    /// Shows a whole canvas (its pixels are 0x00RRGGBB, the buffers' format).
    pub fn show(&mut self, cv: &Canvas) -> io::Result<()> {
        self.present(&cv.px, cv.w as usize, &[Rect::new(0, 0, cv.w, cv.h)])
    }

    /// Reads the event of the queued flip; the kernel refuses a new flip until the last one landed.
    fn wait_flip(&mut self) -> io::Result<()> {
        // a frame takes 12.5 ms; a second without the event means the display stopped
        self.read_events(1000)
    }

    /// Reads the flip's event, waiting up to `wait_ms` for it (0: only what is there).
    fn read_events(&mut self, wait_ms: i32) -> io::Result<()> {
        let fd = self.file.as_raw_fd();
        while self.pending {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: `p` is one valid pollfd, the count given
            match unsafe { libc::poll(&mut p, 1, wait_ms) } {
                0 if wait_ms == 0 => return Ok(()),
                0 => {
                    self.pending = false;
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no vblank for a second"));
                }
                n if n < 0 => {
                    let e = io::Error::last_os_error();
                    if e.raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    return Err(e);
                }
                _ => {}
            }
            let mut buf = [0u8; 256];
            // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`, valid and exclusively borrowed
            let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if matches!(e.raw_os_error(), Some(libc::EINTR) | Some(libc::EAGAIN)) {
                    continue;
                }
                return Err(e);
            }
            // (a word of the events, in the machine's order; the callers have checked that it is there)
            let word = |at: usize| u32::from_ne_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]);
            let mut i = 0usize;
            while i + 8 <= n as usize {
                let (kind, len) = (word(i), word(i + 4) as usize);
                if kind == DRM_EVENT_FLIP_COMPLETE && len >= 32 && i + 24 <= n as usize {
                    // struct drm_event_vblank: the event, user_data, then tv_sec and tv_usec of the vblank
                    let (sec, usec) = (u64::from(word(i + 16)), u64::from(word(i + 20)));
                    self.landed_us = Some(sec * 1_000_000 + usec);
                    self.pending = false;
                }
                if len == 0 {
                    break;
                }
                i += len;
            }
        }
        Ok(())
    }
}

/// Now, in microseconds of CLOCK_MONOTONIC: the clock of the flip events' vblank times.
pub fn now_us() -> u64 {
    crate::sys::clock_now(libc::CLOCK_MONOTONIC).as_micros() as u64
}

/// Four bands, red green blue white, for two seconds: shows the colour order of the panel.
pub(super) fn display_test() {
    let (w, h) = (crate::ui::layout::W, crate::ui::layout::H);
    let mut cv = Canvas::new(w, h);
    let colors = [
        opendm858_render::rgb(255, 0, 0),
        opendm858_render::rgb(0, 255, 0),
        opendm858_render::rgb(0, 0, 255),
        opendm858_render::rgb(255, 255, 255),
    ];
    for (i, c) in colors.iter().enumerate() {
        cv.fill(Rect::new(i as i32 * (w / 4), 0, w / 4, h), *c);
    }
    match Display::open(None).and_then(|mut d| d.show(&cv).map(|()| d)) {
        Ok(_d) => std::thread::sleep(std::time::Duration::from_secs(2)),
        Err(e) => {
            error!("display: {e}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_structs_have_the_kernels_sizes() {
        assert_eq!(std::mem::size_of::<CardRes>(), 64);
        assert_eq!(std::mem::size_of::<ModeInfo>(), 68);
        assert_eq!(std::mem::size_of::<GetConnector>(), 80);
        assert_eq!(std::mem::size_of::<GetEncoder>(), 20);
        assert_eq!(std::mem::size_of::<CreateDumb>(), 32);
        assert_eq!(std::mem::size_of::<FbCmd>(), 28);
        assert_eq!(std::mem::size_of::<MapDumb>(), 16);
        assert_eq!(std::mem::size_of::<ModeCrtc>(), 104);
        assert_eq!(std::mem::size_of::<PageFlip>(), 24);
    }

    #[test]
    fn the_request_numbers_are_the_kernels() {
        // from linux/drm.h on 32-bit ARM: DRM_IOWR(0xA2, struct drm_mode_crtc) and DRM_IOWR(0xB0, page flip)
        assert_eq!(DRM_IOCTL_MODE_SETCRTC, 0xc068_64a2);
        assert_eq!(DRM_IOCTL_MODE_PAGE_FLIP, 0xc018_64b0);
        assert_eq!(DRM_IOCTL_SET_MASTER, 0x641e);
    }

    #[test]
    fn a_rectangle_of_the_frame_before_is_copied_only_when_nothing_now_covers_it() {
        let now = [Rect::new(0, 0, 10, 10), Rect::new(20, 0, 5, 5)];
        let last = [Rect::new(2, 2, 3, 3), Rect::new(0, 0, 10, 10), Rect::new(8, 8, 5, 5), Rect::new(20, 0, 5, 6)];
        let left: Vec<Rect> = not_covered(&last, &now).copied().collect();
        assert_eq!(left, vec![Rect::new(8, 8, 5, 5), Rect::new(20, 0, 5, 6)]);
    }

    #[test]
    fn only_the_rectangles_are_copied_inside_the_display() {
        let (w, h, stride) = (6usize, 4usize, 8usize);
        let src: Vec<u32> = (0..(w * h) as u32).collect();
        let mut dst = vec![u32::MAX; stride * h];
        copy_rects(&src, &mut dst, stride, w, h, &[Rect::new(4, 2, 5, 9), Rect::new(-3, 0, 4, 1)]);
        for y in 0..h {
            for x in 0..stride {
                let copied = (y == 0 && x < 1) || (y >= 2 && (4..6).contains(&x));
                let want = if copied { src[y * w + x] } else { u32::MAX };
                assert_eq!(dst[y * stride + x], want, "({x},{y})");
            }
        }
    }
}
