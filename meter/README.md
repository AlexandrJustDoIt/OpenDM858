# opendm858: the DM858 meter screen

The meter's own screen, 1024 x 600, drawn with [Slint](https://slint.dev) on its software renderer and driven by
`opendm858-dmm`: on the simulated front end on a PC, on the HY3131 on the meter. How the UI is built, and how to add
a screen, is in [docs/ui.md](../docs/ui.md).

## Run it

```sh
cd meter
cargo test                              # unit tests: state, layout, the UI, script checks
cargo run -- --shot start.png           # the start screen as PNG
cargo run -- --script tests/menus.txt   # a script: keys, taps, checks, screenshots
./build.sh test                         # every script in tests/, PNGs in target/test-shots/
cargo run -- --ui-bench                 # what drawing a frame costs on this machine
```

On the meter, `opendm858 --live --display --device /dev/spidev0.0 ...` runs the screen on the panel with touch
and the front panel's keys (`OPEN_DM_UI_STATS=1` logs the frame times and CPU load every 5 s; the figures are in
[docs/performance.md](../docs/performance.md)). `--repl` takes script lines from stdin.

## Script language

One command per line; `#` starts a comment. The full list is at the top of `src/script.rs`. The important part is
`expect`: a failed check stops the script with its line number and exit status 1, so a script is also a regression
test. Scripts run on a simulated clock, from the default settings, so two runs give the same screenshots.

```
key dcv              front-panel key
tap 40 60            touch tap on the 1024 x 600 screen (same controls as the keys)
press ACV            touch tap on the control labelled ACV, wherever it sits
drag 780 124 834 124 a finger moved along a slider
input 10             simulated input in display units
expect display 010.000 V
shot out.png         PNG of the current screen
```

## The value's face

The value is drawn in DSEG7 Classic (SIL Open Font License, `ui/fonts/`). Other faces can be added on the meter:
put TrueType or OpenType files in `/data/opendm858/fonts`, and after the next start they are in *Menu → Display →
Value font*, by family name. A face that is gone again (its file removed) gives way to DSEG7. Scripts and shots load
only DSEG7, so they look the same everywhere; `OPEN_DM_FONTS_DIR` names another folder to load faces from. No font
of the stock firmware is used.

## Screens

| Screen | Opened by | Content |
|---|---|---|
| Main | start, Back | the read-out with its bar graph and trend, the 2ND below it when on (tap it to swap) |
| Functions | key `measure` | the settings of the current function: the continuity threshold, the sensor type |
| Math | top bar *Math*, key `math` | NONE, REL, DB, DBM, MIN, MAX, AVERAGE, TOTAL, Clear, ZERO; MAX/MIN/AVG/P-P of the trend |
| Trigger | top bar *Trigger*, key `trig` | Auto Trig, Single, Hold |
| 2ND | *Menu → 2ND Measurement*, key `2nd` | Off or any function on the same input |
| Network | *Menu → Network → Ethernet Config* | mode, SSH, Apply, Refresh; the address fields open the keyboard |
| About | *Menu → System → About* | firmware, model, serial, front end, value face, theme |
| Update | *Menu → System → Install Update* | the USB stick's files; an update is installed after a question |

The menu's pages: Limit (pass/fail limits, typed on the keyboard), Display (brightness, value size, value font,
theme), Network, System (beeper, AD1 chop, boot default, install update, reboot, continuity threshold, About, Read
AD).

With 2ND on, Run/Hold and Single act on both measurements. The 2ND measurement has its own meter and simulator, and
both see the same simulated input, so the 2ND value is that input in its own function.

Refusals show in a toast under the top bar and leave the state unchanged, for example math in AUTO range, dB/dBm on
a non-voltage function, or a range step on a function without a range table.

## The chart, SAVE and HELP

The trend keeps a long history: 200 000 samples (some 11 hours at the Fast rate's 200 ms). On the chart a drag
scrolls back in time, the `-`/`+` chips (and the mouse wheel in the browser or the PC window) zoom, so does a two-finger
pinch, and the LIVE chip goes back to the newest samples; a double tap on the chart or the value shows it full
screen, with *Y AUTO*/*Y MAN* for a fixed Y scale per function; a window of more samples than pixels draws each column as the span of
its samples, so no peak is lost. The small chart in the left column is the other view of the same window - trend or
histogram (bins, MEAN, SDEV, N) - and a tap swaps the two. Clear on the chart asks for a second tap.

SAVE writes the history (or the chart's window) as CSV with the time of each sample, or a screenshot as PNG: to a USB
stick when one is in, else `/data/opendm858/saves`. HELP explains the keys and gestures, SHIFT+2ND is PRESET.
*Display > Bar graph* switches the bar graph off (the chart takes its room). The value drops its leading zeros.
Continuity beeps on the raw samples with a beep hold (MEAS: 0-500 ms), so a quick touch of the probes is heard; its
range button lists the thresholds (1, 10, 100, 1000 ohm and the one set by hand).

## Remote control: SCPI over VXI-11 and a socket

The meter speaks the HP 34401A command set with DM858 extensions (`src/remote.rs`) over VXI-11
(`TCPIP::<address>::inst0::INSTR`, found by VISA discovery: the portmapper answers on UDP and TCP port 111) and over a
raw socket on port 5025 (`src/vxi11.rs`) - one engine, one error queue. A client takes the meter REMOTE: the screen
keeps measuring, the panel and the touch screen are locked, and the REMOTE box in the top bar (or BACK) gives the
controls back; `SYST:RWL` or a VXI-11 lock locks LOCAL out. `*IDN?` answers as the DM858 or, for programs that look
for one, as an HP 34401A (*Menu > Network > SCPI ID*). The command list is on the web page (*SCPI commands*).

## The web page

On the meter `http://<address>/` (`src/web.rs`, `web/index.html`) shows the screen as lossless tiles over a WebSocket,
the front panel with its LEDs, the reading, a screenshot, the history as CSV, the SCPI reference, and installs an
update. Anyone may watch; keys, touches, commands, updates and the reboot need *System > Remote control* on.
`--web PORT`, `--scpi PORT`, `--vxi11-ports PM,CORE`, `--no-web`, `--no-scpi`, `--no-vxi11` change the servers.

## On a PC

`build.bat`, `run.bat` (the preview window: `cargo run --features desktop -- --window`, with the front panel drawn
under the screen and a simulated input that drifts, gets noise, goes open or touches) and `test.bat` (the unit tests
and every script). `opendm858 --serve [PORT]` runs the same headless, for the browser and SCPI clients.
`build-firmware.bat` builds the firmware in WSL, `dm858-*.bat` back the meter up, install, update and restore it.

## Not yet

- The stock's LXI and the custom menus.
- OK and the arrow keys do not move through lists and menus yet.
- The stock colours: the screen uses the OpenDM858 palettes (`src/theme.rs`), not the stock yellow read-out.
