# opendm858: the DM858 meter screen

The meter's own screen, 1024 x 600, drawn with [Slint](https://slint.dev) on its software renderer and driven by
`opendm858-dmm`: on the simulated front end on a PC, on the HY3131 on the meter. How the UI is built, and how to add
a screen, is in [docs/ui.md](../../docs/ui.md).

## Run it

```sh
cd src/meter
cargo test                              # unit tests: state, layout, the UI, script checks
cargo run -- --shot start.png           # the start screen as PNG
cargo run -- --script tests/menus.txt   # a script: keys, taps, checks, screenshots
./build.sh test                         # every script in tests/, PNGs in target/test-shots/
cargo run -- --ui-bench                 # what drawing a frame costs on this machine
```

On the meter, `opendm858 --live --display --device /dev/spidev0.0 ...` runs the screen on the panel with touch
and the front panel's keys (`OPEN_DM_UI_STATS=1` logs the frame times and CPU load every 5 s; the figures are in
[docs/performance.md](../../docs/performance.md)). `--repl` takes script lines from stdin.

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
put TrueType or OpenType files in `/data/opendm858/fonts`, and after the next start they are in the settings'
*Display → Value font*, by family name. A face that is gone again (its file removed) gives way to DSEG7. Scripts and
shots load only DSEG7, so they look the same everywhere; `OPEN_DM_FONTS_DIR` names another folder to load faces from. No
font of the stock firmware is used. The busy pattern the read-out runs while it awaits a reading is drawn in DSEG7's own
segments whatever the value's face: OpenDM858 Segments (`ui/fonts/`, built by `tools/segments-font.py`).

## Screens

| Screen | Opened by | Content |
|---|---|---|
| Main | start, Back | the read-out with its bar graph and trend, the 2ND below it when on (tap it to swap) |
| Functions | key `measure` | the settings of the current function: the continuity threshold, the sensor type |
| Math | top bar *Math*, key `math` | NONE, REL, DB, DBM, MIN, MAX, AVERAGE, TOTAL, Clear, ZERO; MAX/MIN/AVG/P-P of the trend |
| Trigger | top bar *Trigger*, key `trig` | Auto Trig, Single, Hold |
| 2ND | key `2nd` | Off or any function on the same input |
| Settings | the rail's last button, key `utility` (`display`: on Display) | the settings, below |
| Update | *Settings → Updates → Install from the USB stick* | the USB stick's files; an update is installed after a question |

The settings ([docs/ui.md](../../docs/ui.md), "The settings"), a section each:

| Section | What |
|---|---|
| Measurement | the filter, AD1 chop, the continuity threshold, the limit test and its limits, the sensor type |
| Display | the brightness, dim when idle, the theme, the value's face; the trend's span and scale |
| Sound | the beeper |
| Network | the wire (DHCP or a fixed address), Wi-Fi (its network, on a page of the networks in range, and password), remote control, SSH; changes wait for APPLY |
| Date & time | the date, the time, the offset from UTC; network time |
| USB stick | its name, its room, EJECT |
| Updates | the version, a release on offer, the channel, check at start, check now, an update from the USB stick |
| System | what the meter starts with (OpenDM858 or the stock), restart, shut down, every setting back as a new install has it |
| About | the model, the serial number, the firmware and its build, the front end, the calibration, the accuracy; the hardware on a page |

With 2ND on, Run/Hold and Single act on both measurements. The 2ND measurement has its own meter and simulator, and
both see the same simulated input, so the 2ND value is that input in its own function.

Refusals show in a toast under the top bar and leave the state unchanged, for example math in AUTO range, dB/dBm on
a non-voltage function, or a range step on a function without a range table.

## Not yet

- The beeper has no driver: the setting is kept, but the meter stays silent.
- The stock's Save/Storage, LXI and the custom menus.
- The stock colours: the screen uses the OpenDM858 palettes (`src/theme.rs`), not the stock yellow read-out.
