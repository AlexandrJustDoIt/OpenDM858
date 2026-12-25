# U-Boot for the DM858

Mainline U-Boot 2026.10 for the Allwinner R40, based on `Bananapi_M2_Ultra_defconfig` (same SoC, 2 GiB DDR3, eMMC on
SDC2). The board tree (`sun8i-r40-rigol-dm858.dts`) enables only what U-Boot needs: UART0 debug console, the eMMC
(`mmc2`, 8 bit) and the AXP221s PMIC. The kernel DTB is separate and appended to the kernel image.

Build:

```sh
kernel/sunxi/uboot/build.sh      # downloads the source if needed, builds in Docker, writes kernel/sunxi/uboot/out/
```

Output: `u-boot-sunxi-with-spl.bin` (SPL + U-Boot, for FEL or an 8 KiB install) and `u-boot.bin` (U-Boot only).

Open questions before it can boot the DM858:

- **DRAM parameters.** Read from the stock device tree (`dram` node): DDR3, **480 MHz** (`dram_clk = 0x1e0`), 2 GiB.
  `CONFIG_DRAM_CLK=480`. The first FEL test with the Bananapi 576 MHz value hung the SPL in DRAM init; the clock is the
  fix, but the timing delays (tpr0..tpr13) have not been compared against U-Boot's compile-time defaults yet: the
  controller's timing and PHY registers still differ from the stock's.
- **Memory bus.** `patches/0002` sets it as the stock's boot loader does, read on the meter's running stock: every
  master unlimited (all port configs 0, `bwcr` 0x0f, `mapr` 0) and the bus at 400 MHz (PLL_PERIPH0(2X) / 3). Mainline's
  R40 table limited every master in 1 µs windows, put the CPU first and ran the bus at 300 MHz.
- **Boot path.** Nothing is written yet. The safe first test is FEL over USB (the R40 boot ROM, entered via
  `reboot efex` on the stock system), which needs a USB connection and `sunxi-fel`. Writing to the eMMC at 8 KiB needs
  the full stock backup and a recovery plan.
- **Console.** U-Boot logs to UART0 (the debug console, `ttyS0` in the stock kernel). Its pins are not exposed on the
  outside of the case, so a UART adapter on the debug header is needed to see the boot.

## FEL boot (no write to the eMMC)

The safe way to test the whole boot chain. `kernel/sunxi/fel-boot.sh` loads U-Boot, the kernel, the DTB and the
initramfs into DRAM over the Allwinner FEL USB mode and runs U-Boot; a power-cycle returns the stock Android. Nothing is
written to the device.

```sh
# 1. build everything
kernel/sunxi/uboot/build.sh                 # u-boot-sunxi-with-spl.bin
kernel/sunxi/build.sh                       # Image + DTB
(cd src/meter && cargo build --release --target armv7-unknown-linux-musleabihf)
kernel/sunxi/initramfs.sh                   # opendm858 as /init

# 2. enter FEL mode: connect USB, then over the network
adb shell reboot efex                       # the USB shows 1f3a:efe8

# 3. boot
kernel/sunxi/fel-boot.sh
```

The boot sequence: SPL inits DRAM (DDR3, 480 MHz) and returns to FEL; the script writes the kernel at `0x42000000`, the
DTB at `0x43000000`, the initramfs at `0x43400000` and a uEnv at `0x43100000` (U-Boot's standard addresses,
`../layout.env`), then runs U-Boot (`0x4a000000`).
U-Boot's own `bootcmd` boots the eMMC (p10, else the stock p6); started over FEL it imports the uEnv, whose `bootcmd`
runs `bootz` on the loaded images instead (`rdinit=/init`).
`opendm858` runs as init and draws the meter on the panel (`--display`, KMS); the boot console also goes to
the panel (`console=tty0`) once the DRM driver is up, and to UART0 throughout.
