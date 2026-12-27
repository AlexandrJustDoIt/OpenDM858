# Performance

The core figures of OpenDM858 on the DM858 itself: boot, screen drawing, CPU load, temperature, memory and size.
Each table says when, on which build and how it was measured, so it can be measured again after a change. Add new
figures the same way, and keep the old ones while they are worth comparing against.

The unit: Allwinner A40i-H (mainline R40), four Cortex-A7 cores at 1200 MHz, 2 GB RAM, a 1024 x 600 panel at 79.75 Hz
whose frames are flipped in at the vblank ([dm858-display.md](dm858-display.md)), Linux 6.12. A figure taken on another
set-up says so: on cpu0 alone ([Cores](#cores)), at 1008 MHz or a speed that followed the load
([CPU speed](#cpu-speed)), on a framebuffer without flips. Temperatures are in degrees Celsius.

## Boot

From [dm858-boot.md](dm858-boot.md) (UART timestamps, our SPL in Falcon mode):

| Step | Time |
|---|---|
| reset to SPL | 0.6 s |
| SPL to "Starting kernel" | 0.9 s |
| kernel, initramfs and app | 2.3 s |
| **UI on the panel** | **~3.9 s** (the stock loader took ~10 s) |

From the power switch to the UI it is about 6 s, measured on the meter (2026-12-03).

The app's own start, from the process start to its first frame on the panel (2026-12-08, the
`first frame N ms after start` line of `--live`): 0.59 s with the hand-drawn screen, 0.56 s with Slint. With the CPU
speed scaling it took 0.85-0.92 s, and 0.59-0.65 s once the governor changes the speed at most every 20 ms (see CPU
speed).

## Drawing the screen

2026-12-08, `feature/slint-ui-core`, ARMv7 release build run from `/tmp` with the real front end: `--live --fb
/dev/fb0 --device /dev/spidev0.0 --actuate-hy3131 --actuate-595`, DCV, AUTO (100 mV), Medium rate, open leads.
The reading is noise, so the value, the bar graph and the trend change every frame, and the trend is a noisy trace
across the whole grid: a worst case for the trend. One core. Figures from `OPEN_DM_UI_STATS=1` once the trace has
filled the grid (after 80 s); a range is the spread of several 5 s windows.

| | Hand-drawn (`screen.rs`) | Slint, trace as a Slint `Path` | Slint (`--ui slint`) |
|---|---|---|---|
| Frames in 5 s (all changed) | 98 | 75-87 | 99 |
| Draw, average | 31-37 ms | 53-56 ms | 12-13 ms |
| Draw, worst | 64-76 ms | 92-107 ms | 22-40 ms |
| With the copy to the framebuffer | 34-40 ms | 55-58 ms | 13-14 ms |
| Pixels drawn a frame | 614 400 (all) | ~360 000 | ~220 000 |
| **CPU load** | **69-79 %** | 91-94 % | **34-37 %** |

- "Draw" is rendering into the kept frame; "with the copy" adds copying the changed parts into both framebuffers
  (two buffers, three bytes a pixel). CPU load is the process's CPU time over the window's wall time (`getrusage`).
- 2026-12-09, the same command on the mainline DRM framebuffer (one buffer, XRGB8888, mapped write-combined; see
  [dm858-display.md](dm858-display.md)): Slint 15-16 ms a frame, 18-19 ms with the copy, 47-50 % CPU at
  ~220 000 pixels a frame. The copy turns each changed pixel into four bytes, written a word at a time.
- 2026-12-09, `--live --display` (KMS: Slint draws XRGB8888, the changes are copied into the back one of two scanout
  buffers and flipped in at the vblank): Slint 15.5 ms a frame, 17.6 ms with the copy and the flip, 49-50 % CPU at
  ~220 000 pixels a frame.
- 2026-12-10, the same with browsers on the Remote UI. The loop copies the changed pixels, 1.4-2.2 ms a frame for
  ~220 000 pixels; an encoder thread run-length encodes them and the answers are deflated. With one, two or three
  browsers the draw stays 15-17 ms, its worst 28-33 ms and always on the CPU; every browser gets all 20 frames a
  second, 16-22 KB each; the process takes 79-95 % CPU. Encoding the whole screen as PNG instead took 50 ms a frame.
- The hand-drawn screen draws and copies the whole screen every frame. Slint redraws only what changed.
- 2026-12-10, what a new reading redraws (`--ui-bench`, the simulated input; the same on any machine): of the
  ~220 000 pixels, 192 616 were the value, the function and range in the left column, the unit and the bar graph,
  merged into one band (a new reading set the struct that holds them all), for 6 000-9 000 pixels that changed.
  With the value a model of cells and the bar graph a model of segments, a new reading redraws 29 000-50 000
  pixels: the digits that changed and the segments that changed. A frame where the trend takes a sample adds its
  image, 596 x 213 = 126 948 pixels, while ~20 changed: the trend's image is drawn whole.
- The middle column is why the trend's grid and trace are drawn in `src/app/meter/src/ui/plot.rs`: Slint's software
  renderer rasterizes a path's whole outline again whenever any part of it is redrawn, and a noisy trace of ~600
  points cost ~35 ms a frame. With a short trace (the first seconds) the same build drew in ~20 ms at 51-63 %.
- The Slint spike with a constant simulated input (`--input 0.0123`, only the trend's slow changes) ran at about
  6 % CPU.

### The main screen

2026-12-12, `feature/main-screen` beside `develop` (390749f): both as ARMv7 release builds run from `/tmp` on one RAM
boot (the test image, the CPU at 1200 MHz), `--live --display` with the real front end, DCV, AUTO (100 mV), open
leads, a browser on the Remote UI all along. `OPEN_DM_UI_STATS=1`, three 5 s windows from 80 s after the start (the
trend full), then three at Fast and three at Slow; the new screen's other views after that. With the leads open the
reading stays within a count, so the digits and the bar stand still and the trend is what is drawn.

| | The screen before | The main screen |
|---|---|---|
| Trend, Medium: frames in 5 s | 57-100 | 50-53 |
| draw, average | 7.0-8.6 ms | 9.9-10.6 ms |
| pixels a frame | 109 000-114 000 | 125 000-131 000 |
| **CPU load** | **20-30 %** | **25 %** |
| Trend, Fast: CPU load | 31-33 % | 28-29 % |
| Trend, Slow: CPU load | 25-26 % | 27-28 % |
| Histogram, Medium: CPU load | | 14-16 % |
| Statistics, Medium: CPU load | | 13 % |

The new screen draws a chart nearly half again as wide, the specification beside the value and the marks beside the
chart, at the load the screen before it had. How it got there, each step measured the same way:

| Build of the main screen | Trend at Medium | at Fast | at Slow |
|---|---|---|---|
| the charts as images, the bar's fill one rectangle | 54 % | 72 % | 61 % |
| the bar's fill in tiles, its ends on whole pixels | 33-34 % | 41-42 % | 37 % |
| the charts under the items, the section at its own pace, the icons from a sheet | 25 % | 28-29 % | 27-28 % |

- **Every drawing walks the whole screen,** whatever it then draws: 2.1 ms on the meter for a bar that moved a pixel
  (2.4 ms before the icons left the screen: they were 13 paths and the items around them). The first build drew the
  bar 80 times a second for moves of less than a pixel, which was much of its 54 %. In the next its ends sat on whole
  pixels and its fill was tiles, so a real move drew the tile the end was in; a move was still a drawing (below).
- **A chart as an image of the screen** cost 13.2 ms each time the readings moved a column: 3.3 ms to draw it, and
  the rest for Slint to clear its place, cover that with the panel and blend the image in. Drawn into the pixels
  under the screen's items it costs 8.9 ms (the histogram 10.1 ms, now 5.5 ms): [ui.md](ui.md) says how.
- **The section's own pace** (ten drawings a second) halves what a chart costs at Fast, where every frame brought
  readings, and takes the column steps between two readings off Medium and Slow.

`--ui-bench` on the meter (beside the running app, so on a second core), the simulated input: every frame a new
reading, with the digits, the bar and the chart all changing.

| | The screen before | The main screen |
|---|---|---|
| a whole frame, 614 400 pixels | 19.0 ms | 17.6 ms |
| a reading change | 12.2 ms, 183 603 pixels | 16.9 ms, 173 527 pixels |
| of it: the reading, 30 112 pixels | | 5.5 ms |
| the bar graph, 507 pixels | | 2.3 ms |
| the section with the trend, 132 329 pixels | | 9.2 ms (3.4 ms to set it, the chart's drawing with that; 5.8 ms for Slint) |
| the section alone: trend | | 8.9 ms |
| histogram | | 5.5 ms |
| statistics | | 8.1 ms |
| the 2ND (off: its frame alone) | | 3.0 ms |

A frame where everything changes costs the new screen more: three drawings where there was one (a part of the screen
each, so their changes are not merged across the screen between them), larger digits, and more text. The running
meter does not pay that at every frame: the reading changes with the readings, the section ten times a second.

Memory, the same runs (`VmRSS` / `VmHWM`): 22.8 / 25.0 MB before, 22.3 / 28.2 MB now.

### The bar graph's track

2026-12-12, the last build above beside one whose bar graph's track is no item of the screen (`ui.md`), the same way:
ARMv7 release builds from `/tmp` on one RAM boot. The bar follows every conversion, and with open leads no conversion
moves it, so the runs above do not show what a moving bar costs. Here the app ran on its simulated front end (`--live
--display` without `--device`; `sim profile dm858`, `input 0.05`, `noise 0.005`: each conversion some two pixels of the
bar off the last, so the bar moves at nearly every refresh of the panel). The simulated meter converts as fast as it is
asked and takes a core's time doing so: the CPU loads are for comparing the two builds, not the real meter's.

| The bar moving at every conversion | Its track items of the screen | Its track copied into the frame |
|---|---|---|
| Medium: frames in 5 s | 328-332 | 338-339 |
| draw, average over all frames | 5.4-5.5 ms | 2.9-3.0 ms |
| CPU load | 69-71 % | 57-58 % |
| Fast: draw, average | 5.5-5.6 ms | 3.1-3.2 ms |
| CPU load | 72-74 % | 63-64 % |
| A steady input, Medium: CPU load | 38 % | 38 % |

Two thirds of those frames are the bar's own, between the paced ones: 2.1 ms each for the screen's walk over its
items, and now the copy of a few columns. Some 2.5 ms a frame at 67 frames a second is a sixth of a core, of which
the simulated meter took a part for itself (410 readings a second before, 525 after).

`--ui-bench` on the meter, beside the running app:

| | Its track items of the screen | Its track copied into the frame |
|---|---|---|
| the bar graph: set | 0.15 ms | 0.14 ms |
| drawn | 2.13 ms, 507 pixels | 0.02 ms, 147 pixels |
| a reading change | 17.1 ms | 14.5 ms |
| of it: the reading drawn | 5.3 ms | 5.0 ms |
| the section drawn | 5.8 ms | 5.4 ms |
| the section alone: trend | 9.2 ms | 8.8 ms |
| histogram | 5.6 ms | 5.3 ms |
| statistics | 8.2 ms | 7.8 ms |
| a whole frame | 17.9 ms | 17.7 ms |

Every drawing of the screen is some 0.3 ms shorter as well: the track was thirty items (its fill alone twenty-four
tiles) that each walk went over. On the real front end with open leads the load is as before, 24-25 % at Medium.

### The curtain

2026-12-12, the curtain's build (`ui.md`, "The curtain"), an ARMv7 release build from `/tmp` on one RAM boot:
`--ui-bench` on the meter with the app stopped for it, then the app on the real front end (DCV, Medium, open leads,
the trend on show).

| `--ui-bench` on the meter | Time | Drawn |
|---|---|---|
| a whole frame of the main screen | 17.5 ms | 614 400 pixels |
| a whole frame with the curtain open | 15.3 ms | 614 400 |
| the curtain opens, in one step | 25.5 ms | 540 672 |
| it closes, in one step | 21.3 ms | 540 672 |
| another pane in the messages' place | 11.8 ms | 170 932 |
| a new reading under the open curtain | 0.2 ms | none |
| the sheet under a finger, a frame of it | 6.0 ms (4.0-7.6 by where its edge is) | some 100 000 |
| the frame in which its edge passes the reading | 10 ms | |
| the frame in which it gets all the way down | 16 ms | |

- **Opening costs more than a whole frame of it** because the sheet's items are made in that frame: they are
  there only while any of the sheet is in sight, so the screen's walk - a part of every drawing - stays as short as
  it was.
- **A frame of the sheet under a finger is half a refresh** (12.5 ms). It was not at first. Cut by one clipped
  rectangle that grew with the finger, every step drew some 500 000 pixels - the whole sheet and the screen under
  it (on a PC as long as a whole frame; that build was not timed on the meter). Each thing on the sheet cut by
  itself, a step draws the strip its edge is passing (`ui.md`, "Drawing only what changed"). The reading, the
  section and the bar keep their own frames under it, so the running app shows fewer of the sheet's than the panel
  could (below).
- **Open, it costs next to nothing:** the reading and the section are not drawn, the section is not worked out,
  and the bar graph has no frames of its own. Before the section was left out a frame under the open curtain took
  4.0 ms with nothing drawn - the trend's chart was still being set.

The running app, with a signal that moves the bar at nearly every refresh: a function generator's 0.2 Hz sine of
150 mV peak to peak on the 100 mV range, Medium, the trend on show (the loop's own CPU time, of one core).

| | Frames in 5 s | Draw, average | The app |
|---|---|---|---|
| the curtain shut | 345 | 2.7 ms | 41 % |
| open | none but what changes on it | | 7 % |
| its sheet held half way down, still | 50 (the reading's and the section's) | | 36 % |
| the finger moving it up and down without a stop | 187 | 11 ms | 88 % |

- Open, the meter measures and beeps as ever and draws nothing: a sixth of the load.
- Held half way down the sheet lies over the bar graph, whose track is then painted into its band and not drawn
  (before that every conversion walked the screen for a bar nobody saw: 58 %).
- Pulled without a stop the loop is busy: each step is a frame of the sheet, the bar's and the paced frames go on
  between them, and the finger here crossed the reading's foot twice a second, where the reading comes and goes.
  It still shows some 37 frames a second.

A log to a USB stick (behind a hub, FAT), at Fast with the same sine: 6 406 readings in 160 s, a row for each -
their numbers without a gap, 25.00 ms apart (24.90 to 25.00), none later - and the file growing every second. The
app's load at Fast with the log running is 46 % of a core, where Medium without one took 41 % (Fast without a log
was not timed). A log that runs is closed by EJECT: what the message says it holds (435 readings) is what a second
mount of the stick finds.

Touches for all of it were played into the panel's input device at the panel's own rate, a report every 10 ms
(`/dev/input/event1`: a tap, a pull, a flick are then what a finger's are): every tile and pane, the lock and its
hold, pulls let go either side of the middle, flicks both ways, the keys under the open sheet.

### The trend over hours

2026-12-13, `--ui-bench` on the meter (ARMv7 release builds from `/tmp`, the app stopped): six hours of readings at
Fast - 864 011 of the memory's million - from a simulated DM858 on its 1 V range, in stretches of noise of a
hundred-thousandth of the range and of a tenth of it in turn; then the spans over them. Set is the section's
properties with its chart drawn; Slint's drawing of it comes on top, 7-14 ms either way. The same bench and readings,
the columns built from each reading of the span and from blocks:

| Set | each reading | from blocks |
|---|---|---|
| 10 s to 4 h | 271 ms | 16 ms |
| 4 h to All | 399 ms | 12 ms |
| All to 10 s | 4.0 ms | 4.4 ms |
| a pinch through every span, its nine frames | 817 ms | 91 ms |
| 4 h, a pan of 20 columns, a frame | 10.5 ms | 4.4 ms |
| 4 h, a zoom, a frame | 3.8 ms | 3.9 ms |

A chart built anew read every reading of its span: a third of a second for hours at Fast, and a pinch through the
spans one of those at every step. Its columns now come from the memory in blocks of 16, 256 and 4096 readings, kept
as the readings come (`src/app/dmm/src/core/columns.rs`, `Blocks`): a span of hours is set in about what a span of
seconds is, and a pan over hours costs what one over a minute does. A smooth pinch from 4 h - columns of another width
at every frame, the span 5 % shorter each - is set in 16 ms and drawn in 8 ms a frame over the same readings: some 40
frames a second.

Fingers on the trend - a pan or a zoom at every frame - are set in 5.0-5.5 ms on the meter (`--ui-bench`, the trend
over a minute; 4.4-5.0 ms over 4 h): the columns, and the chart drawn into its band with its labels - the scale's
values, the times, the strip's ([ui.md](ui.md), "Nor are the trend's labels"). They are brought to the screen in
4.6-4.9 ms, the band copied into the frame; the bench's pans step back and forth at the live edge, so LIVE and the
count beside it come and go at every frame, a drawing of the screen each time. With the labels as items of the
screen, which Slint laid out and drew again as they moved, the same frames were set in 3.9-4.9 ms and drawn in
6.4-9.2 ms. Played into the panel at its own rate after 8 minutes of readings - a pinch up and down, across and on a
slant, two fingers and one dragged across, a pinch while panning and a turn, 12 s each - the running app draws 72-76
frames a second, 6.0-7.8 ms each, where it drew 54-69 at 8.2-12.1 ms with the labels as items, at 110-140 % of a core
either way with a browser watching the remote screen (untouched: 1.3-2.2 ms a frame, 25-45 %).

## Temperature

2026-12-08, the same runs as above, the SoC sensor (`/sys/class/thermal/thermal_zone0/temp`, `cpu0-thermal`)
read every 10 s, room air, the meter closed on the bench.

| Phase | At the start | Settled |
|---|---|---|
| Hand-drawn, 8 min | 61.1 | 63.2-63.4 (after ~5 min) |
| Slint, 8 min | 63.2 | 58.2-58.5 (after ~3 min) |
| Hand-drawn again (stopped after 1 min) | 58.5 | 60.2 after 1 min, rising |

**Slint runs the SoC about 5 degrees cooler**, from roughly half the CPU load.

## Memory

2026-12-08, `/proc/PID/status` of the running app, of 2 GB:

| | Hand-drawn (the installed build) | Slint (`feature/slint-ui-core`) |
|---|---|---|
| Resident (`VmRSS`) | 5.0 MB | 8.1 MB |
| Peak (`VmHWM`) | 18.4 MB | 21.6 MB |

## Size

2026-12-08, `meter` built with `cargo build --release --target armv7-unknown-linux-musleabihf` (static musl, LTO):

| | `develop` (4e08151) | `feature/slint-ui-core` | `feature/slint-ui-default` (2026-12-09) |
|---|---|---|---|
| `opendm858` | 10.1 MB | 19.5 MB (18.2 MB stripped) | 10.6 MB (9.3 MB stripped) |
| the same, `zstd -19` (as the initramfs carries it) | 0.94 MB | 5.1 MB | 4.6 MB |

- The first two binaries embed the hand-drawn screen's 9.1 MB font atlas, which compresses to little; it went with
  that screen (`feature/slint-ui-default`). The rest of the growth is Slint with its text stack and the embedded
  TrueType fonts (Roboto and DSEG7, about 0.7 MB).
- The element debug info that the scripts' `press` needs costs 8 KB.
- The boot image (the p10 slot holds 32 MiB): zImage 6.8 MB, initramfs 2.5 MB with the `develop` binary (about
  6.7 MB with Slint), DTB 29 KB: about 13.6 MB with Slint. Measured with `feature/slint-ui-default`'s app: initramfs
  6.3 MB, so 13.1 MB in all; `mkbootimg.py` prints what the 32 MiB slot leaves at every build. Every boot
  unpacks exactly the archive: its range is written into the DTB appended to the zImage (dm858-boot.md).

## Cores

Without `src/kernel/sunxi/patches/0015-r40-smp.patch` only cpu0 runs, and the boot's figures and those of 2026-12-08
above (drawing, temperature, memory) were taken so. The R40's device tree describes four cores without an
`enable-method`: on this SoC mainline expects U-Boot's PSCI, which U-Boot installs only when it starts the kernel in
non-secure mode, and ours starts in secure mode on both paths. The patch powers the cores up from the kernel instead.

2026-12-08, RAM boot over FEL (`feature/r40-smp`), the installed app running beside a load test: one busy loop
pinned to each core (`taskset 1/2/4/8`) for 60 s.

| | |
|---|---|
| Cores up | 4 (`smp: Brought up 1 node, 4 CPUs`, `/sys/devices/system/cpu/online` is `0-3`) |
| Load on each core | 99-100 % |
| SoC temperature | 55 to 71.1 in 60 s, still rising ~1 a 10 s; back to 62.8 a minute after |
| Clocks | kernel time read on cpu 0, 1, 2, 3 in turn only increases (20 reads); the meter's clock advanced 60.1 s while the host's advanced 60.4 s (ssh included) |
| The app, idle cores | its load spreads over cores 1-3; cpu0 stays almost idle |

- With all cores busy the SoC heads for the 80 degree passive trip point. Without cpufreq nothing could throttle
  it, only the critical trip (115) by shutting down; with it the kernel slows the CPU at 80 (see CPU speed).
- The kernel counts on the physical timer (`arm,cpu-registers-not-fw-configured`, as no firmware sets the counter
  offset of the cores). The vDSO reads the virtual counter, so it steps aside: `clock_gettime` is a system call
  instead of a read in user space (not measured yet).

## CPU speed

The kernel can set the CPU's speed and voltage by the load: cpufreq-dt, the schedutil governor, one policy for the
four cores. The init script runs the CPU at one speed instead, its highest:
[components/CPUFreq.md](components/CPUFreq.md) says why. The measurements below are with scaling on. The speeds are
mainline's R40 table (`sun8i-r40-cpu-opp.dtsi`, 720, 912, 1008, 1104 and 1200 MHz). The voltages are the stock
firmware's for this chip (1.04, 1.14, 1.18, 1.26 and 1.32 V), 20-40 mV above mainline's: the board DTS says why.
Before, the CPU ran at the SPL's 1008 MHz and the rail stayed at 1.32 V, the stock voltage for 1200 MHz.

2026-12-08, RAM boot over FEL, the app at 20 readings a second as in Drawing the screen, four phases of 6 minutes
back to back (the app restarted for each), the temperature the mean of each phase's last 2 minutes. The speed
limit is `scaling_max_freq`. The first row is the four-core kernel before cpufreq, earlier the same day.

| UI | Speed limit | Where the governor ran | Draw | App CPU | SoC |
|---|---|---|---|---|---|
| Hand-drawn | none: fixed 1008 MHz, 1.32 V | | | | 57.5 |
| Hand-drawn | 1200 MHz | 1200 MHz 95 %, 1104 MHz 4 % | 38 ms | 83 % | 57.2 |
| Hand-drawn | 1008 MHz | 1008 MHz 98 % (1.18 V) | 44.5 ms | 95 % | 54.0 |
| Slint | 1200 MHz | 912 MHz 65 %, the others 7-10 % each | 18 ms | 53 % | 48.8 |
| Slint | 1008 MHz | 912 MHz 73 %, 1008 MHz 15 %, 720 MHz 10 % | 17 ms | 51 % | 48.2 |

- The voltage alone: at the speed it ran before, the hand-drawn screen leaves the SoC 3.5 degrees cooler (54.0
  against 57.5). Allowed up to 1200 MHz it draws about 15 % faster at the temperature it had before.
- Slint keeps the CPU near 912 MHz and 1.14 V and the SoC under 49 degrees; the limit makes no difference there,
  so the stock maximum stays.
- The draw times here are slower than in Drawing the screen because the app draws slower the longer it runs, not
  because of cpufreq. With that table's timing (90 s after start for the hand-drawn screen, 120 s for Slint) both
  kernels at 1008 MHz give the same: 35.5 and 35.8 ms hand-drawn, 12.0 ms Slint on either. After 6 minutes the
  hand-drawn screen takes 44.5 ms on the same kernel. What grows is not found yet.
- The clock is what the kernel says: a shell loop that stays in the cache takes 12.0 s at 1008 MHz on either
  kernel (the SPL and the kernel pick different PLL factors for 1008 MHz), 10.1 s at 1200 MHz and 16.9 s at
  720 MHz. The AXI, AHB and MBUS dividers are the same on both.

Throttling, the same boot: one busy loop pinned to each core at up to 1200 MHz for 300 s.

| | |
|---|---|
| SoC temperature | 52.5 at the start, 80 after 167 s, then 78.4-80.3 |
| Speed | 1200 MHz until the trip, then 1104 and 1008 MHz in turn (1200 MHz 247 s, 1104 MHz 49 s, 1008 MHz 4 s) |
| Cooling device | `cpufreq-cpu0`, state 1 at the end; the rail at 1.26 V |

How often the governor may change the speed (2026-12-09, RAM boot over FEL, the Slint UI at 20 readings a second):
schedutil's default is 1.5 times the transition latency, 3.3 ms here, and each change writes the PMIC over I2C and
relocks the CPU's PLL (the CPU runs from the 24 MHz oscillator meanwhile). With the default it changed the speed in
76 of 100 samples 0.1 s apart. `rate_limit_us` in `/sys/devices/system/cpu/cpufreq/schedutil/`, set per run; the
first frame of three starts each, the rest 25 s after a start; the PMIC's writes are its I2C bus's interrupts
(i2c0, five or so a write).

| Rate limit | First frame | PMIC bus interrupts | Draw | App CPU |
|---|---|---|---|---|
| 3.3 ms (the default) | 849-870 ms | 148 a second | 16.5 ms | 52 % |
| 20 ms | 665-670 ms | 46 a second | 15.8 ms | 47 % |
| 50 ms | 625-641 ms | 22 a second | 16.3 ms | 46 % |
| none: speed fixed at 1008 MHz | 562 ms | | | |

- The changes themselves cost the start about 0.2 s and the running app ~5 % CPU; the frame barely moves, as the
  speed it runs at matters more than the changing. The rest of the start's gap to 1008 MHz is the start running at
  720-912 MHz.
- 20 ms is the limit to use with scaling on. The boot image with it: the first frame 0.59 s at boot, 0.63-0.65 s on
  a restart, 35 bus interrupts a second, a 16.0 ms frame at 46 % CPU, the SoC at 48.0 degrees.

## How to measure

- **Screen:** `OPEN_DM_UI_STATS=1` before `opendm858 --live ...` logs every 5 s: frames (changed, and those that
  drew the whole screen), readings a second, draw average and worst (with the worst's time on the CPU: the rest the
  loop was not running), with the copy, the draws that changed nothing and their average (a still page drawn again
  at its pace: no frame, so in no frame's time), pixels a frame, the time the loop takes to hand the Remote UI its
  frames and whole screens, what the encoder thread did (frames encoded, frames skipped while nobody watched, whole
  screens, and its own CPU load), the loop's context switches (voluntary and forced) and CPU load, the SoC temperature
  and the fastest core's clock.
  `opendm858 --ui-bench` times the Slint UI without hardware (creation, first frame, whole frames, reading changes
  and what each part of the screen costs in them, the section alone in each view, the curtain opening, closing,
  open and under a finger): on a PC only for comparing two builds.
- **Temperature:** `cat /sys/class/thermal/thermal_zone0/temp` (thousandths of a degree) every 10 s; give each
  phase at least 5 minutes to settle, and repeat the first phase at the end to see any drift of the room.
- **CPU speed:** `/sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq` every second for the residency; write
  the same speed to `scaling_max_freq` and `scaling_min_freq` to hold one. The CPU rail is the AXP221's DCDC2:
  `i2cget -f -y 0 0x34 0x22 b` gives n, the rail is 600 + 20 n mV.
- **Draw times** grow with the app's run time: compare runs at the same time after start.
- **Memory:** `for p in $(pidof opendm858); do grep -E 'VmRSS|VmHWM' /proc/$p/status; done`: the program and, much
  smaller, its guard.
- **Size:** `zstd -19 -c opendm858 | wc -c` for what the boot image carries.
- On the meter, a test build runs from `/tmp` (RAM) next to the installed one: stop the installed app, start the
  test build with the same arguments, and start the installed app again afterwards. Nothing is written to the
  meter's flash.
