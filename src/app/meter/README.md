# opendm858: the DM858 meter screen

The meter's own screen, 1024 x 600, drawn with [Slint](https://slint.dev) on its software renderer and driven by
`opendm858-dmm`: on the simulated front end on a PC, on the HY3131 on the meter. How the UI is built, and how to add
a screen, is in [docs/ui.md](../../../docs/ui.md).

## Run it

```sh
cd src/app/meter
cargo test                              # unit tests: state, layout, the UI, script checks
cargo run -- --shot start.png           # the start screen as PNG
cargo run -- --script tests/menus.txt   # a script: keys, taps, checks, screenshots
./build.sh test                         # every script in tests/, PNGs in target/test-shots/
cargo run -- --ui-bench                 # what drawing a frame costs on this machine
```

On the meter, `opendm858 --live --display --device /dev/spidev0.0 ...` runs the screen on the panel with touch
and the front panel's keys (`OPEN_DM_UI_STATS=1` logs the frame times and CPU load every 5 s; the figures are in
[docs/performance.md](../../../docs/performance.md)). `--repl` takes script lines from stdin.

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

What each part shows and does is in [docs/ui.md](../../../docs/ui.md); this is how to get there.

| Screen | Opened by | Content |
|---|---|---|
| Main | start, Back | the reading with its bar graph; under it the section's tabs: Trend, Histogram, Statistics, Limits, and Energy, Sensor or 2ND where they apply |
| Curtain | a tap or a pull on the handle in the middle of the rail | switches, brightness, status, messages |
| Settings | the rail's last button, key `utility` (`display`: on Display) | a section each: Measurement, Calibration, Display, Sound, Network, Date & time, USB stick, Updates, System, Help, About |
| Calculations | the rail's MATH, key `math` | a list: none, dB, dBm, MIN, MAX, AVERAGE; REL is the button beside it |
| Functions | key `measure` | the settings of the current function: the continuity threshold, the sensor type |
| 2ND | key `2nd` | Off, or a second function on the same input |
| Power menu | the power key | SHUT DOWN, RESTART, CANCEL |

The 2ND measurement is the simulated front end's only. It has its own meter and simulator, and both see the same
simulated input, so the 2ND value is that input in its own function. RUN/HOLD and SINGLE act on both.

Refusals show in a toast and leave the state unchanged, for example math in AUTO range, dB and dBm on a function that
is not voltage, or a range step on a function without a range table.

## Not here

- The stock's *Save*, *Preset* and *Help* keys on the front panel do nothing yet, and neither do *OK* and *Right*.
- The stock's yellow read-out: the screen has themes of its own (`src/theme.rs`).
