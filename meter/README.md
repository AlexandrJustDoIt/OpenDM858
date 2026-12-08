# opendm858: the DM858 meter screen

The meter's own screen, 1024 x 600, drawn with `opendm858-render` (the OpenDM858 renderer, Roboto atlas and PNG encoder) and driven by
`opendm858-dmm` on the simulated front end. It is at the debug stage: the screens and controls of the stock meter that can be
checked now are here; the rest is listed below.

## Run it

```sh
cd meter
cargo test                          # unit tests: state, layout, hit testing, script checks
cargo run -- --shot start.png       # the start screen as PNG
cargo run -- --script tests/menus.txt   # a script: keys, taps, checks, screenshots
./build.sh test                     # every script in tests/, PNGs in target/test-shots/
cargo run -- --ui slint --script tests/main-screen.txt   # the same script on the Slint UI
```

Without `--script` or `--shot` the program refuses to start: there is no display or panel backend yet, and the meter
must not pretend to have one (as `opendm858-dmmd` refuses `--device`).

## Script language

One command per line; `#` starts a comment. The full list is at the top of `src/script.rs`. The important part is
`expect`: a failed check stops the script with its line number and exit status 1, so a script is also a regression test.

```
key dcv              front-panel key
tap 40 60            touch tap on the 1024 x 600 screen (same controls as the keys)
press ACV            touch tap on the control labelled ACV: the same on either UI
input 10             simulated input in display units
expect display 010.000 V
shot out.png         PNG of the current screen
```

## The Slint UI

`--ui slint` draws the screen with [Slint](https://slint.dev) on its software renderer instead of the hand-drawn
`src/screen.rs`. The screen is declared in `ui/*.slint`; `src/ui/` runs it: `bind.rs` pushes the App's state into
the `Meter` global every frame, `actions.rs` turns its callbacks into the App's actions, and `plot.rs` draws the
trend's grid and trace. Slint redraws only what changed, and `--live` copies only those parts to the framebuffer
(`OPEN_DM_UI_STATS=1` logs the frame times and CPU load every 5 s; the figures are in
[docs/performance.md](../docs/performance.md)).

It draws the main screen so far: the top bar, the read-out with its bar graph and trend, the 2ND, the function row,
the range, rate and menu lists, the toast; the other screens show a stand-in with the way back. The scripts that
cover these parts run on it in CI (`.github/workflows/ci.yml`); a script finds controls by their labels with
`press`, so it runs on either UI. Fonts: Roboto, and DSEG7 Classic (SIL Open Font License, `ui/fonts/`) for the
value.

## Screens

| Screen | Opened by | Content |
|---|---|---|
| Main | start, Back, selecting a function | read-out, function, range label, status line |
| Functions | `Measure` | the twelve functions, Back |
| Math | `Math` tab, `Math` cell | NONE, REL, DB, DBM, MIN, MAX, AVERAGE, TOTAL, ZERO (reference) |
| Trigger | `Trigger` cell | Auto Trig (run), Single, Hold (toggle) |
| 2ND | `Display` cell, then `2ND` (key `2nd`) | Off or any function on the same input; the read-out below the main one; tap it to swap |
| Display | `Display` cell | 2ND, Graph (not yet), Back |
| Utility | key `utility` | Beeper (state only), About (version), NET, LXI, Settings, Test (not yet) |

With 2ND on, Run/Hold and Single act on both measurements. The 2ND measurement has its own meter and simulator, and both
see the same simulated input, so the 2ND value is that input in its own function.

Refusals show in the status line and leave the state unchanged, for example math in AUTO range, dB/dBm on a non-voltage
function, or a range step on a function without a range table.

## Not in the debug UI yet

- Graph, Save/Storage, NET, LXI, Settings, Test, the two custom menus: they are shown and answer with
  "not in the debug UI yet". The beeper has no driver, so it only changes the status line.
- Touch gestures beyond taps, and the real front end.
- The stock colours: the screen uses the OpenDM858 palette (`src/screen.rs`), not the stock yellow read-out.
