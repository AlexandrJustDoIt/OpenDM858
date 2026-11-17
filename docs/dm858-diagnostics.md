# DM858 display bring-up: diagnostics

This note records the current state of the display investigation and the exact
steps to reproduce it. It is deliberately separate from the build documents:
nothing here is flashed to the device, every boot is over FEL.

## Two display stacks — do not mix their register dumps

The working tree (`/home/alex/Rigol/dm858` in the bring-up setup) contains a
ported Allwinner `disp2` driver which is loaded from `/init` as `disp.ko`. The
kernel in this repository uses mainline DRM/sun4i. Both touch the same TCON,
TCON-TOP and DSI registers.

A dump taken from a mainline DRM probe therefore says nothing about what
`disp2` does a second later, and vice versa. The register dumper below is
implemented as a built-in kernel driver precisely to stay independent of both
stacks and to keep working even when `/init` is broken.

## Findings so far

1. **R40 DCLK gate is four bits, not one.** The BSP sets
   `tcon0_dclk_en = 0xf`, i.e. `GENMASK(31, 28)` in `TCON0_DCLK_REG`
   (`0x01c71044`). Mainline `sun4i_dclk.c` drives only `BIT(31)`. On the R40
   DSI this leaves the pixel-clock path gated: DSI is configured and in HS
   data mode (`INST = 0x300000`), but `DSI_FIFO = 0` and `TCON_GINT0` stays
   at `0`. Fix: `kernel/sunxi/patches/0007-r40-tcon-dclk.patch`. It adds a
   `dclk_gate_mask` quirk used by the DCLK `clk_ops`, set to `GENMASK(31, 28)`
   for `allwinner,sun8i-r40-tcon-lcd`. Other SoCs keep `BIT(31)`.
2. **The external initramfs is not being unpacked.** The UART log shows
   `Loading Ramdisk to 49f00000, end 4a000000 ... OK` followed by
   `Initramfs unpacking failed: invalid magic at start of compressed archive`.
   The file written over FEL must be a gzip-compressed newc cpio; check it on
   the host with:
   ```sh
   file kernel/sunxi/initramfs.cpio.gz
   gzip -t kernel/sunxi/initramfs.cpio.gz
   gzip -dc kernel/sunxi/initramfs.cpio.gz | cpio -t | head
   ```
   Also check the size in the U-Boot `bootcmd`: this repository has
   `bootz 0x42000000 0x44000000:0x612f4 0x43000000` in
   `kernel/sunxi/uboot/rigol_dm858_defconfig`, while the last boot reported a
   1 MiB ramdisk. A wrong size truncates or over-reads the image. The
   register dumper does not depend on fixing this; fixing it is a separate
   prerequisite for changing `/init`.
3. **The `замечание.txt` hypothesis is obsolete.** TCON-TOP reset deassert and
   the bus clock are already moved from `bind()` to `probe()` before
   `component_add()` by `0005-tcon-top-clocks.patch`.
4. **The TRI/BURST encoding matches the BSP.** `BURST_LINE = 0x2803f0`
   (line = 1008, sync = 40) and `BURST_DRQ = 0x3af01d3` (edge0 = 467,
   edge1 = 943) agree with both mainline `sun6i_mipi_dsi.c` and BSP
   `de_lcd.c`. Do not spend another cycle on that encoding yet.

## Register dumper (patch 0008)

`kernel/sunxi/patches/0008-dm858-regdump.patch` adds
`drivers/misc/rigol-dm858-regdump.c`, a built-in driver that ioremaps the four
display register blocks and prints them with the `DM858REG` prefix at boot and
after 2, 5, 10 and 20 seconds. Output goes to `pr_info()`, i.e. to the UART
console, with no user space and no initramfs involved.

Host prerequisites are installed once with `sudo kernel/sunxi/setup-host.sh`
(toolchain, `adb`, Docker, `sunxi-fel`, Rust target and serial-port access).
After it finishes, re-login once so `dialout`/`docker` group membership is
inherited.

Build and boot:

In this repository the patches are applied by `build.sh` in filename order, so
a normal build picks up both `0007` and `0008`.

The bring-up tree is different: it already contains the ported `disp2` driver
and, according to the last test report, its own copy of the DCLK fix inside
`0004-debug-display.patch`. **Do not blindly apply `0007` there.** Check the
source first:

```sh
grep -n "GENMASK(31, 28)\|dclk_gate_mask" \
    <working-tree>/kernel-source/drivers/gpu/drm/sun4i/sun4i_tcon_dclk.c
```

If it already uses `GENMASK(31, 28)`, skip `0007`. Otherwise apply it by hand
to that source tree. Apply `0008` directly to the source tree as well; a clean
`build.sh` would discard the `disp2` port:

```sh
cd <working-tree>/kernel-source
patch -p1 < /home/alex/Rigol/OpenDM/kernel/sunxi/patches/0008-dm858-regdump.patch
# rebuild with the working tree's own build script, then boot once over FEL
```

To try an alternative ramdisk without overwriting the working one, use the
path overrides in `fel-boot.sh`:

```sh
INITRAMFS=/tmp/opencode/debug.cpio.gz kernel/sunxi/fel-boot.sh
```

Capture the serial log (UART0, 115200) and filter it:

```sh
grep DM858REG /tmp/opencode/uart.log
```

A FEL session must stay in one `sunxi-fel` invocation. After boot the USB port
remains in staging-FEL state (`1f3a:efe8`); a **physical power-cycle** is
required before the next FEL boot.

## Registers to compare

| Address | Register | Expected / meaning |
|---|---|---|
| `0x01c71044` | TCON0 DCLK | high nibble `0xf` after patch 0007; only `0x8…` before it |
| `0x01c70020` | TCON-TOP GATE_SRC | bit 16 = 1 (TCON → DSI gate) |
| `0x01c7001c` | TCON-TOP PORT_SEL | `0` for DE0 → TCON0 |
| `0x01c71004` | TCON0 GINT0 | non-zero pending/enable bits when scanning; `0` means no scan |
| `0x01c71060` | TCON0 CPU_IF | `0x10010005` (DSI mode, TRI FIFO enabled, TRI enabled) |
| `0x01c71160` | TCON0 TRI0 | compare against BSP `tcon0_cpu_tri0` |
| `0x01c71164` | TCON0 TRI1 | compare against BSP `tcon0_cpu_tri1` |
| `0x01c71168` | TCON0 TRI2 | compare against BSP `tcon0_cpu_tri2` |
| `0x01ca02f0` | DSI debug INST | `0x300000` = instruction 3, HS data |
| `0x01ca02f4` | DSI debug FIFO | `0` = starved; must become non-zero |
| `0x01ca007c` | DSI TCON_DRQ | `0x10000000` |
| `0x01ca00f0` | DSI BURST_LINE | `0x2803f0` |
| `0x01ca00f4` | DSI BURST_DRQ | `0x3af01d3` |

Manual fallback from a shell with `devmem` (busybox or a small ARM build) if
patch 0008 cannot be added to the working tree:

```sh
for a in 0x01c71044 0x01c70020 0x01c7001c 0x01c71004 0x01c71060 \
         0x01c71160 0x01c71164 0x01c71168 0x01ca02f0 0x01ca02f4 \
         0x01ca007c 0x01ca00f0 0x01ca00f4; do
    printf '%s = ' "$a"
    devmem "$a" 32
done > /dev/ttyS0
```

Writing to `/dev/ttyS0` explicitly matters: the framebuffer console is exactly
what is being debugged, so output there may be invisible.

## Decision tree

- DCLK high nibble is `0x8`, not `0xf`: patch 0007 did not reach the build, or
  `disp2` rewrote the register. Check that the patch is applied in the actual
  working tree and look for a `writel()` to `0x01c71044` in `disp2`.
- DCLK is `0xf`, GATE_SRC bit 16 is set, but `DSI_FIFO = 0`: the TCON is not
  emitting pixels. Check GINT0 and the TRI words, and whether `disp2` and
  mainline DRM contest `TCON0_CPU_IF_REG`/TRI registers.
- `DSI_FIFO > 0` but the panel is still grey: the problem moved past the TCON —
  check DPHY lane state (`0x01ca1000` block), the JD9365 DCS init sequence and
  the PWM backlight.
