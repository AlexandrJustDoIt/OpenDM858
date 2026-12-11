# The meter's UI

How the screen of `opendm858` (`meter/`) is built: the model it shows, the Slint screens, the code between them,
how to add a screen, the fonts, and the scripts that test it.

## The parts

- **The model** (`meter/src/app/`): `App` holds the meter's state - the measurement, the settings, the screen
  (`Screen`), and what is open over it as one stack (`app/overlay.rs`: the lists, the menu's pages, the keyboard,
  the install question). Every input becomes an `Action`; `App::run` applies it and takes a measurement. The front
  panel's keys, the touch screen, the scripts and the command FIFO all go this one way, and the UI never changes
  the state itself.
- **The screens** (`meter/ui/*.slint`), drawn by Slint's software renderer:

  | File | What |
  |---|---|
  | `main.slint` | the window, 1024 x 600: the bars, the read-outs or a screen in their place, what opens over them, in drawing order |
  | `meter.slint` | the `Meter` global: every property the screens show and every callback a touch fires |
  | `theme.slint` | the colours (set from `src/theme.rs`) and the faces |
  | `top_bar.slint`, `bottom_bar.slint` | the top bar (RUN, Single, range, rate, warm-up chip, REL, Math, Trigger, LAN, menu) and the function row |
  | `readout.slint`, `bargraph.slint`, `trend.slint` | the read-out, its bar graph and its trend; the 2ND read-out |
  | `overlays.slint` | the lists, the menu with its pages and the brightness slider, the toast |
  | `pages.slint` | the screens in the body (Functions, Math, Trigger, 2ND, Network, About), the update browser, the keyboard |
  | `widgets.slint` | the button (`Btn`), text on a baseline, the list chevron |
  | `fonts/` | Roboto (Apache 2.0) and DSEG7 Classic (SIL OFL), with their licences |

- **Between them** (`meter/src/ui/`):
  - `mod.rs`: the platform - one window, the panel, no windowing system - and `SlintView`, which draws a frame,
    takes the touch and runs the actions it asked for.
  - `bind.rs`: the `App` into the `Meter` global, once a frame. A property set to the value it has costs nothing
    and redraws nothing, so everything is simply set every frame.
  - `actions.rs`: each callback to its `Action`. A list's, a menu's or a screen's buttons call back with their index;
    the action is looked up in the table `bind.rs` filled for what is on show.
  - `layout.rs`: what the lists, the menu's rows, the screens in the body, the update browser and the keyboard show,
    and where, as `Button`s (place, label, value, action, current choice). The bars and the read-outs are laid out
    in the `.slint` files themselves.
  - `plot.rs`: the trend's grid and readings - or its histogram - as an image, drawn again only when they change (a
    noisy trace as a Slint path cost some 35 ms a frame on the meter: the software renderer draws a path's whole
    outline whenever any of it is dirty). `scale.rs`: the trend's value axis (round 1-2-5 steps, held steady) and
    time grid. `hist.rs`: the histogram's counts.
  - `fonts.rs`: the value's faces (below). `bench.rs`: `--ui-bench`.

## A frame, and a touch

On the meter (`src/live.rs`) each turn measures, reads the touch screen and the front panel, and draws: `bind.rs`
sets the properties, Slint redraws what changed into a frame of our own, and only those rectangles are copied into
the framebuffer's two buffers. A finger goes the other way: evdev (`src/input/touch.rs`) gives every finger's down,
move and up; `SlintView::touches` hands one finger to Slint as pointer events, so a held button shows pressed and a
slider follows the finger, and makes two of them a gesture on the trend (below); the callbacks they fire queue
actions, which run on the `App` right after.

## Fingers

- **The decoder** (`src/input/touch.rs`) reads the panel's multi-touch protocol B: each slot's tracking id and place,
  kept across frames, and at the end of a frame the fingers that lifted, then those that moved, then those that
  landed. The kernel's single-pointer emulation (`BTN_TOUCH`, `ABS_X/Y`) is ignored: it merges the fingers into one
  point that jumps. A device without slots is one finger. `SYN_DROPPED` (the kernel lost events) cancels every
  finger. Devices are picked by what they report, so the power key is never read as a touch screen.
- **The recognizer** (`src/input/gesture.rs`, a pure state machine with its tests): one finger is Slint's pointer,
  its steps passed on at once - a tap, a drag, a slider or a list never waits. A second finger ends that press without
  a click and makes the touch a gesture that never reaches Slint; lifting the fingers never taps, a third finger is
  ignored, and after a gesture nothing happens until every finger is up (or a second one lands again: a new
  gesture). The panel's fingers and the browser's are separate: they never make one gesture.
- **A gesture on the trend** acts on the chart if the fingers' midpoint starts on its grid (`trend-grid-x/y`,
  `trend-points`, `trend-rows`), on the main screen with nothing open over it and the time chart on show; anywhere
  else it does nothing. The first motion past 16 px decides it for good: the fingers' horizontal separation steps the
  span (a step each factor 1.4, from a separation of at least 40 px), their vertical separation zooms the value axis
  (a manual scale, the value under the fingers kept under them: `scale::by_fingers`), the midpoint moving pans - the
  time across, the value up and down once it has moved past 16 px. Moves are judged a frame at a time (both fingers'
  steps of a frame, then `Gestures::flush`): one finger's step alone would look like a pinch.
- **The cancel** is three events Slint understands: `PointerExited`, a release far outside the window, and
  `PointerExited` again. The first drops a `TouchArea`'s press without `clicked`; the release clears a press a
  `Flickable` still holds back (its first 100 ms). The brightness slider keeps the value it shows on a cancel.
- **The double tap** is the trend's own (`Trend::tap`): a tap within 400 ms and 20 px of the last one resets the view
  instead of setting a cursor, so no tap waits to see whether a second follows.
- **Lists that scroll:** the menu, the drop lists and the update browser put their rows in a `Flickable`, its
  `content-y` two-way bound to a property of the meter global (`menu-scroll`, `list-scroll`, `browse-scroll`) so the
  meter starts a new page at the top and a script can scroll it. A list whose rows fit passes presses on at once and
  draws as before. One that scrolls follows Slint's rules: a press shows after 100 ms, a drag of 8 px within 500 ms
  of the press scrolls, a release flings (the loop then draws at every vblank while `View::animating`).
- **Watching the fingers:** `OPEN_DM_TOUCH_LOG=1` logs every step the decoder makes; `OPEN_DM_TOUCH_TRACE=PATH`
  appends them as `t_ms id phase x y` lines. Scripts drive several fingers with `finger`, `pinch`, `pan2` and
  `doubletap` (`src/script.rs`); `tests/gestures.txt` goes through every rule above.

## The meter in a browser

`opendm858 --serve [ADDR]` (default `127.0.0.1:8080`) runs the app like `--live` and serves the screen over HTTP
(`src/serve.rs`): the page asks for the rectangles that changed after its frame (run-length encoded, answered as
soon as a newer frame is drawn), the mouse and the fingers are the touch screen in panel coordinates (they go the
same `SlintView::touches` path as the panel's fingers, so two fingers on a phone pinch the trend), and its command box
runs script lines (`input 1.2`, `press FREQ`, `expect function DCV`, ...). The mouse is finger 0, each touch the
lowest free finger of 1 to 9; their steps go to `POST /touch` as lines (`down 1 512 300`), one request at a time so
they arrive in order (a finger's moves queued meanwhile go as its last place). A finger the page loses - a tab closed
or hidden with it down - is cancelled by the page, or by the meter after 10 s without a word, and every finger when
control goes off. Nothing is persisted - the app runs without a
settings file. A developer tool for looking at and driving the UI without a meter.

On the meter the same server runs from the start on `0.0.0.0:80` (`OPEN_DM_REMOTE_ADDR` changes the address): anyone
on the network may watch the screen, and *System → Remote control* lets the browser use the meter - panel and
browser work side by side, and a browser's tap takes the same path as a finger. Control is off by default; without
it the server refuses touches, commands and uploads, and the page only shows the screen. No password, like the
meter's SSH; the changed rectangles are only encoded while a browser watches, so a meter nobody watches pays nothing
for it.

The page polls as fast as the screen changes: a poll that finds the screen unchanged answers `304` with no body
(only the frame's ETag travels), and frames are encoded at most 30 a second - a reading appears in the browser
well under a tenth of a second after the meter shows it. Run the release build: the debug one encodes three times
slower.

The page also installs updates over the network: its *Upload & install* row sends the GEL (or image) to
`POST /update`, and the meter asks "Install this update?" on its screen - the same question and the same refusals
(backups, unknown names) as the file browser. The same goes through the command FIFO: `install PATH` is a script
line like any other.

The WiFi settings live in the menu (*Network -> WiFi Config*): the SSID row lists the networks the dongle sees
(the `iw` scan; the last row types the SSID by hand), the password is typed on the keyboard, and the top bar
carries the WLAN line under LAN while WiFi is on. `OPEN_DM_FAKE_WLAN=1` reports a dongle on a PC - for the UI
previews and the scripts (`=1.2.3.4` sets its address).

## Adding a screen

1. A `Screen` variant in `src/app/mod.rs`, and the action that opens it (`Action::Screen(...)` from a menu row in
   `layout::menu_items`, or a key in `src/input/panel.rs`).
2. Its buttons in `layout::body`: the items with their actions, placed with `grid` in the body. A button's label
   is what `press` finds it by; a second line goes after a newline.
3. Its title and text in `bind::page_text`: lines on a baseline, as notes, statistics, name-and-value rows or status
   lines (the `PageLine` kinds of `meter.slint`).
4. If it needs a look of its own, a component in `pages.slint`, shown by a property of `Meter` that `bind.rs` sets.
5. A script in `meter/tests/` that opens it, presses its buttons, checks the state with `expect` and takes a `shot`.
   CI runs every script and keeps the shots as the `ui-shots` artifact.

A menu row is a line in `layout::menu_items` (a page's rows); a list is a `ListKind` (`app/overlay.rs`) with its
items in `layout::list_items`.

## The value's faces

The value is drawn in DSEG7 Classic, bundled in bold italic. Faces a user owns are TrueType or OpenType files in
`/data/opendm858/fonts` on the meter: `fonts::register` hands them to Slint's font collection at start (Slint's
`unstable-fontique-012` feature; Slint is pinned to one version, so it cannot change under us), and they are in
the Value font list by family name. `App::set_value_faces` gets the list; a saved face that is gone gives way to
DSEG7. A script or a shot loads only DSEG7, so it draws the same on every machine; `OPEN_DM_FONTS_DIR` names
another folder for both.

## Drawing only what changed

Slint redraws an item when a property it reads is set to a new value, and it keeps at most three rectangles to
redraw a frame, merging the rest into their bounding boxes. Two consequences shape the main screen:

- Whatever reads a struct property is redrawn when any of its fields changes. The value is therefore not in
  `Reading` (the function, the range, the unit): a new reading would redraw the whole left column and the unit,
  and their boxes merged with the value's into one band across the panel.
- A model's rows are items of their own: `bind.rs` sets only the rows that differ (`sync_rows`). The value is a
  model of cells, one a character (a decimal point shares its digit's cell), so a new reading redraws only the
  digits that changed; its size is measured on its shape (`main-shape`, the digits as 8s), which changes only when
  the format does. The bar graph's segments are a model too.

A text is drawn inside its box only. A cell's box reaches past it by `value-reach`, a share of the size: DSEG7's
digits stay inside their advance and its point, in its digit's cell, reaches 0.018 past it (0.05); a face a user
added may be italic (0.2). The tests hold the frames to what a whole frame draws, over random readings in both
faces.

The trend's columns are slots of time fixed in absolute time (`floor(t / dt)`), kept by `Columns` in
`dmm/src/core/columns.rs` over the core's reading memory: a frame adds the readings that came since the last one, and
moves the columns on when time passes a slot. Its image is drawn again when a column changed: once a column holds a reading, every slot that passes moves the
whole chart one pixel left - Slint has no blit, so the whole image is redrawn - but a steady reading that already
fills the chart moves nothing and redraws nothing. The scale's labels are models (`trend-ylabels`, `trend-tlabels`):
the time labels never change while the span stays, the value labels only when the axis does. The scripts set the
simulator's noise with `noise F` and check the trend with `expect trend_span` and `expect trend_points`.

*Hist*, beside *Clear*, puts the histogram in the chart's place: the readings since the last clear - those the
statistics beside it describe - in bars one step of the read-out's resolution wide (whole steps merged where they do
not fit, three pixels a bar at least), the count scale up the side, the values under the bars as the read-out writes
them, the mean as a line and one standard deviation either side dashed. Overloads and readings without a number stay
out of the bars. A frame counts the readings that came since the last one; a clear, a REL change or a new resolution
counts again from the memory, and a signal spread over more than 4096 steps doubles the step. *Time* goes back; the
span chip, the cursors and the look-back belong to the time chart. The scripts switch it with `press Histogram` and
check it with `expect trend_hist on|off` (`meter/tests/histogram.txt`).

## Scripts and tests

The script language is at the top of `src/script.rs`. A script starts from the default settings, runs on a
simulated clock (a measurement every 100 ms) and with Slint's time standing still, so two runs give the same
pictures. `tap X Y` touches a place, `press LABEL` the control with that accessible label (a `Btn`'s text, its
first line), `drag` moves a finger; `expect` checks the state and stops the script with its line number when it is
wrong.

- `cargo test` in `meter/`: the model, the layout and the UI itself (a press runs its action, a held finger shows,
  a frame draws only what changed, the brightness slider follows the finger, the keyboard types, the browser asks, a
  long folder scrolls and a drag through it installs nothing, a second finger cancels a held-back press, the value
  under two fingers stays under them).
- `./build.sh test`: every script, the shots in `target/test-shots/`.
- `cargo run -- --ui-bench`: what a frame costs on this machine; `OPEN_DM_UI_STATS=1` with `--live` logs it on the
  meter. The figures are in [performance.md](performance.md).
