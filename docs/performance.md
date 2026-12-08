# Performance

The core figures of OpenDM858 on the DM858 itself: boot, screen drawing, CPU load, temperature, memory and size.
Each table says when, on which build and how it was measured, so it can be measured again after a change. Add new
figures the same way, and keep the old ones while they are worth comparing against.

The unit: Allwinner A40i-H (mainline R40), four Cortex-A7 cores (all four run since
`kernel/sunxi/patches/0015-r40-smp.patch`; the figures before it are on cpu0 alone, see Cores), no cpufreq (the CPU
runs at the clock the SPL sets), 2 GB RAM, a 1024 x 600 panel on the `disp2` framebuffer (no
vsync flip), Linux 6.12. Temperatures are in degrees Celsius.

## Boot

From [dm858-boot.md](dm858-boot.md) (UART timestamps, our SPL in Falcon mode):

| Step | Time |
|---|---|
| reset to SPL | 0.6 s |
| SPL to "Starting kernel" | 0.9 s |
| kernel, initramfs and app | 2.3 s |
| **UI on the panel** | **~3.9 s** (the stock loader took ~10 s) |

The app's own start, from the process start to its first frame on the panel (2026-12-08, the
`first frame N ms after start` line of `--live`): 0.59 s with the hand-drawn screen, 0.56 s with Slint.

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

- "Draw" is rendering into the kept frame; "with the copy" adds copying the changed parts into both framebuffers.
  CPU load is the process's CPU time over the window's wall time (`getrusage`).
- The hand-drawn screen draws and copies the whole screen every frame. Slint redraws only what changed.
- The middle column is why the trend's grid and trace are drawn in `meter/src/ui/plot.rs`: Slint's software
  renderer rasterizes a path's whole outline again whenever any part of it is redrawn, and a noisy trace of ~600
  points cost ~35 ms a frame. With a short trace (the first seconds) the same build drew in ~20 ms at 51-63 %.
- The Slint spike with a constant simulated input (`--input 0.0123`, only the trend's slow changes) ran at about
  6 % CPU.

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

| | `develop` (4e08151) | `feature/slint-ui-core` |
|---|---|---|
| `opendm858` | 10.1 MB | 19.5 MB (18.2 MB stripped) |
| the same, `zstd -19` (as the initramfs carries it) | 0.94 MB | 5.1 MB |

- Both binaries embed the hand-drawn screen's 9.1 MB font atlas, which compresses to little; it goes with that
  screen. The rest of the growth is Slint with its text stack and the embedded TrueType fonts.
- The element debug info that the scripts' `press` needs costs 8 KB.
- The boot image (the p10 slot holds 32 MiB): zImage 6.8 MB, initramfs 2.5 MB with the `develop` binary (about
  6.7 MB with Slint), DTB 29 KB: about 13.6 MB with Slint.

## Cores

Until `kernel/sunxi/patches/0015-r40-smp.patch` only cpu0 ran, and every figure above (boot, drawing, temperature,
memory) is from then. The R40's device tree describes four cores without an `enable-method`: on this SoC mainline
expects U-Boot's PSCI, which U-Boot installs only when it starts the kernel in non-secure mode, and ours starts in
secure mode on both paths. The patch powers the cores up from the kernel instead.

2026-12-08, RAM boot over FEL (`feature/r40-smp`), the installed app running beside a load test: one busy loop
pinned to each core (`taskset 1/2/4/8`) for 60 s.

| | |
|---|---|
| Cores up | 4 (`smp: Brought up 1 node, 4 CPUs`, `/sys/devices/system/cpu/online` is `0-3`) |
| Load on each core | 99-100 % |
| SoC temperature | 55 to 71.1 in 60 s, still rising ~1 a 10 s; back to 62.8 a minute after |
| Clocks | kernel time read on cpu 0, 1, 2, 3 in turn only increases (20 reads); the meter's clock advanced 60.1 s while the host's advanced 60.4 s (ssh included) |
| The app, idle cores | its load spreads over cores 1-3; cpu0 stays almost idle |

- With all cores busy the SoC heads for the 80 degree passive trip point, and without cpufreq nothing can throttle
  it: only the critical trip (115) acts, by shutting down. The meter's own load is far lighter (one thread at 35-80 %
  of a core), so cpufreq (an OPP table on the `vdd-cpua` regulator) is a follow-up, not a blocker.
- The kernel counts on the physical timer (`arm,cpu-registers-not-fw-configured`, as no firmware sets the counter
  offset of the cores). The vDSO reads the virtual counter, so it steps aside: `clock_gettime` is a system call
  instead of a read in user space (not measured yet).

## How to measure

- **Screen:** `OPEN_DM_UI_STATS=1` before `opendm858 --live ...` logs every 5 s: frames (changed), draw average and
  worst, with the copy, pixels a frame and CPU load. `opendm858 --ui-bench` times the Slint UI without hardware
  (creation, first frame, whole frames, reading changes): on a PC only for comparing two builds.
- **Temperature:** `cat /sys/class/thermal/thermal_zone0/temp` (thousandths of a degree) every 10 s; give each
  phase at least 5 minutes to settle, and repeat the first phase at the end to see any drift of the room.
- **Memory:** `grep -E 'VmRSS|VmHWM' /proc/$(pidof opendm858)/status`.
- **Size:** `zstd -19 -c opendm858 | wc -c` for what the boot image carries.
- On the meter, a test build runs from `/tmp` (RAM) next to the installed one: stop the installed app, start the
  test build with the same arguments, and start the installed app again afterwards. Nothing is written to the
  meter's flash.
