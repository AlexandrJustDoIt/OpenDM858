# DM858 kernel: mainline Linux 6.12 on Allwinner R40

The DM858's SoC is an **Allwinner A40i-H**, a part of the R40 family (`sun8i`, four Cortex-A7). This directory builds
the mainline kernel from kernel.org for it, with U-Boot, the initramfs, the install image and the tools around them:

| Part | What |
|---|---|
| `src/linux-*.tar.xz` | Linux from kernel.org, unchanged. Not in git; `base.sha256` names the version and `build.sh` downloads it. |
| `patches/` | what the R40 and this board need on top, in git's own format (`git am` takes them); [docs/dm858-kernel.md](../../../docs/dm858-kernel.md) says what each one is for |
| `dm858_defconfig` | the kernel's settings, all of them, in groups with their reasons |
| `dts/sun8i-r40-rigol-dm858.dts` | the board's device tree |
| `modules/` | modules built beside the kernel: Realtek's Wi-Fi drivers of a newer one (`rtw88`, `rtw89`) |
| `firmware/` | the firmware the USB Wi-Fi and Ethernet adapters load; its README names the sources |
| `uboot/` | mainline U-Boot with the falcon SPL ([its README](uboot/README.md)) |
| `panel/` | the panel's gamma measurements, and `gamma.py`, which writes the tables into the device tree ([docs/components/LCD.md](../../../docs/components/LCD.md)) |
| `caldata/` | one meter's factory calibration files, for the tests and the simulated meter on a PC; never packed into an image |
| `build.sh` | the Docker build, results in `out/base/`; `build.sh fast` builds again only what changed (the debug loop) |
| `docker.sh` | the build images: tagged by the hash of their Dockerfile, the base image pinned by its digest |
| `initramfs.sh` | packs busybox (`/init` is busybox init, running `/etc/init.d/rcS`), `opendm858` and the built modules into `initramfs.cpio.zst` (the install image and the FEL boot) |
| `layout.env` | where each part goes in RAM: U-Boot's standard sunxi addresses; `check-layout.sh` holds the DTS, the loaders and the tools to it |
| `release.sh` | every file of a GitHub release from a clean checkout, into `out/release/`: the app, `build.sh`, `uboot/build.sh`, `initramfs.sh`, `mkbootimg.py` and `build-gel.py`, then the files the installs and the stock restore take; it checks that the image's app is this commit's. `app`, `kernel`, `loader` or `files` after it does that part alone, as the release workflow does for a `v*` tag: the first three side by side, then `files` packs them (docs/dm858-build.md) |
| `mkbootimg.py` / `build-gel.py` | the boot image (`out/opendm858-boot.img`: the exact initramfs range in the appended DTB) and the update (`out/OpenDM858Update.GEL`: image + loader); `test_mkbootimg.py` |
| `emmc-install.sh` / `gel/do_extract.sh` | the installs; `test-boot-choice.sh` runs them on files standing in for the eMMC |
| `meter-power.sh` | `/sbin/meter-power`: init's shutdown stops the app, releases the network, unmounts (the USB sticks too), then restarts or switches off the whole meter through the front-panel MCU, so the panel restarts too; `test-meter-power.sh` checks its frames |
| `draw-layout.py` | draws the layout picture in `docs/dm858-boot.md` from `layout.env`; `--check` (run by `check-layout.sh`) fails when the committed one is stale |
| `fuzz-installs.py` | cuts the power, or fails the write, at every write of every install and update path on fake meters, and checks what the meter would boot (CI: `--quick`) |
| `fel-boot.sh` / `fel-cycle.sh` | load SPL + U-Boot + kernel + DTB + initramfs over FEL (nothing is installed); `IMG=` boots an install image as an installed meter does |
| `test-image.sh` | a copy of an initramfs to try a change with: the eMMC read-only, and with `GUARD_NET=1` FEL when the host stops answering (`out/test/initramfs.cpio.zst`, booted with `INITRAMFS=`) |

```sh
src/kernel/sunxi/build.sh
# out/base/zImage            the kernel, ARMv7 (mkbootimg.py appends the DTB for the install image)
# out/base/*.dtb             board DT
# out/base/System.map        where the unpacked kernel ends: check-layout.sh holds it below the zImage
# out/base/config            the resolved kernel configuration
# out/base/modules.tar.gz    modules_install tree
```

## Build and boot loop

The first build is `build.sh` (it fills a Docker volume with the kernel's tree). After that use the incremental loop:

```sh
src/kernel/sunxi/build.sh fast                               # zImage, DTB, modules + initramfs
METER=<meter> src/kernel/sunxi/fel-cycle.sh /tmp/uart.log    # Android -> reboot efex -> FEL boot, UART to the log
```

Both builds unpack the source again and apply every patch; the fast one keeps the objects of the build before. The
unpacked files keep their dates, so make rebuilds only what the patches touch. A file that the patches of the build
before changed and these do not is touched too, so a dropped patch leaves no object behind. A patch that needs fuzz, or
a setting in `dm858_defconfig` without an effect, stops the build.

Both end with `initramfs.sh`. That step matters: the FEL boot loads the display modules **from the initramfs**, so a
stale `initramfs.cpio.zst` silently boots the previous driver. `fel-boot.sh` refuses the default initramfs when it is
older than the built modules.

To try a change on a meter without writing its eMMC, boot a test copy of the initramfs; for a change that could cut
the meter off - the network, the kernel, the init script - or on a meter that nobody can power-cycle, add the FEL
guard:

```sh
src/kernel/sunxi/test-image.sh                        # out/test/initramfs.cpio.zst: the eMMC read-only
GUARD_NET=1 src/kernel/sunxi/test-image.sh            # and the FEL guard
INITRAMFS=src/kernel/sunxi/out/test/initramfs.cpio.zst src/kernel/sunxi/fel-boot.sh
```

The copy sets the eMMC read-only before anything mounts it (`/data` still reads). With `GUARD_NET=1` it also
reboots the meter into FEL when this machine gives no answer in the first 120 s after the kernel starts, or none for
20 s after one (`GUARD_HOST`, `GUARD_FIRST`, `GUARD_QUIET`; `touch /tmp/guard-off` on the meter pauses it). In FEL
the meter waits for the next `fel-boot.sh`. The guard is for the test it covers: on a meter left running, any short
gap in the network (this machine asleep, a link renewed) sends it to FEL, dark until the next `fel-boot.sh`.

A full step-by-step guide for connecting from stock Android and booting over FEL (ADB, `reboot efex`, UART capture,
troubleshooting, safety) is in [docs/dm858-fel-from-stock.md](../../../docs/dm858-fel-from-stock.md).

The display runs on mainline DRM; the panel (Jadard JD9365, 1024x600) gets the stock loader's setup sequence from
its driver (`patches/0009-panel-rigol-jd9365.patch`). See [docs/dm858-display.md](../../../docs/dm858-display.md) for
the whole path, the R40 patches and how to check it on the unit.

The board itself - what is wired where, how the stock shows it, why mainline, and what is still open - is in
[docs/dm858-kernel.md](../../../docs/dm858-kernel.md); how a meter boots, and the installs, in
[docs/dm858-boot.md](../../../docs/dm858-boot.md).
