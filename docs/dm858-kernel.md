# DM858 kernel: mainline Linux on the Allwinner A40i-H

The DM858 runs an **Allwinner A40i-H**, a part of the R40 family (`sun8i`, four Cortex-A7, ARMv7), with 2 GiB of DDR3.
Rigol's own system on it is Android 7.1.1 on Allwinner's 3.10 kernel, started by Allwinner's boot0 and U-Boot.
OpenDM858 runs **mainline Linux 6.12** from kernel.org with a small set of patches. It is built in `src/kernel/sunxi/`,
and [the README there](../src/kernel/sunxi/README.md) has the commands. This page describes the board as the kernel sees
it, and where each fact comes from.

The SoC's registers, clocks, DMA request lines and pins are in the R40 User Manual (revision 1.0):
[docs/datasheet/Allwinner_R40_User_Manual_V1.0.pdf](datasheet/Allwinner_R40_User_Manual_V1.0.pdf). What the DM858 uses
the DMA controller for - nothing, and why - is in [components/DMA.md](components/DMA.md); why the CPU runs at one speed,
cpufreq built but not scaling, in [components/CPUFreq.md](components/CPUFreq.md).

## Why mainline

Allwinner's own kernel for this chip is 3.10 with Android's patches, and nobody maintains it. Mainline supports the R40
well: the SoC itself (`arch/arm/mach-sunxi`, `sun8i-r40.dtsi`), the eMMC, the UARTs, the EMAC, USB, the display engine,
the thermal sensors and the watchdog. What it lacks for this board is small enough for patches on top, in
`src/kernel/sunxi/patches/`:

| Patches | For |
|---|---|
| `0001`, `0002`, `0004`-`0007`, `0016`-`0018`, `0020`-`0022` | the display: the R40's TCON-LCD and DSI, their clocks, the panel's driver; [dm858-display.md](dm858-display.md) says what each one does |
| `0003` | the R40's PWM controller: the backlight and the beeper |
| `0009`-`0011` | the EMAC on the R40: the block out of reset and the MDIO clock set before the PHY is looked for; the SRAM mapping optional |
| `0012` | `reboot efex` and `reboot fel`: a restart into the boot ROM's USB mode, by a flag the stock's boot0 reads ([dm858-boot.md](dm858-boot.md#the-pieces)) |
| `0013` | the touch controller on FocalTech's own firmware (`focaltech,ft5422`); the OOS project's, for the same panel in the DHO |
| `0015` | the kernel starts cores 1-3 itself: it runs in secure mode, where there is no PSCI to ask |
| `0019` | Motorcomm's YT8512 PHY negotiates again after its set-up (that driver is not in the build, see [Still open](#still-open)) |
| `0023` | the DRAM controller's bus gate stays on, as on the stock, so its registers read true |

`src/kernel/sunxi/modules/` holds the modules built beside the kernel: `ord_gpio_ctl` (the beeper, behind the stock's
device and its ioctls) and `rtw88` and `rtw89` (Realtek's Wi-Fi drivers of a newer kernel).

U-Boot follows the same decision: mainline, with a falcon SPL that starts Linux by itself
([src/kernel/sunxi/uboot/README.md](../src/kernel/sunxi/uboot/README.md), [dm858-boot.md](dm858-boot.md)).

## The board

`src/kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts` describes the board on top of the SoC's `sun8i-r40.dtsi`, and its
comments give the reason for each value. The evidence is the stock system: its kernel log, its debugfs and registers,
read on a running meter, and its device tree. The stock calls the board `sun8iw11p1`.

| Part | Where | What shows it on the stock |
|---|---|---|
| Memory | 2 GiB at `0x40000000`, DDR3 at 480 MHz | the stock tree's `dram` node; four Samsung K4B4G0846E on the board |
| Processor | four cores, 720-1200 MHz on the PMIC's DCDC2 (1.04-1.32 V); the meter runs at 1200 MHz | the stock tree's `dvfs_table1`, and 1.32 V read on the running stock |
| Console | UART0 on PB22/PB23, 115200 8N1 | `ttyS0`; usual R40 wiring |
| Front-panel MCU (the keys, the power) | UART3 on PH0/PH1, `/dev/ttyS3` | `uart3: ttyS3 at MMIO 0x1c28c00`, `1c28c00.uart` on PH0/PH1 in its pinmux; the stock app opens `/dev/ttyS3` |
| eMMC | MMC2 on PC5-PC15, 8 bit, 3.3 V: `mmcblk0` | `sunxi-mmc 1c11000.sdmmc`; the partitions are in [dm858-storage.md](dm858-storage.md) |
| PMIC | AXP221s on I2C0, address `0x34`; its rails always on, at the stock's voltages | `axp221s`, chip id 0x6, on `twi0` (`1c2ac00`) |
| Real-time clock | Epson RX8010SJ on I2C2, address `0x32`: `rtc0` | `rtc-rx8010` on `i2c-2` ([components/RTC.md](components/RTC.md)) |
| Touch | FocalTech FT5422 on I2C3, address `0x38`, reset PB12, interrupt PI15 | `fts_ts`, chip `0x5422`, on `twi3` (`1c2b800`), GPIOs 44 and 271 |
| Cold junction | TI TMP275 on I2C4 (PI2/PI3, 200 kHz), address `0x48`, read from userspace | the daemon opens `/dev/i2c-4`; the tree enables `twi4` (`1c2c000`) and gives the sensor no node |
| Front end: HY3131 | SPI3 on PA5-PA8 through `spidev`; its supply is on while PE5 is high | `/dev/spidev3.0`; `ordinary_io_ctl.ko` drives GPIO 133 |
| Front end: relays | a 74HC595 shift register on PE8-PE10, driven from userspace through the GPIOs' sysfs | `sn74ahc.ko` ([dm858-595-map.md](dm858-595-map.md)) |
| Display | DE2, TCON-TOP, TCON-LCD0, MIPI DSI, the JD9365 panel | `lcd0`, below |
| Backlight | PWM0 on PB2, 25 kHz | `lcd_pwm_ch`, `lcd_pwm_freq` |
| Beeper | PWM6 on PB9, `/dev/ord_gpio_ctl` | `ordinary_io_ctl.ko` |
| Ethernet | the EMAC (`1c0b000`) on PH8-PH26, its PHY at MDIO address 0, the PHY's reset on PH13 | `sun4i-emac`, `phy_id=0x00000128` (Motorcomm YT8512B); the R40's other MAC, the GMAC, is not used |
| USB | EHCI and OHCI 1 and 2; the meter's port is on `ehci1`, its supply always on | `ehci`, `ohci` probe |

The SD controller (MMC0, `1c0f000`) is off: the stock probes it at every boot and gets no answer (`RTO`), as no card
slot is fitted. The generic timer's 24 MHz is in the device tree, as the stock loader does not set it, and the kernel
counts on the physical timer, as nothing sets the virtual counter's offset.

Allwinner's GPIO numbers, as the stock's drivers print them, count 32 to a bank from PA: 44 is PB12, 133 is PE5, 237 is
PH13, 271 is PI15.

## The stock's display and touch, from its device tree

The stock device tree is in U-Boot, in the area before the first partition (two FDT blobs; the one with
`model = "sun8iw11p1"` is the board). The decompiled tree is kept outside the repository, because it holds device
identifiers.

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

The R40 shares the A64's display parts: a TCON-LCD (at `0x01c71000` on the R40), and the DSI at `0x01ca0000` with its
D-PHY at `0x01ca1000`, the A64's addresses. The R40's clock unit has their clocks and resets. So mainline's drivers fit:
`sun4i_tcon`, `sun6i_mipi_dsi` and `phy-sun6i-mipi-dphy`. The `tcon_lcd0`, `dsi` and `dphy` nodes, which
`sun8i-r40.dtsi` lacks, are in the board's device tree, wired to the `tcon_top` endpoints it has. The whole path, what
else the R40 needed, and how to check it on the unit are in [dm858-display.md](dm858-display.md).

The stock tree gives `lcd_gpio_0`, `lcd_gpio_1` and `lcd_switch` no roles. The stock drives all three high, and so do
gpio-hogs in our device tree; the panel's driver toggles none of them.

Touch (`focaltech,fts`, I2C3, address `0x38`): reset `pio 1,12` (PB12), IRQ `pio 8,15` (PI15), 10 touch points,
display coordinates `0 0 1024 600`, no keys. It matches the GPIO numbers 44 and 271 of the driver's log.

RTC: `rigol,rtc-rx8010` on I2C2 at `0x32`. The chip is Epson's RX8010SJ
([its manual](datasheet/Epson_RX8010SJ_Application_Manual_ETM37E-08.pdf)); how the stock and ours use it and the
SoC's own RTC: [components/RTC.md](components/RTC.md).

Cold junction: TI's TMP275 ([its datasheet](datasheet/TI_TMP275_Datasheet_SBOS363F_EN.pdf)) on I2C4 at `0x48`, the
thermocouples' cold junction beside the input jacks. The stock daemon reads it through `/dev/i2c-4` (`CTempDrv`), and so
does ours, finding the bus under `1c2c000.i2c` (`src/app/hal/src/dm858/tmp275.rs`).

Pin cells: the stock's pio node has `#gpio-cells = 6`, so the first cell is the port (0 = PA, 1 = PB, ... 8 = PI).

## The panel: JD9365

The panel is a 7-inch 1024 x 600 one with a Jadard JD9365, the controller of the DHO900's panel too (the OOS project
notes its ID 93 65 04). The two units run it differently, and the DM858's own values are the ones that work on this
unit:

| | DM858 stock | DHO900 OOS |
|---|---|---|
| Pixel clock | 68 MHz | 68 MHz |
| Horizontal (active, back, front, sync) | 1024, 160, 150, 10 | 1024, 20, 20, 20 |
| Vertical (active, back, front, sync) | 600, 23, 11, 1 | 600, 10, 30, 4 |
| Frame rate | 79.7 Hz | 99 Hz |

So the DM858 uses the stock timings. The setup sequence is the DM858's own too: the stock kernel sends none, because the
stock loader (Rigol's U-Boot) sets the panel up before the kernel starts. A FEL boot or our own SPL never runs that
loader, so the panel's driver sends the loader's sequence from Linux. The DHO's sequence lights the panel as well, but
with the wrong gate-in-panel map. Details are in [dm858-display.md](dm858-display.md).

## Kernel configuration

`sunxi_defconfig` is the base. It enables the SoC, the eMMC, the UARTs, DRM, the watchdog, thermal, GPIO, SPI, the PMIC,
ext4, VFAT, the initramfs and devtmpfs. `src/kernel/sunxi/config.fragment` adds what is missing, with the reason beside
each option:

- USB storage (with the SCSI core it needs), and the drivers of USB Wi-Fi sticks and Ethernet adapters,
- the display path as modules, the R40's PWM, and the framebuffer console that shows the boot messages on the panel,
- the touch controller, the RX8010, and `spidev` and the GPIOs' sysfs for the front end,
- how the kernel starts: the device tree appended to it without the loader's ATAGs merged in, LZ4, no HYP stub,
- the restart into FEL.

The fragment is appended to `sunxi_defconfig` and resolved with `olddefconfig`, so the built config in
`out/base/config` is the authoritative one. No full config is checked in: it would be stale the moment the defconfig
or a dependency changes.

## USB network adapters

The kernel has drivers for these, and a module comes up when its adapter is plugged in. The throughputs were measured on
the unit, over its USB 2.0 port. The Realtek `rtw88` and `rtw89` drivers are the OOS project's, built from a newer
kernel beside ours; the others are the kernel's own.

| Wi-Fi stick | Driver | Measured |
|---|---|---|
| MT7921AU (Wi-Fi 6, 2.4/5 GHz) | `mt7921u` | ~250 Mbit/s on 5 GHz, ~90 Mbit/s on 2.4 GHz |
| RTL8851BU (Wi-Fi 6, 2.4/5 GHz) | `rtw89` | up to ~80 Mbit/s |
| RTL8821AU / RTL8811AU (2.4/5 GHz) | `rtw88` | ~20-30 Mbit/s |
| RTL8188EU (2.4 GHz, N150; also TP-Link's `2357:010c`) | `rtl8xxxu` | ~20 Mbit/s; against some Wi-Fi 6 mesh APs it associates but passes almost no data |
| RTL8188CUS / RTL8192CU (2.4 GHz; the Edimax EW-7811Un `7392:7811` and the like) | `rtl8xxxu` | not tried |

Several sticks on one hub without a supply of its own can be more than the port feeds: the MT7921AU starting its radio
took the whole hub off the bus every time with two other sticks powered beside it, some of the times with one, and
never alone. A stick that drops off like that three times in a minute stops Wi-Fi, so the hub stays up.

| Ethernet adapter | Driver | Measured |
|---|---|---|
| Realtek RTL8152 / RTL8153 / RTL8156 (10/100, 1G, 2.5G) | `r8152` | with an RTL8156: a 1G link, ~300 Mbit/s |
| ASIX AX88772 / AX88178, AX88179 | `asix`, `ax88179_178a` | not tried |
| Davicom DM9601, CoreChips SR9700 | `dm9601`, `sr9700` | not tried |
| the USB classes (CDC Ethernet, CDC NCM) | `cdc_ether`, `cdc_ncm` | not tried |

The meter's own socket is 100 Mbit/s, and its MAC comes from Rigol's `/rigol/data/mac.conf`, so a router sees the same
device as under the stock. An adapter keeps its own MAC, and gets another address.

## Still open

- **The Ethernet PHY's ID reads 0** (`phy_id` in `/sys/class/net/eth0/phydev/`) where the stock read `0x00000128`. The
  kernel takes it for an unknown PHY and runs it on the generic driver, which brings the link up at 100 Mbit/s, full
  duplex. Motorcomm's driver is not in the build (`CONFIG_MOTORCOMM_PHY`), so patch `0019`, which changes that driver,
  does nothing there.
- **The DRAM controller's timing and PHY values** differ from the stock's
  ([src/kernel/sunxi/uboot/README.md](../src/kernel/sunxi/uboot/README.md)).
