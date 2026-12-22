// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The TMP275 temperature sensor: the thermocouple's cold junction, read as the stock reads it
//! (`CTempDrv::Temp_Connect` and `Temp_GetColdTemp` in its daemon): address 48h on the R40's TWI4 - the stock's
//! `/dev/i2c-4`, PI2/PI3 at 200 kHz in its device tree - set to 12 bits (register 1 = 60h), the temperature register's
//! two bytes read MSB first. TI's datasheet: `docs/datasheet/TI_TMP275_Datasheet_SBOS363F_EN.pdf` (0.5 C from -20 to
//! 100 C, 1/16 C a count).

/// The sensor's address on its bus.
pub const ADDRESS: u16 = 0x48;
/// The configuration register's value: 12-bit conversions (R1 R0 = 11), the stock's.
pub const CONFIG_12_BIT: u8 = 0x60;

/// The temperature register's two bytes as degrees C: a 12-bit two's complement number in the top bits, 1/16 C a
/// count (the stock takes the bytes as unsigned, MSB + LSB<7:4> / 16, which agrees above 0 C).
pub fn celsius_of(msb: u8, lsb: u8) -> f64 {
    f64::from(i16::from_be_bytes([msb, lsb]) >> 4) / 16.0
}

#[cfg(target_os = "linux")]
pub use bus::Tmp275;

#[cfg(target_os = "linux")]
mod bus {
    use std::fs::{File, OpenOptions};
    use std::os::unix::io::AsRawFd;

    use super::{celsius_of, ADDRESS, CONFIG_12_BIT};

    /// TWI4's controller: the adapter the kernel makes for it sits under it in sysfs as `i2c-N`.
    const CONTROLLER: &str = "/sys/bus/platform/devices/1c2c000.i2c";
    const I2C_RDWR: libc::c_ulong = 0x0707;
    const I2C_M_RD: u16 = 0x0001;

    #[repr(C)]
    struct Msg {
        addr: u16,
        flags: u16,
        len: u16,
        buf: *mut u8,
    }

    #[repr(C)]
    struct RdwrData {
        msgs: *mut Msg,
        nmsgs: u32,
    }

    /// The sensor on its bus.
    pub struct Tmp275 {
        file: File,
    }

    impl Tmp275 {
        /// The sensor set to 12 bits; none where TWI4 has no adapter (a device tree without it) or the sensor does not
        /// answer.
        pub fn open() -> Option<Self> {
            let bus = std::fs::read_dir(CONTROLLER)
                .ok()?
                .flatten()
                .find_map(|e| e.file_name().to_str()?.strip_prefix("i2c-")?.parse::<u32>().ok())?;
            let file = OpenOptions::new().read(true).write(true).open(format!("/dev/i2c-{bus}")).ok()?;
            let mut tmp = Self { file };
            tmp.transfer(&mut [0x01, CONFIG_12_BIT], None)?;
            Some(tmp)
        }

        /// The temperature, degrees C (a conversion takes up to 0.3 s at 12 bits: the register holds the last one).
        pub fn celsius(&mut self) -> Option<f64> {
            let mut b = [0u8; 2];
            self.transfer(&mut [0x00], Some(&mut b))?;
            Some(celsius_of(b[0], b[1]))
        }

        /// Writes `out` (the pointer register, and a value) and, with `back`, reads that many bytes after it in one
        /// transaction - the stock's I2C_RDWR.
        fn transfer(&mut self, out: &mut [u8], back: Option<&mut [u8]>) -> Option<()> {
            let mut msgs = vec![Msg { addr: ADDRESS, flags: 0, len: out.len() as u16, buf: out.as_mut_ptr() }];
            if let Some(b) = back {
                msgs.push(Msg { addr: ADDRESS, flags: I2C_M_RD, len: b.len() as u16, buf: b.as_mut_ptr() });
            }
            let mut data = RdwrData { msgs: msgs.as_mut_ptr(), nmsgs: msgs.len() as u32 };
            // SAFETY: the messages point at buffers that live across the call; the kernel reads and fills them
            let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), I2C_RDWR as _, &mut data as *mut RdwrData) };
            (rc >= 0).then_some(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The datasheet's examples (its table of 12-bit codes): the register reads as the temperature it stands for.
    #[test]
    fn the_register_reads_as_the_datasheet_writes_it() {
        assert_eq!(celsius_of(0x7f, 0xf0), 127.9375);
        assert_eq!(celsius_of(0x64, 0x00), 100.0);
        assert_eq!(celsius_of(0x50, 0x00), 80.0);
        assert_eq!(celsius_of(0x4b, 0x00), 75.0);
        assert_eq!(celsius_of(0x32, 0x00), 50.0);
        assert_eq!(celsius_of(0x19, 0x00), 25.0);
        assert_eq!(celsius_of(0x00, 0x40), 0.25);
        assert_eq!(celsius_of(0x00, 0x00), 0.0);
        assert_eq!(celsius_of(0xff, 0xc0), -0.25);
        assert_eq!(celsius_of(0xe7, 0x00), -25.0);
        assert_eq!(celsius_of(0xc9, 0x00), -55.0);
        // the stock's unsigned sum agrees above 0 C
        let stock = |m: u8, l: u8| f64::from(m) + f64::from(l >> 4) * 0.0625;
        assert_eq!(celsius_of(0x1a, 0x90), stock(0x1a, 0x90));
    }
}
