# DM858 kernel: mainline Linux on the Allwinner A40i-H

The DM858 is not an RK3399 board. It runs an **Allwinner A40i-H**, a part of the R40 family (`sun8i`, four
Cortex-A7, ARMv7). Its stock system is Android 7.1.1 on an Allwinner BSP kernel, and the boot chain is Allwinner's
boot0/U-Boot, not Rockchip's IDB/loader. Everything that `../kernel/` and `../boot/` do for the DHO800/DHO900 assumes
Rockchip and does not transfer.

The port therefore lives in `kernel/sunxi/` and builds **mainline Linux 6.12.119 from kernel.org, unchanged**. Read
`kernel/sunxi/README.md` for the build commands; this file records why the port looks like it does and what is still
unknown.

## Why mainline

| | DHO (RK3399) | DM858 (R40) |
|---|---|---|
| SoC architecture | arm64 | armv7 (32-bit) |
| Stock kernel | Rockchip BSP 4.4/5.10, heavily patched | Allwinner BSP 3.10 (Android 7.1.1) |
| Upstream support | good, but the DHO needs BSP patches for the FPGA path | good for the SoC: `arch/arm/mach-sunxi`, `arch/arm/boot/dts/allwinner/sun8i-r40.dtsi`, MMC, UART, EMAC, USB, display, thermal, watchdog |
| Kernel build | `kernel/build-base.sh`, patches in `kernel/patches`, `kernel/config` | `kernel/sunxi/build.sh`, patches in `kernel/sunxi/patches`, `sunxi_defconfig` + `kernel/sunxi/config.fragment` |
| Boot loader | Rockchip U-Boot 2014.10, Android boot images, `parameter` partition | Allwinner boot0 + U-Boot; mainline U-Boot `v2026.10` has `CONFIG_MACH_SUN8I_R40` |
| Boot image | `boot/build-dev-image.sh`, `boot/oos-bootimg.py` (Android boot img) | not written yet: sunxi SPL/U-Boot at a card offset, then zImage + DTB from a filesystem or FIT |

A BSP kernel would mean an unmaintained 3.10 tree with Android patches and no modern Rust userspace story. The R40
is fully supported upstream, so the port uses that. If a board peripheral turns out to need a vendor driver (display,
touch, PMIC), the plan is a small, separate patch on top of 6.12 — not a switch to the BSP tree.

U-Boot is the same decision: mainline `v2026.10`, `Bananapi_M2_Ultra_defconfig` as the reference because it is the
best-supported R40 board. It defines `CONFIG_MACH_SUN8I_R40`, `CONFIG_MMC_SUNXI_SLOT_EXTRA=2` (eMMC on MMC2) and
DRAM clock 576 MHz. Our own defconfig starts from it and changes only what the DM858 is known to have.

## Verified build

`kernel/sunxi/build.sh` has been run end to end on 2026-11-11 (Ubuntu 26.04 container, gcc 15.2.0
`arm-linux-gnueabihf`, Linux 6.12.119, `LOCALVERSION=-oos-dm858`). Results in `kernel/sunxi/out/base/`:

| File | Size | Check |
|---|---:|---|
| `Image` | 5 767 104 | `file`: "Linux kernel ARM boot executable zImage (kernel >=v4.15)", little-endian, 32-bit |
| `sun8i-r40-rigol-dm858.dtb` | 20 643 | `dtc`: model/compatible correct; only `mmc@1c11000` (eMMC, 8 bit), `serial@1c28000` and `serial@1c28c00` are `okay` |
| `config` | 146 334 | resolved from `sunxi_defconfig` + fragment; `SCSI`, `USB_STORAGE`, `TOUCHSCREEN_EDT_FT5X06`, `SPI_SPIDEV` set |
| `kernel.release` | | `6.12.119-oos-dm858` |
| `modules.tar.gz` | 36 KB | only `modules.*` metadata: the bring-up config builds everything in; no loadable `.ko` yet |

The output sizes are logged in `SHA256SUMS`. This proves the toolchain, config, DTS and build script work; it says
nothing about the meter itself.

## What the device tree contains today

`kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts` is a **bring-up skeleton**, not the board DT. It includes the SoC file
and enables only three things (see [dm858-storage.md](dm858-storage.md) for the stock partition table):

| Node | Pins | Assumption | Evidence |
|---|---|---|---|
| `uart0` | PB22/PB23 | debug console at 115200 | common R40 wiring; not measured on a DM858 |
| `uart3` | PH0/PH1 | front-panel MCU, `/dev/ttyS3` | stock debugfs pinmux (`1c28c00.uart` on PH0/PH1) + stock app opens `/dev/ttyS3`; confirmed on FEL with live panel frames |
| `mmc2` | PC5..PC15, 8 bit | the eMMC (31.2 GB, `mmcblk0`) | stock `/proc/partitions` and `/sys/.../1c11000.sdmmc`; pin set and bus width are the SoC defaults |

Deliberately **absent**: DRAM size, PMIC (AXP) and regulators, NAND, Ethernet PHY and mode, USB host ports and
VBUS, display pipeline (DE2/mixer/TCON/DSI or LVDS), backlight, touch controller, the HY3131 front-end bus, relay
shift registers, calibration storage and every GPIO. A wrong regulator or display node is worse than a missing one:
it can brown out the board or drive a panel with the wrong timings. Each node is added only after it is read from the
stock DTB (or measured), and the reason goes into the DTS comment.

`sun8i-r40.dtsi` already provides the labels used later: `mmc0` (SD), `mmc2` (eMMC), `uart0..7`, `pio`, `gmac`, `ehci1/2`,
`ohci1/2`, `usbphy`, `i2c0..2`, `spi0..3`, `de`, `tcon_*`, `dsi`, `hdmi`, `ths`, `wdt`, `rtc`. The board file then only
needs `&label { ... status = "okay"; }` blocks.

## Facts from the live unit (stock 3.10 kernel, read over adb)

Read from a running stock DM858 (root shell, `dmesg`, `/proc/iomem`, `/data/logs`). The board is `sun8iw11p1`, 2 GiB
RAM, Cortex-A7 (r0p5 part 0xc07). Confirmed or corrected:

| Item | Stock evidence | Consequence |
|---|---|---|
| Front-panel UART | `uart3: ttyS3 at MMIO 0x1c28c00`, stock pinmux **PH0/PH1** (`1c28c00.uart`) | UART3 is right; pinmux confirmed on stock debugfs and FEL live frames |
| Storage | `sunxi-mmc 1c11000.sdmmc` = eMMC, `mmcblk0` | eMMC on SDC2 is right |
| SD slot | `sunxi-mmc 1c0f000` probes and times out on every boot (`RTO`) | the controller exists, no card is fitted |
| PMIC | `axp221s`, chip id 0x6, on `twi0` (`1c2ac00`) | AXP221 on i2c0, address 0x34; not yet in the DTS |
| RTC | `rtc-rx8010` on `i2c-2`, address 0x32 | RX8010 on i2c2; not yet in the DTS |
| Touch | `fts_ts` (FocalTech, chip 0x5422) on `twi3` (`1c2b800`), address 0x38, IRQ GPIO 271, reset GPIO 44 | FT5x22 on i2c3; the reported panel is **1024 x 600**; `edt-ft5x06` with the `focaltech,ft5422` binding of patch 0013 (OOS's DHO patch, the same panel) |
| Ethernet | `sun4i-emac` at `1c0b000`, MDIO `1c0b080`, PHY at address 0 (Motorcomm YT8512B, `phy_id=0x00000128`) | Stock does **not** use GMAC (`1c50000`); uses EMAC+MDIO. Mainline has `sun4i-emac`/`mdio-sun4i`; R40 bring-up needs SRAM A3-A4 mapped to EMAC, EMAC reset deassert, and MDIO MCFG/clock init (see patches 0009–0011 and DTS). FEL/RAM verification: link 100M/full up, `192.168.50.147/24`, SSH reachable from host; `MCFG=0x34`. **Anomaly:** sysfs `phy_id` reads `0x00000000` (expected `0x00000128`), but this is not the earlier MMIO-all-zero/no-carrier failure — PHY identification still needs to be debugged. |
| USB | EHCI0..2, OHCI0..2 probe | host ports exist; VBUS control unknown |
| Display | `[DISP] disp_lcd_pwm_enable: pwm device hdl is NULL` on every frame | the backlight is driven by a PWM that the stock config does not name; the DE/TCON path is in `/dev/disp` |
| Board config | `get_u32_from_fex` / `sys_config.fex` failures | the stock reads Allwinner's FEX (script) file, which is in the boot image, not in this kernel |

The stock kernel also reports `p1 size 21512192 extends beyond EOD, truncated`: the UDISK partition in the table runs
past the end of the eMMC. Harmless on the stock system, but the partition table is not the last word on the device
size.

The panel size changes the meter UI: it is 1024 x 600 (`meter/` uses that, not the 800 x 480 assumed earlier).

## Stock boot layout (read from the unit, not yet booted by us)

| Area | Where | What it is |
|---|---|---|
| boot0 (SPL) | gap, 8 KiB (`eGON.BT0`) | Allwinner boot0 header, SPL length 32 KiB, DRAM parameter block |
| U-Boot | gap, 128 KiB (second `eGON.BT0`), strings `U-Boot` | Allwinner U-Boot with its `[pmu...]` / regulator parser |
| `boot` (p6) | Android v0 image, page 2048 | kernel 13 598 100 B, zImage with no DTB appended, ramdisk 3 088 775 B (gzip, cpio) |
| ramdisk | in `boot` | stock init: `fstab.sun8iw11p1` (the partition names), `init.sun8iw11p1.rc` (loads the `.ko` modules) |
| hardware config | not found | no FEX / `script.bin` in the kernel, the ramdisk, the boot text or the env. Possibly binary inside U-Boot; open |

The stock kernel is 3.10 and takes its hardware description from the FEX/script blob, not a DTB; the mainline DTB
therefore has to be written from the facts above, not converted.

Allwinner GPIO numbers (as the stock drivers print them, 32 per bank, PA = 0): `44` = PB12 (touch reset),
`271` = PI15 (touch IRQ). Derived from the bank layout, not measured on the pins yet.

## The stock display and touch, from the stock device tree

The stock device tree is in U-Boot, in the area before the first partition (two FDT blobs; the one with
`model = "sun8iw11p1"` is the board). It was decompiled with `dtc` and is kept outside the repository
(`Projects/BuckupMMC_DM858/stock_dtb/stock.dts`), because it holds device identifiers.

Panel (`lcd0`, `lcd_if = 4`, `lcd_dsi_lane = 4`, video mode, RGB888):

| Item | Stock value |
|---|---|
| Active | 1024 x 600 |
| Pixel clock | 68 MHz (`lcd_dclk_freq = 0x44`) |
| Horizontal | HBP 160, HSPW 10, HT 1344 (so HFP 150) |
| Vertical | VBP 23, VSPW 1, VT 635 (so VFP 11) |
| Refresh | about 79.7 Hz (matches the framebuffer mode `U:1024x600p-79`) |
| Backlight | PWM channel 0, 25 kHz, max 100 |
| Power/enable | `lcd_gpio_0` PA16, `lcd_gpio_1` PA17, `lcd_switch` PI5 (pio cells: port, pin, ...) |
| Driver name | `default_lcd`: the kernel sends no panel init (empty `LCD_panel_init`); the bootloader brings the panel up |

Mainline has everything for the R40 display path. The R40 shares the A64/A83T display IP: the stock `lcd0@01c0c000`
is the TCON-LCD at the same address as the A64 `tcon0`, and the DSI is at `0x01ca0000` with the DPHY at `0x01ca1000`,
exactly the A64 layout. The R40 CCU provides `CLK_BUS_MIPI_DSI` (29), `CLK_BUS_TCON_LCD0` (71), `CLK_TCON_LCD0` (142),
`CLK_DSI_DPHY` (156) and the resets `RST_BUS_MIPI_DSI` (5), `RST_BUS_TCON_LCD0` (47). The drivers already exist:
`sun6i_mipi_dsi` (A64), `phy-sun6i-mipi-dphy`, and `sun4i_tcon` with `sun8i-a83t-tcon-lcd`.

Done: the `tcon_lcd0` (`sun8i-r40-tcon-lcd`), `dsi` (`sun8i-r40-mipi-dsi`) and `dphy` (A64) nodes are in the board DTS
(via `&{/soc}`), wired to the existing `tcon_top` LCD endpoints. The driver compatibles are in `patches/0001-r40-dsi.patch`
(reusing the A83T/A64 quirks), and a JD9365 1024x600 panel driver with the DHO init sequence is in
`patches/0002-panel-jd9365.patch` (`CONFIG_DRM_PANEL_RIGOL_JD9365`). The kernel builds and the DTB carries the nodes.

This mainline DRM path is kept as an alternative; in the current build the board DTS disables the
mainline TCON/DSI/DPHY nodes and the active path is the ported Allwinner `disp2` fbdev driver
(`CONFIG_DISP2_SUNXI=m`, `disp2-src/`), loaded from `/init`. Do not compare register dumps across
the two stacks; see [dm858-diagnostics.md](dm858-diagnostics.md).

Resolved since: the backlight is PWM0/PB2, driven by the mainline `pwm-backlight`; the panel
power/switch lines are `lcd_gpio_0` = PA16 (power), `lcd_gpio_1` = PA17 (reset), `lcd_switch` =
PI5, all held high by gpio-hogs. The panel is the Jadard JD9365 (see the next section); its
init sequence is sent from Linux. `panel-jdi-lt070me05000` is **not** the match: it is a
1200 x 1920 portrait panel (`clock = 155493`), and its BSP port has been removed.

Touch (`focaltech,fts`, I2C3, address `0x38`): reset `pio 1,12` (PB12), IRQ `pio 8,15` (PI15), 10 touch points,
display coordinates `0 0 1024 600`, no keys. Matches the GPIO numbers 44 and 271 from the driver log.

RTC: `rigol,rtc-rx8010` on I2C2 at `0x32`. Confirmed in the stock tree.

Pin cells: the pio node has `#gpio-cells = 6`, so the first cell is the port (0 = PA, 1 = PB, ... 8 = PI).

## The panel is the DHO's JD9365 (same as OOS)

The DM858 panel is the same 7-inch 1024 x 600 JD9365 panel as the DHO900. `kernel/dts/rk3399-rigol-dho900.dts` has the
working description: `simple-panel-dsi`, 4 lanes, RGB888, video burst mode, and a `panel-init-sequence` of the JD9365
registers that the DHO runs. That sequence is reusable on the DM858.

Timings differ between the two units, and the DM858 stock values are the ones that run on this unit:

| | DM858 stock | DHO900 OOS |
|---|---|---|
| Pixel clock | 68 MHz | 68 MHz |
| Horizontal (active, back, front, sync) | 1024, 160, 150, 10 | 1024, 20, 20, 20 |
| Vertical (active, back, front, sync) | 600, 23, 11, 1 | 600, 10, 30, 4 |
| Frame rate | 79.7 Hz | 99 Hz |

So the DM858 uses the stock timings, and the JD9365 init sequence comes from the DHO file.

Because the stock kernel node is `default_lcd` with an empty `LCD_panel_init`, the kernel never
sends that sequence: in the stock boot the loader (boot0/U-Boot) brings the panel up first. A
chain-load over FEL skips the loader, so the sequence has to be sent from Linux. It is
implemented in the ported `disp2` fbdev driver (`disp2-src/disp/lcd/jd9365_dm858.c`, panel name
`jd9365_dm858`), byte-for-byte identical to the DHO `panel-init-sequence`. Details and the
build/loader pitfalls are in [dm858-diagnostics.md](dm858-diagnostics.md).

What is **not** in mainline for R40, and blocks the display:

- The R40 device tree has `de`, the mixers and `tcon_top` with a DSI output, but **no `dsi` node and no `tcon_lcd0` node**.
- `sun6i_mipi_dsi.c` supports A31, A64 and A100 DSI only. `sun4i_tcon.c` has TCON-LCD quirks for A83T, A31, A80, D1, but **none for R40** (its R40 entry is TV only).
- The stock DT has no DSI node either: its DSI is driven by the BSP through the `mipidsi` and `pll_mipi` clocks and the `lcd0` node. The DSI register block is not visible in the `/proc/iomem` snapshot, so the IP generation is unknown; checking it is the first step.

Panel pins: the stock `lcd0` node lists `lcd_gpio_0` = PA16, `lcd_gpio_1` = PA17, `lcd_switch` = PI5 without names. The
reset and enable roles are not assigned in the tree. Confirm them before enabling the panel, because a wrong output could
drive something else on the board.

## Kernel configuration

`sunxi_defconfig` is the base. It already enables the SoC, MMC (`MMC_SUNXI`), 8250/DW UART and console, DRM sun4i,
simple panel, PWM backlight, input/evdev/touchscreen, thermal, watchdog, GPIO, SPI (sun4i and sun6i), AXP PMIC,
ext4/VFAT/tmpfs, initramfs and devtmpfs. `kernel/sunxi/config.fragment` therefore only adds what is missing:

- the SCSI core plus USB storage (the defconfig has `BLK_DEV_SD` but not `SCSI`, so both are needed),
- the edt-ft5x06 touch controller that OOS also carries for the DHO,
- `GPIOLIB` and `spidev` for HY3131/relay bring-up.

The fragment is appended to `sunxi_defconfig` and resolved with `olddefconfig`, so the built config in
`out/base/config` is the authoritative one. No full config is checked in: it would be stale the moment the defconfig
or a dependency changes.

## Boot chain, and what is still unknown

Mainline sunxi does not boot like Rockchip. The usual layout is:

1. `u-boot-sunxi-with-spl.bin` written at **8 KiB** from the start of the card (SPL + U-Boot, the SPL initializes
   DRAM). The stock Allwinner image may use different offsets and a boot0/`sunxi_mbr` layout.
2. U-Boot reads `boot.scr`/`extlinux.conf` or a FIT image from a partition and starts the kernel with the DTB.

What is **not** known for the DM858, and therefore not implemented:

- the stock partition table (`sunxi_mbr` or something else), its offsets and sizes,
- whether the system lives on the SD card or on eMMC/NAND,
- whether the stock boot0/U-Boot can be kept and made to start a mainline kernel, or has to be replaced,
- the DRAM size and the PMIC wiring (needed for a correct SPL configuration),
- the recovery path if a boot slot is overwritten.

Until those are read from a real unit, no card image is produced. `boot/build-dev-image.sh` still builds the DHO's
Android/Rockchip image and must not be pointed at a DM858 card. A DM858 image builder belongs in `boot/sunxi/` and
will write a plain card image (MBR + FAT/ext4 + `u-boot-sunxi-with-spl.bin`), not an Android boot image.

## U-Boot

Start from `Bananapi_M2_Ultra_defconfig` (R40 reference):

```
make Bananapi_M2_Ultra_defconfig
make CROSS_COMPILE=arm-linux-gnueabihf- -j"$(nproc)"
# -> u-boot-sunxi-with-spl.bin
```

Change for the DM858 once known: `CONFIG_DEFAULT_DEVICE_TREE` (our board DT), the DRAM clock, the MMC slot mapping
(`CONFIG_MMC_SUNXI_SLOT_EXTRA`), and the status LED GPIO. Keep `CONFIG_SPL` and the 8 KiB offset; do not copy the
DHO's Rockchip loader offsets.

## Bring-up order on hardware

1. Read the stock system: partition table, `/proc/config.gz` or a kernel config, `/sys/firmware/fdt` (or the DTB
   partition), `dmesg`, `/proc/iomem`, GPIO and regulator summaries from Android.
2. Complete the DTS: DRAM, PMIC/regulators, storage, then the console; boot with the stock boot loader or a minimal
   sunxi image and verify the console.
3. Add the front panel UART3 and the HY3131 bus/relays from measurements.
4. Only then write a new card image, and keep the stock card untouched as the recovery path.

## Safety

- Do not write or flash a DM858 card before the stock partition table and recovery path are known.
- The meter measures mains-capable voltages. A wrong relay or range state can connect the front end to a high
  voltage. The real `FrontEnd` must default to the highest range and the input-safe state, and needs a hardware
  review before it is enabled.
- Regulator and PMIC mistakes can damage the board. Add power nodes only with the stock DTB or a schematic as
  evidence, not by analogy with another R40 board.

## Bring-up status (test boot candidate)

> The display investigation has moved on since this list was written. See
> [docs/dm858-diagnostics.md](dm858-diagnostics.md) for the current register
> findings, the R40 DCLK quirk and the UART register dumper. In particular,
> the TCON-TOP reset/clock issue in the old hypothesis is already fixed by
> `0005-tcon-top-clocks.patch`.

Done, verified on the host:

- Kernel 6.12.119 for R40 (`kernel/sunxi/`), reproducible build in Docker; `CONFIG_ARM_APPENDED_DTB`, initrd, devtmpfs.
- DTS: eMMC (`mmc2`, 8 bit), UART0, UART3 (front panel), RTC RX8010 on I2C2 (`0x32`), touch on I2C3 (`0x38`) with reset
  PB12 and IRQ PI15. Pins from the stock device tree; the mainline `i2c2_pins` and `i2c3_pins` match them. The DTB
  compiles and the nodes are in place (`dtc -I dtb`).
- RTC driver `rtc-rx8010` and touch driver `edt-ft5x06` (`focaltech,ft5426`, the nearest binding for FT5x22; the OOS
  DHO uses `focaltech,ft5422`, which mainline does not have).
- Meter program `opendm858` for ARMv7, with `--repl` as `/init` (serial console).
- Test boot image `kernel/sunxi/mkboot.py` (Android v0, zImage + DTB, gzip cpio ramdisk with `/init`). Output:
  `Projects/BuckupMMC_DM858/bootimg/dm858-test-boot.img`, not written to any device.

Not done (in the order they block a test on the unit):

1. **U-Boot.** No mainline U-Boot v2026.10 for the DM858 yet. The DRAM parameters have to come from the stock boot0
   (`eGON.BT0` at 8 KiB, in `gap-0-36MiB.img`). Writing SPL/U-Boot needs a recovery plan first.
2. **Boot path.** It is unknown whether the stock U-Boot boots an Android image with an appended DTB. Test it only with
   the stock eMMC backup (`boot`, `gap`, `boot0`, `boot1`, `env`) in hand.
3. **PMIC.** The AXP221 (`x-powers,axp221`, I2C0 `0x34`) and its regulators are not in the DTS. Without them the
   supplies for touch and the panel are not controlled by the kernel.
4. **Display.** The R40 DSI and TCON-LCD path is not in mainline 6.12 or in `sunxi-next`; the panel (JD9365, 1024x600)
   and its init sequence are known. The kernel work comes first.
5. **Ethernet.** Stock uses EMAC (`0x1c0b000`) + MDIO (`0x1c0b080`), PHY YT8512B at addr 0. Mainline DTS/patches added (`emac`/`mdio` nodes, SRAM A3-A4 mapping, `0010-sun4i-emac-fix-mdc-clock.patch`, `0011-sun4i-mdio-mcfg.patch`). FEL/RAM verified: link 100M/full, `eth0` `192.168.50.147/24`, dropbear SSH reachable from host. **Open:** sysfs `phy_id` reports `0x00000000` despite working link/MCFG `0x34`; identify/fix PHY ID reporting.
6. **Hardware.** HY3131 and the relays are not implemented; the calibration files are not decoded.
