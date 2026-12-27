# U-Boot for the DM858

Mainline U-Boot 2026.10 for the Allwinner R40, based on `Bananapi_M2_Ultra_defconfig` (same SoC, 2 GiB DDR3, eMMC on
SDC2). The board tree (`sun8i-r40-rigol-dm858.dts`) enables only what U-Boot needs: the UART0 console, the eMMC (`mmc2`,
8 bit) and the AXP221s PMIC. The kernel has a device tree of its own, appended to its image.

On an installed meter it is the loader at sector 16 of the eMMC. Its SPL sets up the DRAM, reads the boot image in the
recovery slot and starts Linux by itself (a falcon boot, `patches/0001`). U-Boot proper runs when the SPL finds no good
image, when a `c` arrives on the console, and on a FEL boot. How a meter boots, and the installs:
[docs/dm858-boot.md](../../../../docs/dm858-boot.md).

Build:

```sh
src/kernel/sunxi/uboot/build.sh   # downloads the source if needed, builds in Docker, writes src/kernel/sunxi/uboot/out/
```

Output: `u-boot-sunxi-with-spl.bin` (SPL + U-Boot: the loader of the installs, at 8 KiB, and of a FEL boot) and
`u-boot.bin` (U-Boot only).

## What is set for this board

- **DRAM.** DDR3 at **480 MHz**, 2 GiB, as in the stock device tree (`dram` node, `dram_clk = 0x1e0`):
  `CONFIG_DRAM_CLK=480`. At the Banana Pi's 576 MHz the SPL hangs in the DRAM's set-up. Open: the timing delays
  (tpr0..tpr13) have not been compared with U-Boot's compile-time defaults, and the controller's timing and PHY
  registers differ from the stock's.
- **Memory bus.** `patches/0002` sets it as the stock's boot loader does, read on the meter's running stock: every
  master unlimited (all port configs 0, `bwcr` 0x0f, `mapr` 0) and the bus at 400 MHz (PLL_PERIPH0(2X) / 3). Mainline's
  R40 table limits every master in 1 µs windows, puts the CPU first and runs the bus at 300 MHz. Why it matters here:
  [docs/dm858-display.md](../../../../docs/dm858-display.md), Black screens.
- **Console.** U-Boot logs to UART0, 115200 8N1 (`ttyS0` in the stock kernel). Its pins are not exposed on the outside
  of the case, so a UART adapter on the debug header is needed to see the boot.
- **The stock system: this U-Boot cannot start it.** Its `bootcmd` tries when the flags ask for the stock
  (`boot_stock`), but the stock's kernel in p6 is a plain ARM `Image`, which `bootm` refuses ("Wrong Image Type"), and
  the device tree that kernel needs is inside the stock U-Boot. Only the stock loader starts the stock.

## FEL boot (nothing is installed)

The safe way to test the whole boot chain. `src/kernel/sunxi/fel-boot.sh` loads U-Boot, the kernel, the DTB and the
initramfs into DRAM over the Allwinner FEL USB mode and runs U-Boot. The loaders and the boot slots stay as they are,
and a power cycle boots what the eMMC holds. The system it starts keeps its settings in the data partition
(`/data/opendm858`); one made by `test-image.sh` writes nothing at all.

```sh
# 1. build everything
src/kernel/sunxi/uboot/build.sh                 # u-boot-sunxi-with-spl.bin
src/kernel/sunxi/build.sh                       # zImage + DTB
(cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)
src/kernel/sunxi/initramfs.sh                   # the initramfs, with opendm858 in it

# 2. enter FEL mode: connect USB, then over the network
adb shell reboot efex                       # the USB shows 1f3a:efe8

# 3. boot
src/kernel/sunxi/fel-boot.sh
```

The boot sequence: the SPL sets up the DRAM and returns to FEL; the script writes the kernel at `0x42000000`, the DTB at
`0x43000000`, the initramfs at `0x43400000` and a uEnv at `0x43100000` (U-Boot's standard addresses, `../layout.env`),
then runs U-Boot (`0x4a000000`). U-Boot's own `bootcmd` boots the image in the recovery slot (p10); started over FEL it
imports the uEnv, whose `bootcmd` runs `bootz` on the loaded images instead. Busybox init starts `opendm858`, which
draws the meter on the panel (`--display`, KMS). The boot console goes to the panel too (`console=tty0`) once the DRM
driver is up, and to UART0 throughout.
