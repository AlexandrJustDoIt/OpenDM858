# DM858 kernel: mainline Linux 6.12 on Allwinner R40

The DM858 is an **Allwinner A40i-H** (marketed as R40, `sun8i`, four Cortex-A7) meter, not an RK3399 like the
DHO800/DHO900. The DHO kernel in `../` is Rockchip's BSP and cannot be used here. This directory builds the mainline
kernel from kernel.org instead:

| Part | What |
|---|---|
| `src/linux-6.12.121.tar.xz` | Linux 6.12.121 from kernel.org, unchanged. Not in git; `base.sha256` names it and `build.sh` downloads it. |
| `config.fragment` | options on top of `sunxi_defconfig` (see below) |
| `dts/sun8i-r40-rigol-dm858.dts` | bring-up device tree skeleton, not the real board DT |
| `build.sh` | full Docker build, results in `out/base/` |
| `build-fast.sh` | incremental rebuild of `out/base/` in the same Docker volume (the debug loop) |
| `docker.sh` | the build images: tagged by the hash of their Dockerfile, the base image pinned by its digest |
| `initramfs.sh` | packs busybox (`/init` is busybox init, running `/etc/init.d/rcS`), `opendm858` and the built modules into `initramfs.cpio.zst` (the install image and the FEL boot) and `initramfs.cpio.gz` |
| `layout.env` | where each part goes in RAM: U-Boot's standard sunxi addresses; `check-layout.sh` holds the DTS, the loaders and the tools to it |
| `release.sh` | every file of a GitHub release from a clean checkout, into `out/release/`: the app, `build.sh`, `uboot/build.sh`, `initramfs.sh`, `mkbootimg.py` and `build-gel.py`, then the files the installs and the stock restore take; it checks that the image's app is this commit's. CI runs it for a `v*` tag and publishes the result (docs/dm858-build.md) |
| `mkbootimg.py` / `build-gel.py` | the boot image (`out/opendm858-boot.img`: the exact initramfs range in the appended DTB) and the update (`out/OpenDM858Update.GEL`: image + loader); `test_mkbootimg.py` |
| `emmc-install.sh` / `gel/do_extract.sh` | the installs; `test-boot-choice.sh` runs them on files standing in for the eMMC |
| `meter-power.sh` | `/sbin/meter-power`: init's shutdown stops the app, releases the network, unmounts (the USB sticks too), then restarts or switches off the whole meter through the front-panel MCU, so the panel restarts too; `test-meter-power.sh` checks its frames |
| `draw-layout.py` | draws the layout picture in `docs/dm858-boot.md` from `layout.env`; `--check` (run by `check-layout.sh`) fails when the committed one is stale |
| `fuzz-installs.py` | cuts the power, or fails the write, at every write of every install and update path on fake meters, and checks what the meter would boot (CI: `--quick`) |
| `fel-boot.sh` / `fel-cycle.sh` | load SPL + U-Boot + kernel + DTB + initramfs over FEL (nothing is written to eMMC); `IMG=` boots an install image as an installed meter does |
| `test-image.sh` | a copy of an initramfs to try a change with: the eMMC read-only, and with `GUARD_NET=1` FEL when the host stops answering (`out/test/initramfs.cpio.zst`, booted with `INITRAMFS=`) |

```sh
kernel/sunxi/build.sh
# out/base/zImage            the kernel, ARMv7 (mkbootimg.py appends the DTB for the install image)
# out/base/*.dtb             board DT
# out/base/System.map        where the unpacked kernel ends: check-layout.sh holds it below the zImage
# out/base/config            the resolved kernel configuration
# out/base/kernel.release    module directory name
# out/base/modules.tar.gz    modules_install tree
```

## Build and boot loop

The first build is `build.sh` (it fills the Docker volume with the kernel tree). After
that use the incremental loop:

```sh
kernel/sunxi/build-fast.sh                        # zImage, DTB, modules + initramfs
kernel/sunxi/fel-cycle.sh /tmp/opencode/uart.log  # Android -> reboot efex -> FEL boot, UART to the log
```

`build-fast.sh` unpacks the source again and re-applies the patches. The unpacked files keep their
dates, so make rebuilds only what the patches touch; a file that the patches of the build before changed
and these do not is touched too, so a dropped patch leaves no object behind (both scripts record the files
the patches change, hence `build.sh` first). It then rebuilds and re-runs `initramfs.sh`. That last
step matters: the FEL boot loads the display modules **from the initramfs**, so a stale `initramfs.cpio.zst`
silently boots the previous driver. `fel-boot.sh` refuses the default initramfs when it is older
than the built modules.

To try a change on a meter without writing its eMMC, boot a test copy of the initramfs; for a change that could cut
the meter off - the network, the kernel, the init script - or on a meter that nobody can power-cycle, add the FEL
guard:

```sh
kernel/sunxi/test-image.sh                        # out/test/initramfs.cpio.zst: the eMMC read-only
GUARD_NET=1 kernel/sunxi/test-image.sh            # and the FEL guard
INITRAMFS=kernel/sunxi/out/test/initramfs.cpio.zst kernel/sunxi/fel-boot.sh
```

The copy sets the eMMC read-only before anything mounts it (`/data` still reads). With `GUARD_NET=1` it also
reboots the meter into FEL when this machine gives no answer in the first 120 s after the kernel starts, or none for
20 s after one (`GUARD_HOST`, `GUARD_FIRST`, `GUARD_QUIET`; `touch /tmp/guard-off` on the meter pauses it). In FEL
the meter waits for the next `fel-boot.sh`. The guard is for the test it covers: on a meter left running, any short
gap in the network (this machine asleep, a link renewed) sends it to FEL, dark until the next `fel-boot.sh`.

A full step-by-step guide for connecting from stock Android and booting over FEL (ADB, `reboot efex`, UART capture,
troubleshooting, safety) is in [docs/dm858-fel-from-stock.md](../../docs/dm858-fel-from-stock.md).

The display runs on mainline DRM; the panel (Jadard JD9365, 1024x600) gets the stock loader's setup sequence from
its driver (`patches/0002-panel-jd9365.patch`). See [../../docs/dm858-display.md](../../docs/dm858-display.md) for the
whole path, the R40 patches and how to check it on the unit.

Everything here is **unverified on a DM858**. The stock Android system is the reference: its `/proc/config.gz`,
`/sys/firmware/fdt` (or the DTB partition) and its partition table decide what the board really is. Until those are
read, the DTS enables only the SoC, an assumed debug UART and an assumed card controller; the rest is deliberately
absent rather than guessed.

## Status

The build has run end to end (Ubuntu 26.04 container, gcc 15.2.0 `arm-linux-gnueabihf`): `Image` is a 32-bit ARM
zImage, `sun8i-r40-rigol-dm858.dtb` compiles, `kernel.release` is `6.12.121-opendm858`. The resolved
config enables SCSI/USB storage, the edt-ft5x06 touch controller (`focaltech,ft5422`, patch 0013), GPIO and spidev;
the out-of-tree module (`ord_gpio_ctl`) builds beside it. This verifies the toolchain, config and DTS, not
the board.

## Why mainline and not the vendor tree

- R40 support is upstream: `arch/arm/mach-sunxi`, `arch/arm/boot/dts/allwinner/sun8i-r40.dtsi`, the sunxi MMC, UART,
  EMAC, USB, display and thermal drivers.
- The Allwinner BSP kernel is 3.10 (the stock DM858 runs Android 7.1.1), which has no Rust userspace problem but a
  large maintenance and security gap.
- The DHO patches in `../patches` are RK3399-specific, except the touch panel one: `FT5x22` is the same part as the
  DHO's, and its `edt-ft5x06` patch is copied here as `patches/0013-input-edt-ft5x06-ft5422.patch`.

U-Boot is the other half: mainline U-Boot `v2026.10` supports `MACH_SUN8I_R40`. The stock Allwinner boot0/U-Boot and
the card layout are still unknown, so no boot image is built here yet. See `../../docs/dm858-kernel.md`.

## What is assumed in the DTS

| Node | Assumption | Evidence |
|---|---|---|
| `uart0` (PB22/PB23) | debug console | common R40 wiring, not measured |
| `uart3` (PG6/PG7) | front-panel MCU | the stock app opens `/dev/ttyS3` |
| `mmc2` (PC5..PC15) | eMMC, `mmcblk0` | stock `/proc/partitions`; bus width 8 is the assumption |
| `cpus`, `cpuconfig@1c25c00` | the kernel starts cores 1-3 itself (`enable-method = "allwinner,sun8i-r40"`, patch 0015): it runs in secure mode, so there is no PSCI | U-Boot's R40 PSCI sequence; all four cores up on the unit (RAM boot over FEL, 2026-12-08) |
| `cpu0`, `cpu0_opp_table`, `reg_dcdc2` | cpufreq: mainline's R40 speeds (`sun8i-r40-cpu-opp.dtsi`, 720-1200 MHz) at the stock voltages for this chip (1.04-1.32 V) on the AXP221's DCDC2, 175 us settling after each rise | the stock device tree's `dvfs_table1`, the 1.32 V the running stock system showed; on the unit (RAM boot over FEL, 2026-12-08): the governor, the clock and the throttling at 80 degrees |
| `timer` | `arm,cpu-registers-not-fw-configured`: no firmware sets the counter offset, so the kernel counts on the physical timer | kernel time read in turn on each core only increases; 60 s under load on all cores kept pace with the host |

The memory size, PMIC/regulators, NAND, Ethernet, USB, display, touch, HY3131 bus and relay GPIOs are not in the
DT. Add them from the stock DTB (or from measurements), one at a time, and keep the stock boot path intact.
