// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hardware diagnostics run from the command line.

/// Probe HY3131 over spidev: perform raw AcqData reads and print unpacked bytes as hex.
/// This is a passive read-only diagnostic (no register writes, no relay control).
pub(super) fn hy3131_probe(path: &str, len: usize, count: usize) {
    #[cfg(target_os = "linux")]
    {
        use opendm858_hal::dm858::frontend::spidev::SpiDev;
        let dev = match SpiDev::open(path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("hy3131-probe: open {path}: {e}");
                std::process::exit(2);
            }
        };
        println!("hy3131-probe: opened {path}, acq_data len={len}, count={count}");
        for i in 0..count {
            let mut buf = vec![0u8; len];
            match dev.acq_data(&mut buf) {
                Ok(()) => {
                    let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                    println!("acq[{i}]: {hex}");
                }
                Err(e) => {
                    eprintln!("acq[{i}]: error: {e}");
                    std::process::exit(1);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Also try reading a few registers (passive reads) for visibility.
        for cmd in [0x00u8, 0x30u8, 0x14u8] {
            let mut b = [0u8; 1];
            match dev.read_data(cmd, &mut b) {
                Ok(()) => println!("reg_read cmd=0x{cmd:02x} -> 0x{:02x}", b[0]),
                Err(e) => println!("reg_read cmd=0x{cmd:02x} -> error: {e}"),
            }
        }
        return;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (path, len, count);
        eprintln!("hy3131-probe: only supported on Linux");
        std::process::exit(2);
    }
}
