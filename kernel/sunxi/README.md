# DM858 kernel: mainline Linux 6.12 on Allwinner R40

The DM858 is an **Allwinner A40i-H** (marketed as R40, `sun8i`, four Cortex-A7) meter, not an RK3399 like the
DHO800/DHO900. The DHO kernel in `../` is Rockchip's BSP and cannot be used here. This directory builds the mainline
kernel from kernel.org instead:

| Part | What |
|---|---|
| `src/linux-6.12.115.tar.xz` | Linux 6.12.115 from kernel.org, unchanged. Not in git; `base.sha256` names it and `build.sh` downloads it. |
| `config.fragment` | options on top of `sunxi_defconfig` (see below) |
| `dts/sun8i-r40-rigol-dm858.dts` | bring-up device tree skeleton, not the real board DT |
| `build.sh` | Docker build, results in `out/base/` |

```sh
kernel/sunxi/build.sh
# out/base/Image             zImage, ARMv7
# out/base/*.dtb             board DT
# out/base/config            the resolved kernel configuration
# out/base/kernel.release    module directory name
# out/base/modules.tar.gz    modules_install tree
```

Everything here is **unverified on a DM858**. The stock Android system is the reference: its `/proc/config.gz`,
`/sys/firmware/fdt` (or the DTB partition) and its partition table decide what the board really is. Until those are
read, the DTS enables only the SoC, an assumed debug UART and an assumed card controller; the rest is deliberately
absent rather than guessed.

## Status

The build has run end to end (Ubuntu 26.04 container, gcc 15.2.0 `arm-linux-gnueabihf`): `Image` is a 32-bit ARM
zImage (5.7 MB), `sun8i-r40-rigol-dm858.dtb` compiles (20 KB), `kernel.release` is `6.12.115-oos-dm858`. The resolved
config enables SCSI/USB storage, the edt-ft5x06 touch controller, GPIO and spidev. No loadable modules are produced
yet because `sunxi_defconfig` builds the needed drivers in. This verifies the toolchain, config and DTS, not the
board.

## Why mainline and not the vendor tree

- R40 support is upstream: `arch/arm/mach-sunxi`, `arch/arm/boot/dts/allwinner/sun8i-r40.dtsi`, the sunxi MMC, UART,
  EMAC, USB, display and thermal drivers.
- The Allwinner BSP kernel is 3.10 (the stock DM858 runs Android 7.1.1), which has no Rust userspace problem but a
  large maintenance and security gap.
- The DHO patches in `../patches` are RK3399-specific and do not apply.

U-Boot is the other half: mainline U-Boot `v2026.10` supports `MACH_SUN8I_R40`. The stock Allwinner boot0/U-Boot and
the card layout are still unknown, so no boot image is built here yet. See `../../docs/dm858-kernel.md`.

## What is assumed in the DTS

| Node | Assumption | Evidence |
|---|---|---|
| `uart0` (PB22/PB23) | debug console | common R40 wiring, not measured |
| `uart3` (PG6/PG7) | front-panel MCU | the stock app opens `/dev/ttyS3` |
| `mmc2` (PC5..PC15) | eMMC, `mmcblk0` | stock `/proc/partitions`; bus width 8 is the assumption |

The memory size, PMIC/regulators, NAND, Ethernet, USB, display, touch, HY3131 bus and relay GPIOs are not in the
DT. Add them from the stock DTB (or from measurements), one at a time, and keep the stock boot path intact.
