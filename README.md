# OpenDM858

A free, open Linux and Rust replacement for the software of the **Rigol DM858** 6.5-digit bench multimeter.

The DM858 is an Allwinner A40i-H (mainline R40) meter with an HY3131 front end. It ships with Android 7.1.1 and a closed
stock app (`BlueDamsel`). OpenDM858 replaces that with a mainline Linux kernel and a small Rust application that runs the
meter directly, without Android.

> **Status: hardware bring-up.** The kernel, U-Boot and the meter app build and run on the unit over FEL (USB), but the
> front end is not wired yet: measurements are simulated. Nothing is flashed to the device. See
> [docs/dm858.md](docs/dm858.md) for the full status and roadmap.

## What is here

| Directory | What it is |
|---|---|
| `hal/` | `opendm858-hal`, the DM858 hardware layer: the front-panel UART protocol (`FA .. AF`, CRC-7/MMC) and the HY3131 front-end interface (unimplemented, simulated) |
| `dmm/` | `opendm858-dmm`, the measurement domain: functions, ranges, autorange, REL/dB/dBm/statistics, and SCPI (Rigol, Agilent 34401A, Fluke 45) |
| `dmmd/` | `opendm858-dmmd`, the daemon: the measurement loop and a SCPI TCP server (PC prototype) |
| `meter/` | `opendm858`, the 1024×600 meter screen: software renderer, the stock UI's functions in a clean layout, with a headless test mode (`--shot`, `--repl`, `--script`, `--live`) |
| `render/` | `opendm858-render`, the shared software renderer: canvas, Roboto atlas, PNG encoder |
| `kernel/sunxi/` | the mainline Linux 6.12 port for the R40 (board DTS, the JD9365 panel driver and the R40 DSI/TCON compatibles as patches), plus U-Boot 2026.10 and the FEL boot scripts |
| `docs/` | the reverse-engineering notes and the build instructions |

The stock Android app is replaced by `opendm858` (the meter screen) driven by `dmm`/`dmmd` on the `hal` front end. The
shared library crates are named `opendm858-*`; the application is **OpenDM858** (`opendm858`).

## Building

Everything builds on a PC with Docker (the ARM cross toolchains and the kernel/U-Boot build tools run in containers) and
Rust with the `armv7-unknown-linux-musleabihf` target. The Rust release is pinned in `rust-toolchain.toml`: rustup reads
it and installs the release, the components and the target when cargo first runs in the tree.

```sh
sudo kernel/sunxi/setup-host.sh          # install toolchain, adb, docker, sunxi-fel (once)

cargo test                                           # the Rust crates
kernel/sunxi/build.sh                                # Linux 6.12.119 for the R40
kernel/sunxi/uboot/build.sh                          # U-Boot 2026.10
(cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)
kernel/sunxi/initramfs.sh                            # opendm858 as /init
kernel/sunxi/fel-boot.sh                             # boot over FEL, nothing written to the eMMC
```

Full details: [docs/dm858-build.md](docs/dm858-build.md). Display bring-up and register
diagnostics: [docs/dm858-diagnostics.md](docs/dm858-diagnostics.md).

## Status

Working and verified on the unit (over FEL, with a serial console):

- DRAM init (DDR3, 480 MHz, 2 GiB), U-Boot, the eMMC (SDC2, 8-bit), the front-panel UART3, the RTC (RX8010) and the touch
  (FT5x22) are wired.
- The HY3131 SPI transport and byte protocol are recovered from the stock daemon; the register set is extracted and
  documented in [docs/dm858-hy3131.md](docs/dm858-hy3131.md). The front end itself is not implemented.

Still open: the kernel boot through the decompressor (the display path is wired but the early boot is being debugged over
UART), the backlight pin, the HY3131 register map, and the calibration files. See the docs for the current detail.

## Thanks

- NovaOS by Olympian LED, Inc., for publishing the GPL source of its Linux port to this hardware, which showed what a
  kernel needs here and where OOS started. The patches, device tree and configuration of the OOS kernel are written
  anew today. Its install notes also helped with the loader's image format.
- OSS, an open operating system for the Rigol DHO800/DHO900, for the UI.
- Linux, the kernel underneath everything, and Allwinner for the board support it runs on here.
- Xilinx XDMA driver, which connects the SoC to the FPGA over PCIe.
- BusyBox, the userland of the image.
- e2fsprogs by Theodore Ts'o, which checks the data partition at every start.
- linux-firmware and Realtek, for the firmware of the WLAN stick.
- Rust and the libc crate, the only dependency of the OOS code on the scope.
- Roboto, the typeface of the screen.

## License

[GPL-2.0-or-later](LICENSE). The font atlas uses Roboto (Apache License 2.0, see `render/tools/fonts/`).
