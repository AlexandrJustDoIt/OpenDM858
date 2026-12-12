// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The gamma unit of the R40's TCON-LCD0 (0x01c71000), which mainline's sun4i-tcon leaves unused: a table of 256
//! entries 0x00RRGGBB at 0x400 that maps every code of the frame on its way to the panel, switched on by bit 30 of
//! TCON_GCTL. It costs no CPU per frame. The table is only reachable while the unit is off. Written through /dev/mem, as the BSP's `tcon_gamma` does.

#[cfg(target_os = "linux")]
pub fn set_gamma(table: Option<&[u8; 256]>) -> std::io::Result<()> {
    const BASE: libc::off_t = 0x01c7_1000;
    const GCTL: usize = 0x000;
    const TABLE: usize = 0x400;
    const GAMMA_EN: u32 = 1 << 30;
    const LEN: usize = 0x1000;

    // SAFETY: a page of the TCON's registers, mapped, written as 32-bit words and unmapped again.
    unsafe {
        let fd = libc::open(c"/dev/mem".as_ptr(), libc::O_RDWR | libc::O_SYNC | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let p = libc::mmap(std::ptr::null_mut(), LEN, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, BASE);
        libc::close(fd);
        if p == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        let reg = |off: usize| (p as *mut u8).add(off) as *mut u32;
        let gctl = std::ptr::read_volatile(reg(GCTL));
        match table {
            Some(t) => {
                // the table takes writes only with the unit off (on, it reads back as TCON_GCTL and ignores them):
                // off for the 256 words, a few microseconds, then on again
                std::ptr::write_volatile(reg(GCTL), gctl & !GAMMA_EN);
                for (i, &v) in t.iter().enumerate() {
                    let v = v as u32;
                    std::ptr::write_volatile(reg(TABLE + 4 * i), v << 16 | v << 8 | v);
                }
                std::ptr::write_volatile(reg(GCTL), gctl | GAMMA_EN);
            }
            None => std::ptr::write_volatile(reg(GCTL), gctl & !GAMMA_EN),
        }
        libc::munmap(p, LEN);
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn set_gamma(_table: Option<&[u8; 256]>) -> std::io::Result<()> {
    Ok(())
}
