# Building OpenDM for the DM858

Everything builds on a PC with Docker (the ARM cross toolchains and the build tools run in containers); the Rust crates
build with the host toolchain plus the `armv7-unknown-linux-musleabihf` target. No hardware is needed to build; the FEL
boot needs the DM858 on USB.

## 1. Prerequisites

- Rust (stable) and the 32-bit ARM target: `rustup target add armv7-unknown-linux-musleabihf`
- Docker (the kernel and U-Boot builds use `oos-kbuild:sunxi-armhf` / `oos-uboot:r40-armhf`, built on first use)

## 2. The meter app (`opendm`)

```sh
cd meter
cargo test                                        # unit tests + script checks (20 tests)
cargo build --release --target armv7-unknown-linux-musleabihf
# the static ARMv7 binary is target/armv7-unknown-linux-musleabihf/release/opendm
```

On a PC (headless), `cargo run -- --shot out.png` writes a screenshot and `--repl` / `--script` run the UI without a
display. As init it defaults to `--live --fb /dev/fb0`.

## 3. The mainline kernel

```sh
kernel/sunxi/build.sh        # Linux 6.12.115 for the R40: Image (zImage) + sun8i-r40-rigol-dm858.dtb
```

The build extracts the kernel.org source, applies `kernel/sunxi/patches/*.patch` (the R40 TCON-LCD/DSI compatibles and
the JD9365 panel driver), copies the board DTS, and adds `config.fragment` on top of `sunxi_defconfig`. Results are in
`kernel/sunxi/out/base/`.

## 4. U-Boot

```sh
kernel/sunxi/uboot/build.sh  # mainline U-Boot 2026.10: u-boot-sunxi-with-spl.bin
```

Based on `Bananapi_M2_Ultra_defconfig` with `CONFIG_DRAM_CLK=480` (the DM858's DDR3 runs at 480 MHz, read from the
stock device tree) and a fixed `bootcmd` for the FEL flow (`bootz 0x42000000 0x44000000:<size> 0x43000000`).

## 5. The initramfs

```sh
kernel/sunxi/initramfs.sh    # opendm as /init -> kernel/sunxi/initramfs.cpio.gz
```

## 6. Boot over FEL (no write to the eMMC)

```sh
# enter FEL mode (USB connected, then over the network):
adb shell reboot efex                         # the USB shows 1f3a:efe8

kernel/sunxi/fel-boot.sh                      # SPL (DRAM init) -> kernel + DTB + initramfs -> U-Boot
```

`opendm` runs as init and draws the meter on the panel; the boot console goes to UART0 and (once the DRM driver is up)
to the panel (`console=tty0`). A power-cycle returns the stock Android. Nothing is written to the device.

See [dm858-kernel.md](dm858-kernel.md) for the kernel/board facts and the open items (backlight pin, panel power GPIO
roles, the missing R40 DSI/TCON drivers are now in `patches/`).

## Reproducibility

The kernel build is reproducible (fixed `SOURCE_DATE_EPOCH` and `KBUILD_BUILD_TIMESTAMP`, see `kernel/sunxi/build.sh`),
and both the kernel and U-Boot build entirely inside the pinned Docker images. The resolved kernel config is not
checked in; `kernel/sunxi/config.fragment` is the authoritative delta.
