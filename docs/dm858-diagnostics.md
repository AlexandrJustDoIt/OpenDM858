# DM858 display bring-up: diagnostics

This note records the current state of the display investigation and the exact
steps to reproduce it. It is deliberately separate from the build documents:
nothing here is flashed to the device, every boot is over FEL.

## Two display stacks — do not mix their register dumps

This repository contains both stacks:

- the ported Allwinner `disp2` fbdev driver (`kernel/sunxi/disp2-src/`, built as
  `disp.ko` from `CONFIG_DISP2_SUNXI=m`), which is the primary path and is
  loaded from `/init`;
- mainline DRM/sun4i, kept as an alternative.

The board DTS disables the mainline TCON/TCON-TOP/DSI/DPHY nodes and enables the
`disp2` nodes, so only `disp2` touches the registers in a normal build.

A dump taken from a mainline DRM probe says nothing about what `disp2` does a
second later, and vice versa. The register dumper below is implemented as a
built-in kernel driver precisely to stay independent of both stacks and to keep
working even when `/init` is broken.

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
   The file written over FEL must be a compressed newc cpio (zstd, or gzip);
   check it on the host with:
   ```sh
   file kernel/sunxi/initramfs.cpio.zst
   zstd -t kernel/sunxi/initramfs.cpio.zst
   zstd -dc kernel/sunxi/initramfs.cpio.zst | cpio -t | head
   ```
   Also check the size in the `bootz`. The initramfs now carries
   `opendm858`, busybox and the modules, so it no longer fits in 1 MiB;
   `fel-boot.sh` passes the exact size in the uEnv it loads
   (`bootz 0x42000000 0x43400000:<size> 0x43000000`), and the install image
   carries it in the DTB appended to the zImage. Declaring less than the
   archive truncates it. The register dumper does not depend on the
   initramfs.
3. **The `замечание.txt` hypothesis is obsolete.** TCON-TOP reset deassert and
   the bus clock are already moved from `bind()` to `probe()` before
   `component_add()` by `0005-tcon-top-clocks.patch`.
4. **The TRI/BURST encoding matches the BSP.** `BURST_LINE = 0x2803f0`
   (line = 1008, sync = 40) and `BURST_DRQ = 0x3af01d3` (edge0 = 467,
   edge1 = 943) agree with both mainline `sun6i_mipi_dsi.c` and BSP
   `de_lcd.c`. Do not spend another cycle on that encoding yet.
5. **The bring-up hang happens after `disp_mgr_enable()` starts the DE
   scanout, not inside one fixed register access.** With raw-UART0 markers the
   first `start_work` run reaches `disp_mgr_clk_enable` → `disp_mgr_apply` →
   `de_rtmx_set_dbuff_rdy` → `de_rtmx_update_regs` (every block) → the whole of
   `disp_mgr_sync`, and then dies a few instructions later (after
   `[sync:sp done]` / `[bsp_sp done 0,0,0]`, depending on the run). The exact
   stop point moves between boots, which points at a race on the live DE/AXI
   path, not at a single bad read.
6. **The liveness heartbeat must run on a CPU that is up.** Mainline
   `sun8i-r40.dtsi` describes four cores but no `enable-method` (on the R40 it
   comes from U-Boot's PSCI, which our secure-mode boot does not install), so
   before `patches/0015-r40-smp.patch` SMP brought up a single CPU
   (`smp: Brought up 1 node, 1 CPU`) and `add_timer_on(t, 1)` never fired.
   Every earlier "no `[hb]`, so the CPU is dead" reading was an artefact of
   that. Pinned to cpu0 the heartbeat prints normally; it still separates
   "spinning with IRQs on" from "IRQs off / bus hang". With the patch all four
   cores run (`smp: Brought up 1 node, 4 CPUs`).
7. **The DRM TCON/DSI bus gates are never enabled.** Mainline sun4i TCON/DSI
   are disabled in the board DTS, so `CLK_BUS_TCON_LCD0` (CCU `0x064` bit 26)
   and `CLK_BUS_MIPI_DSI` (CCU `0x060` bit 1) stay off while `disp2` pokes
   those register blocks. `disp_probe` now claims both (via `clock-names` in
   the DTS) and keeps them on. This did not move the hang, so it is not the
   cause, but leaving the gates off while reading the registers is wrong.
8. **Nothing sets the DE2 module clock.** `clk_get_rate(de)` is `0x47868c00`
   (1.2 GHz): the parent is `pll-periph0-2x` with the `/1` divider, because
   the BSP does not call `clk_set_rate()` and mainline U-Boot leaves it alone.
   Mainline's `sun8i_mixer` runs the R40 mixers at 297 MHz. `disp_mgr_clk_enable`
   now sets 300 MHz (1200/4, so the parent PLL is untouched) before enabling
   the clock. An overclocked DE is a plausible cause of the non-deterministic
   AXI hang.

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

`build.sh` applies `patches/*.patch` in filename order, copies `disp2-src/`
into the kernel tree and builds `zImage`, the DTB and the modules, so a normal
build picks up `0007` and `0008` together with `disp2`. After the first full
build, use the incremental loop:

```sh
kernel/sunxi/build-fast.sh
kernel/sunxi/initramfs.sh
kernel/sunxi/fel-boot.sh
```

`build-fast.sh` resets only the files the patches and the `disp2` copy touch,
re-applies them and rebuilds in the Docker volume.

To try an alternative ramdisk without overwriting the working one, use the
path overrides in `fel-boot.sh`:

```sh
INITRAMFS=/tmp/opencode/debug.cpio.gz kernel/sunxi/fel-boot.sh
```

Capture the serial log (UART0, 115200) and filter it:

```sh
kernel/sunxi/uart-capture.sh 90 /tmp/opendm858-uart.log   # start before the FEL boot
grep DM858REG /tmp/opendm858-uart.log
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

## 2026-11-17: живой DTB стока прочитан, гипотезы пересмотрены

Ключевое событие: вытащен живой DTB стокового Android-ядра (метод и все факты — в
`docs/dm858-stock-disp.md`). Это закрыло гадание по панели/тактам/GPIO.

Итоги:
- **DCS-init нужен, но его делает загрузчик.** Сток использует
  `lcd_driver_name = "default_lcd"` с ПУСТОЙ `LCD_panel_init`: init-последовательность
  панели в ядро не входит. В стоке панель поднимает boot0/U-Boot до старта ядра
  (отсюда BOOTLOGO.BMP в разделе `bootloader`). При загрузке через FEL загрузчик не
  выполняется, поэтому последовательность надо слать из Linux — см. раздел
  «2026-11-18: панель JD9365, init из Linux, сборка/загрузка» ниже.
  (Ранняя формулировка «DCS-init не нужен» была неверной.)
- **Питание/enable панели.** Сток держит в 1 линии `lcd_gpio_0=PA16`, `lcd_gpio_1=PA17`,
  `lcd_switch=PI5` (живой PA_CFG2/PA_DAT подтверждает). Раньше мы их не драйвили.
  Добавлены gpio-hogs PA16/PA17/PI5 (output-high); старый hog `lcd_switch` был сломан
  (2 ячейки вместо 3 в mainline `#gpio-cells=3`) и молча игнорировался.
- **Родитель тактов.** Сток: tcon-lcd0 ← pll-mipi (mux 4), pll-video0 свободен под
  DSI/tcon_top на 297 МГц. У нас был mux 0 (pll-video0) → драйвер загонял pll-video0
  в 408 МГц и портил общий pll-video0. В DTS добавлен `assigned-clock-parents`
  (tcon-lcd0 ← pll-mipi, id 142 ← 21).
- **Подсветка.** `lcd_bl_en` в стоке пуст → enable прошит аппаратно, яркость только
  PWM0/PB2. Убран `enable-gpios` (PA16) из pwm-backlight, чтобы не конфликтовать с hog.

Статус: правки в DTS внесены, DTS компилируется (dtc rc=0). Полный билд + FEL-тест
следующим шагом.

## 2026-11-17 (вечер): найдена корневая причина «TCON не сканирует»

После фикса родителя тактов (tcon-lcd0 ← pll-mipi, подтверждено `ccu110=0x84000000`,
`dsi_rate=148.5 МГц` совпадает с живым) регистры DSI/DPHY/базовые TCON совпадают с
живым эталоном. Оставшееся различие — `tcon0_cpu_tri1/2`:

- `tcon0_cpu_tri1.block_current_num` — живой счётчик строк сканирования: живой = 202
  (**сканирует**), наш = 0 (**не сканирует**).
- `tcon0_cpu_tri2.start_delay`: живой = 19077, наш = 11546.

Разбор `tcon0_cfg_mode_tri()`: `start_delay = (vt-y-9)*ht*de_clk_rate/dclk/8`.
Живой `de_clk_rate=297` → 19077. Наш — **1200 МГц** (дефолт pll-periph0-2x/1, т.к.
`config.de_freq` захвачен в `disp_mgr_clk_init` ДО выставления DE=300 МГц в
`disp_mgr_clk_enable`). Отсюда `start_delay = 77082 = 0x12D1A` — **переполняет
16-битное поле и обрезается до 0x2D1A = 11546**. Неверный `de_freq` ломает и
конфиг mixer/scaler → DE не выдаёт валидный кадр → TCON не сканирует.

Фикс: в `disp_mgr_clk_enable` после `clk_set_rate(300М)+enable` обновлять
`mgrp->cfg->config.de_freq = clk_get_rate(mgrp->clk)` (в apply оно копируется через
`memcpy(&data, mgrp->cfg, ...)` и попадает в `de_update_clk_rate`).

## 2026-11-18: панель JD9365, init из Linux, сборка/загрузка

Панель DM858 — та же 7″ 1024×600 **Jadard JD9365**, что и в DHO800/DHO900. Доказательства:

- Живой стоковый DTB (`docs/dm858-stock-disp.md`): 1024×600, 4 линии DSI, RGB888, video mode.
- OOS-дерево DHO900 (`kernel/dts/rk3399-rigol-dho900.dts`) содержит комментарий
  `/* The panel ID 93 65 04 makes this a Jadard JD9365. */` и полную `panel-init-sequence`
  (записи вида `data_type delay len payload`).
- Эта же последовательность дословно лежит в `patches/0002-panel-jd9365.patch`
  (mainline-драйвер `panel-rigol-jd9365.c`, `init_sequence[]`).

`lt070me05000` — **не** наша панель: это JDI 1200×1920 (её init задаёт column 0..1199 /
page 0..1919). Порт `lt070me05000.c` из BSP удалён, чтобы не путал.

**Кто инициализирует панель.** Стоковое ядро использует `default_lcd` с пустой
`LCD_panel_init` (проверено в вендорском BSP-дереве), т.е. DCS-init панели ядро не шлёт.
В стоке панель поднимает boot0/U-Boot (поэтому в разделе `bootloader` есть BOOTLOGO.BMP).
При цепочной загрузке через FEL загрузчик не выполняется → панель остаётся в sleep
(подсветка горит, изображения нет). Отсюда вывод: последовательность надо слать из Linux.

**Реализация в disp2.** `disp2-src/disp/lcd/jd9365_dm858.c` (панель `jd9365_dm858_panel`)
шлёт `init_sequence[]`, байт-в-байт равную DHO900-последовательности (988 байт, сверено
скриптом). Регистрация: `disp/Makefile`, `panels.c` (`panel_array[]`), `panels.h`
(`extern`), в DTS `lcd_driver_name = "jd9365_dm858"`. Порядок open-flow:
`LCD_power_on` → `LCD_panel_init` (DCS уходят в LP/command mode: `disp_al_lcd_cfg`/`dsi_cfg`
уже выставили `module_en`/`cmd_mode_en`) → `sunxi_lcd_tcon_enable` (DSI → video mode) →
`LCD_bl_open`. Линии PA16/PA17/PI5 держат gpio-хоги (output-high), драйвер панели их не
трогает.

**Две ошибки сборки/загрузки, найденные при этом** (обе чинили «изменение ничего не даёт»):

1. `build-fast.sh` не пересобирал initramfs, а FEL-загрузка берёт `disp.ko` именно из него.
   Новый `disp.ko` (01:15) при старом `initramfs.cpio.gz` (00:20) → загружался прежний
   драйвер, и лог совпадал с предыдущим прогоном до строки. Теперь `build-fast.sh` в конце
   вызывает `initramfs.sh`, а `fel-boot.sh` **отказывается** грузить дефолтный initramfs,
   если он старше `out/base/modules/disp.ko`.
2. `/init` (loader.c) писал диагностику в `stdout`, а последний `console=` в bootargs —
   `tty0` (панель), поэтому на UART0 сообщений лоадера не было вовсе. `/dev/ttyS0` в
   initramfs отсутствует (devtmpfs никто не монтирует). Теперь loader.c делает
   `mkdir("/dev"); mknod("/dev/ttyS0", …)` и пишет туда явно, плюс `fflush(stdout)`.

**Как воспроизвести:**

```sh
kernel/sunxi/build-fast.sh        # собирает Image, DTB, disp.ko и пересобирает initramfs
kernel/sunxi/fel-cycle.sh /tmp/opencode/uart.log   # Android → reboot efex → FEL boot + UART
```

`fel-cycle.sh` сам сбрасывает USB, если SoC застрял в stale-FEL; иначе нужен физический
power-cycle (Android → `adb reboot efex`).

**Результат (2026-11-18).** Панель **ожила**: после FEL-загрузки с `jd9365_dm858` на экране
виден текст fb-консоли (`console=tty0`), т.е. JD9365 вышла из sleep, DSI в video mode, TCON
сканирует и кадр доходит до панели. Осталась мелочь в лоадере: он не мог открыть `/dev/fb0`
(узла нет), поэтому цветные полосы не рисовались — добавлены `mknod /dev/fb0` и ожидание
enable-а (см. коммит про loader).

Открытый вопрос (не блокирует): в логе `lcd_clk_config` «clk real» даёт `dclk=101.2 МГц` при
запрошенных 68 МГц (делитель 4 вместо 6 при pll-mipi 404.7 МГц), а `dsi_rate` = 148.5 МГц
совпадает со стоком. Изображение читаемое; разобраться, если понадобится точный refresh.
