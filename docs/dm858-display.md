# DM858 display

The DM858's 7-inch 1024 x 600 panel runs on mainline Linux DRM:

```
DE2 mixer0 -> TCON-TOP -> TCON-LCD0 -> MIPI DSI (4 lanes, non-burst video) -> D-PHY -> JD9365 panel
                                                                              PWM0 -> backlight
```

Every setting below was checked against the registers of the stock firmware running on the unit, read with its
`sunxi_dump` interface (`echo start,end > /sys/class/sunxi_dump/dump; cat /sys/class/sunxi_dump/dump`), which reads
without writing anything.

## The pieces

- **Drivers**, modules from `src/kernel/sunxi/config.fragment`: `sun4i-drm`, `sun8i-mixer`, `sun8i_tcon_top`,
  `sun4i-tcon`, `sun6i_mipi_dsi`, `phy-sun6i-mipi-dphy` and `panel-rigol-jd9365`, with `drm_dma_helper` and
  `sun4i-frontend` as their dependencies.
- **Device tree** (`src/kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts`): the `tcon_lcd0`, `dsi` and `dphy` nodes the R40
  dtsi lacks, the panel on the DSI host with the backlight linked to it (it lights once the panel shows the video and
  goes dark when the display is blanked), the stock panel lines PA16/PA17/PI5 held high, and the clock parents the
  stock uses: tcon-lcd0 from pll-mipi, the DE from pll-de.
- **Init** (`src/kernel/sunxi/initramfs.sh`, rcS): resets the display blocks first, because the stock loader leaves the
  whole path running for its logo (the FEL boot and our own SPL leave it off, and the reset gives the driver the same
  state on every path), then loads the modules with `modprobe`. The DRM device binds once the DSI host with its panel,
  the TCONs and the mixer are all there.
- **Output** (`src/app/meter/src/kms.rs`): `opendm858 --display` is the DRM master. Slint draws into a frame of the
  display's own format (XRGB8888); the meter copies what changed into the one of its two KMS buffers that is not on
  screen (this frame's changes and the last one's, since that buffer is two frames old) and flips it in at the
  vblank: no tearing, and the console cannot draw over the meter. Before the meter starts, the DRM fbdev emulation
  (`/dev/fb0`) shows the boot console.
- **Pace** (`src/app/meter/src/live.rs`): the display paces the screen, not a timer. What the measurements change is
  shown on every 4th vblank (19.9 frames a second), counted from the vblank the last frame landed on (the flip event
  gives it): the frame is drawn a vblank after that, held, and flipped in just after the vblank before its slot, so
  frames that take 15 or 30 ms to draw land alike. What the user does (a touch, a key, the Remote UI) is drawn and shown
  at the next vblank, and the count starts again from there. A 50 ms timer instead put only about half the frames 4
  vblanks apart, the rest 3 to 9: a visible stutter.
- **The bar graph is not paced:** it shows the measurement's conversions, not its readings
  (`src/app/dmm/src/core/bar.rs`: between two frames the core keeps the newest, a value over an overload, in continuity
  the lowest - every contact the beeper hears reaches the bar). When its conversion changes, the loop draws the bar
  alone and flips it in at the next vblank, with a frame held for its slot if there is one, and never while a flip is on
  its way; the bar's own flips leave the count be.
- **The screen over the network** is the app's Remote UI (`http://<meter>/`, port 80, `src/app/meter/src/serve.rs`;
  anyone may watch, and *Remote control* - the curtain's tile, or *Network* in the settings - lets the browser use the
  meter): while a browser watches, the loop copies the rectangles each drawn frame changed from the app's own frame in
  RAM, and an encoder thread run-length encodes them and keeps them for a moment; the browser asks for everything after
  the frame it has and gets it as soon as a newer one is encoded. It gets the whole screen when it is new, or when what
  it missed is no longer kept or would be larger than the whole screen. Reading back the buffer on screen instead would
  be slow, as it is mapped write-combined (2.4 MB take about 65 ms, against about 4 ms from RAM).

## The panel

A Jadard JD9365 (panel ID 93 65 04), 4 DSI lanes, RGB888. The controller's
[datasheet](datasheet/Jadard_JD9365DA-H3_Datasheet_V0.01.pdf) (Jadard JD9365DA-H3, V0.01, 2020) has the standard
commands and the gamma structure (section 8), its [user guide](datasheet/Jadard_JD9365DA-H3_User_Guide_V0.00.pdf) the
register pages the setup sequence writes. How the panel renders the grey scale, what was wrong with it and the
measurements: [components/LCD.md](components/LCD.md).

**Setup sequence.** The stock kernel's `lcd0` uses `default_lcd`, whose panel init is empty: the stock loader (Rigol's
U-Boot) sets the panel up before the kernel starts, and a FEL boot or our own SPL never runs it. The loader keeps the
sequence as a table of entries `{ u32 command, u32 count, u8 parameters[64] }`: the JD9365 password (`E0 00`,
`E1 93`, `E2 65`, `E3 F8`), the registers of pages 0 to 4, then sleep-out, 200 ms, display-on, 5 ms and an end
marker. The panel driver (`src/kernel/sunxi/patches/0002-panel-jd9365.patch`) sends the same register writes in the same
order plus one of ours - colour enhancement off, page 3 `R01h` = `00h` ([components/LCD.md](components/LCD.md)) - then
sleep-out, and display-on 200 ms later once the video runs. The page 1 power, VCOM and gamma values of the sequence
never reach the panel: it reloads its factory OTP over them at sleep-out.

**The watch.** While the panel shows the video, its driver can ask it every `watch_ms` milliseconds whether it is
awake: over this link the JD9365 answers few reads, and none by the page selected (its ID and power mode read `00h`),
but the read of `11h` answers `01h` awake and `00h` asleep. The first answer after display-on is the reference;
another one, or no answer three times running, gets the setup and display-on again, a few seconds with one command a
frame. A panel that never answers is not watched. The DSI host sends these commands in the video's vertical blanking
(`0021`): one read is one frame about a millisecond longer, which does not show. The watch is off by default
(`watch_ms` 0): each look stops the video stream mid-transfer, and the panel reports every such stop as a malformed
packet (error report `1800h`: data type not recognised, virtual channel invalid). It is switched at run time -
`echo 2000 > /sys/module/panel_rigol_jd9365/parameters/watch_ms` on, `0` off. To try it, put the panel to sleep
with `echo 1 > /sys/module/panel_rigol_jd9365/parameters/test_sleep` while the watch is on: the screen goes dark and
comes back, and the kernel log says so.

**Black screens.** On one meter the picture went black at times while the backlight stayed on. Everything before the
glass kept working: the app drew, the video ran (the TCON's underflow flag stayed clear, and the panel's error reports
showed no damaged packet), and the panel was awake and answered reads. A display-on (DCS `29h`) alone brought the
picture back; one came back by itself after a few seconds, and one the moment a browser started fetching the meter's
screen again: a burst of memory traffic after a quiet spell. No read shows the state: the status addresses answer the
same with the display on and off, to DCS and generic reads alike. The watch's stops are not it: a black screen came with
the watch off. Two settings differed from the stock's, and both are now set as the stock sets them:

- **The TCON's line gap** (`0022`): `TRI0` block space 952, where mainline writes 951. A black screen still came with
  this one alone.
- **The memory bus** the display reads its frames over (`src/kernel/sunxi/uboot/patches/0002`): every master unlimited,
  the bus at 400 MHz. Mainline U-Boot limits every master's bandwidth in 1 µs windows, puts the CPU first and runs the
  bus at 300 MHz, from a table whose port names it calls probably wrong. The kernel keeps the DRAM controller's bus gate
  on, as the stock does (`0023`), so its registers read true and can be compared.

With both, none was seen in the first three days (2026-12-22 to 25, the meter running throughout). The cause is not
proven beyond that.

The sequence matters beyond waking the panel: another unit's JD9365 sequence (the DHO900's) also lights it, but the
picture flickers and looks washed out - with its own gate-in-panel map (page 2) and page 4 settings; its VCOM and gamma
do not reach the panel either.

**Timings**, the stock `lcd0` values (Allwinner's back porches include the sync):

| | value |
|---|---|
| Horizontal | 1024 active, 160 back porch with 10 sync, 1344 total |
| Vertical | 600 active, 23 back porch with 1 sync, 635 total |
| Pixel clock | 68.0625 MHz: pll-mipi at 408.375 MHz (297 MHz x 11 x 2 / 16), the TCON dclk a quarter of it |
| Frame rate | 79.75 Hz |
| DSI | non-burst video, TCON_DRQ 0x10000069 |

## What the R40 needs on top of mainline

The R40 shares this display IP with the A64, but mainline only has its TV TCONs. The patches in
`src/kernel/sunxi/patches/`:

| Patch | What | Why |
|---|---|---|
| `0001-r40-dsi` | R40 TCON-LCD and DSI compatibles | reuses the A83T/A64 quirks |
| `0002-panel-jd9365` | the panel driver | the stock loader's setup sequence plus colour enhancement off, the stock timings, two tuning parameters ([components/LCD.md](components/LCD.md)); the watch (off by default) that sends the setup again when the panel reads asleep |
| `0004-r40-dsi-video` | TCON trigger interface for DSI on the R40 | the TRI FIFO flush stays set until cleared (stock CPU_IF `0x10000005`); the start delay with the 297 MHz DE clock (stock TRI2 `0x4a85000a`); the frames are counted on the DSI's video vblank interrupt, as the TCON raises none in DSI mode; the DSI is enabled after its setup; the 4-lane `vblk` padding (stock 2) |
| `0005-tcon-top-clocks` | TCON-TOP gates registered at probe | the DSI's clock is one of them and is needed before the DRM device binds |
| `0006-r40-dphy-clock` | D-PHY at 148.5 MHz | the stock rate (pll-video / 2) |
| `0007-r40-tcon-dclk` | all four TCON0 DCLK gate bits | the R40 gates the DSI pixel clock with bits 31:28, not bit 31 alone |
| `0016-r40-tcon-lcd-keep-parent` | the TCON-LCD keeps its assigned parent | otherwise a rate request moves it onto pll-video0 and retunes that shared PLL |
| `0017-r40-dsi-bus-clock` | the DSI bus clock runs while the DSI does | mainline gates it between register accesses; without it the R40's DSI raises no vblank interrupt and never starts the TCON's frames (the TCON sends one line and stalls) |
| `0018-sunxi-ng-nkm-64bit-rate` | 64-bit rate arithmetic in the NKM clocks | `parent * n * k` overflows 32 bits: pll-mipi was set to 1018 MHz while reported as 404.7 MHz, and the panel ran at 200 Hz |
| `0020-sun4i-tcon-gamma-table` | the TCON-LCD's gamma table from the device tree | the panel's correction to gamma 2.2 at its own white (D65 and 7500 K tables beside it), loaded at probe and on through blanking ([components/LCD.md](components/LCD.md)) |
| `0021-sun6i-dsi-commands-in-blanking` | commands while the video runs | the video's instruction sequence never ends, so a command sent the usual way times out, aborts it and leaves the video stopped; the vblank interrupt, just after the last active line, stops it, sends the command (a short write or a one-byte read, after a read that takes the panel's report of the cut stream) in low power and starts a new frame |
| `0022-sun4i-tcon-dsi-block-space` | the TCON's line gap as Allwinner's driver writes it | mainline writes the block space less one, as it does the block size: 951 (`TRI0` `0x03b703ff`) where the stock writes 952 (`0x03b803ff`) |

One stock setting is left out on purpose: the stock sets bit 12 of the mixer's GLB_CTL (`rtwb_port`, the write-back
port), which the display output does not need.

## Checking it on the unit

| Check | Expected |
|---|---|
| `cat /proc/fb` | `0 sun4i-drmdrmfb` |
| `ls /dev/dri` | `card1` is the display (`card0` and `renderD128` are the Mali GPU) |
| `1ca0000.dsi` in `/proc/interrupts` | grows by 80 a second: one DSI vblank a frame |
| `devmem 0x01c71164` (TCON TRI1) | the upper half (the current line) changes between reads |
| `devmem 0x01c20040` (pll-mipi) | `0x90C00A1F`: the stock `0x80C00A1F` with the lock bit |
| `devmem 0x01c20110` (tcon-lcd0 clock) | `0x84000000`: from pll-mipi |
| `devmem 0x01c71060` (TCON CPU_IF) | `0x10000005` |
| `devmem 0x01ca007c` (DSI TCON_DRQ) | `0x10000069` |

`src/kernel/sunxi/kmsflip.c` checks the KMS side with no library: it finds the connector and its mode, then page-flips
between two buffers on every frame (a white bar sweeps across colour bars) and reports how far the vblank counter
stepped between the flip events. Every flip should land one vblank after the last, at 79.75 Hz:

```sh
arm-linux-gnueabihf-gcc -O2 -static -o /tmp/kmsflip src/kernel/sunxi/kmsflip.c
ssh root@<meter> 'cat > /tmp/kmsflip && chmod +x /tmp/kmsflip' < /tmp/kmsflip
ssh root@<meter> /tmp/kmsflip 400
```

Only one program drives the panel: stop the meter first (`killall opendm858`). After kmsflip the panel shows the
console until the meter runs again.
