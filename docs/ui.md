# The meter's UI

How the screen of `opendm858` (`src/app/meter/`) is built: the model it shows, the Slint screens, the code between them,
how to add a screen, the fonts, and the scripts that test it.

## The parts

- **The model** (`src/app/meter/src/app/`): `App` holds the meter's state - the measurement, the settings, the screen
  (`Screen`), and what is open over it as one stack (`app/overlay.rs`: the lists, the settings, the curtain, the
  keyboard, the install question). What the settings hold - their sections, the groups in each and the rows - is
  `app/settings.rs`; the keyboards, one for each kind of value, `keyboard.rs`. Every input becomes an `Action`;
  `App::run` applies it and takes a measurement. The front panel's keys, the touch screen, the scripts and the command
  FIFO all go this one way, and the UI never changes the state itself. What the curtain shows and does is here too:
  the messages (`messages.rs`), the sheet's way between shut and open (`sheet.rs`), the USB stick (`usb.rs`), the
  screenshot and the log on it (`files.rs`, `logger.rs`), the meter's own time (`clock.rs`).
- **The screens** (`src/app/meter/ui/*.slint`), drawn by Slint's software renderer:

  | File | What |
  |---|---|
  | `main.slint` | the window, 1024 x 600: the rail, the reading and the section under it or a screen in their place, the function keys, what opens over them, in drawing order |
  | `meter.slint` | the `Meter` global: every property the screens show and every callback a touch fires |
  | `theme.slint` | the colours (set from `src/theme.rs`, where each theme is a row of one palette table) and the faces |
  | `grid.slint` | the screen's grid: the edges, the gaps, the twelve key columns, the sizes of a button and a card |
  | `rail.slint`, `keys.slint` | the rail along the top (RUN/HOLD, SINGLE, range, rate, the curtain's handle with what is connected either side of it, REL - on zeroed on the reading on show, or off; a switch of its own that stays on beside MIN, MAX and AVERAGE (they then show the relative readings) and on AUTO, while dB and dBm turn it off - MATH - a list under it of the calculations the read-out shows (as the DM858 defines them, [dm858-protocols.md](dm858-protocols.md#calculations)); on while one is; off on AUTO - and the settings: those three at the rail's right end, the slot beside the handle empty) and the function keys along the bottom |
  | `curtain.slint` | the curtain: the sheet with its tiles, the brightness, the messages or a status tile's details, and its own handle |
  | `reading.slint`, `readout.slint` | the reading card: the value in its cells, its unit, its specification, the bar graph with the limits on it |
  | `section.slint` | the section under the reading: its tabs, and the trend, the histogram, the statistics, the limit test, the power functions' energy, what SENSOR reads by and the 2ND measurement on one frame |
  | `settings.slint` | the settings: the column of sections, the open one's cards and rows, the bar of changes not applied, and a list that hangs under a row's button |
  | `overlays.slint` | the lists of the rail and the curtain, the popup of a newer release, the power key's menu, the toast |
  | `pages.slint` | the screens in the body (Functions, 2ND), the install question, the keyboards |
  | `measure.slint`, `point.slint`, `pickers.slint` | the popups over the settings: the calibration's measurement, a point of a user's sensor, the date and the time |
  | `connections.slint`, `circuit.slint` | the wirings: the posts with the leads to a part, and the circuits Help shows for current and power |
  | `widgets.slint` | the button (`Btn`), text on a baseline, a number hung on a scale's mark, the mark of a list that scrolls |
  | `icons.slint` | the icons: the function keys' symbols, the status glyphs, the chevrons, the limit test's marks, the settings' sections' and the keyboard's backspace, the curtain's tiles' and messages' - drawn once into one image, of which the screen shows pieces (`Icon`) |
  | `fonts/` | Roboto (Apache 2.0), DSEG7 Classic and OpenDM858 Segments (SIL OFL), with their licences |

- **Between them** (`src/app/meter/src/ui/`):
  - `mod.rs`: the platform - one window, the panel, no windowing system - and `SlintView`, which draws a frame,
    takes the touch and runs the actions it asked for.
  - `bind/`: the `App` into the `Meter` global, once a frame, a part of the screen at a time (below); a file for each
    area of the screen - the reading, the section's numbers and its charts, the settings, the curtain, what is open
    over the screen, the pickers. A property set to the value it has costs nothing and redraws nothing, so
    everything is simply set every frame.
  - `actions.rs`: each callback to its `Action`. A list's, a settings row's or a screen's buttons call back with
    their index; the action is looked up in the table `bind/` filled for what is on show.
  - `layout.rs`: what the lists, the screens in the body and the install question show, and where, as `Button`s (place,
    label, value, action, current choice); where the settings' cards and rows go, and the lists under their buttons;
    and what the curtain's tiles and panes say and run. The keyboards place their own keys (`Keyboard::layout`). The
    rail, the reading, the section, the keys and the curtain are laid out in the `.slint` files themselves.
  - `plot.rs`: the trend's grid, statistics, readings and marks - or the histogram - drawn in Rust, again only when
    they change (a noisy trace as a Slint path cost some 35 ms a frame on the meter: the software renderer draws a
    path's whole outline whenever any of it is dirty). `bar.rs`: the bar graph's track - the range, the fill, the
    limits' lines. `under.rs`: where those are drawn - the pixels the screen has under Slint's items (below).
    `scale.rs`: the trend's value axis (three to six round 1-2-5 steps, held steady) and time grid. `hist.rs`: the
    histogram's counts.
  - `icons.rs`: the icons' sheet, drawn once at the start (below). `qr.rs`: the code to scan for the remote page's
    address (version 3, error level M, as a small picture).
  - `fonts.rs`: the value's faces (below). `bench.rs`: `--ui-bench`.

## The main screen

Everything stands on one grid (`grid.slint`): 4 px at the screen's edges, 8 px between things, twelve key columns.
The rail's buttons and the section's tabs are as wide as five key columns shared by four, so their outer edges are
the keys'. A button is 34 px high on the rail and 44 px in the content, and takes a finger on 44 px either way.

- **The reading card.** The value in seven segments at one size, a character a cell, right-aligned to its unit: a
  sign cell, the places its range and rate give it ([resolution.md](resolution.md)), leading places blank. It never
  rescales and never shifts. Beside it the specification the data sheet gives the reading
  ([accuracy.md](accuracy.md)), with what the figure is made of under it - or, in its place and in the warning
  colour, why there is none: warming up, settling after a switch to DC volts from 10 V up or to DC current, uncalibrated
  or beyond the calibration points, overload, no specification. The power functions have no specification: in its place
  stand what the watts came from - the volts and the amps (DC power's means, AC power's RMS), right-aligned on one
  edge, the amps in their range's places, the volts in those of the path's 40 V - and under them AC power's power
  factor and apparent power. A reading without a number says why there instead, and shows nothing derived from it:
  "Overload" with the part past its limit (OL in its line: the amps over their range, or the volts over 40 V), or
  "Unsteady load" for a load that changes at 7 to 12 Hz, where the converters' rebuild cannot follow it: DC power
  keeps its means, which the converters measure whatever the load does; AC power loses its RMS, which come from the
  same rebuild. Power without a calibration of its own keeps its numbers, with "Uncalibrated" under them and where to
  measure it. In AC volts "Unsteady input" stands there for a signal slower than 20 Hz that the RMS converter cannot
  follow (from 13 Hz down).
  In DC volts, at its foot, the
  input impedance in effect: 10 MOhm on 100 mV and 1 V (the divider; more than 10 GOhm with Measurement > Input
  impedance), 11.2 MOhm from 10 V up; over it, in the warning colour, "Peaks over range" when the reading is OL for
  its peaks, not its value: the input swings past where the 100 mV range's amplifier clips - and in AC volts and AC
  current, alone, when a wave's crest runs AD2 to its rail ([dm858-measurement.md](dm858-measurement.md)), as in
  frequency and period, over the other value, when the input's volts are over their range. Power says it in its
  column, with the limit: "peaks over 250 mA". In DC and AC current the same line says "Too much current: 150 mA" once
  the front end is off the shunt of a range set by hand, and over 7 A the time left, "Over 7 A: switch off in 24 s"
  ([components/FrontEnd.md](components/FrontEnd.md#too-much-current)); power says both in its column. While dB is on,
  SET 0 dB stands at the foot: it
  makes the level on show the dB reference, so it reads 0 dB (Measurement's dB reference follows), and the one line
  over it is the warning, else the input impedance. Resistance has 4W there, lit while it
  reads 4-wire; a tap switches between 2-wire and 4-wire. DC power has SENSE at the foot right of its column, lit while
  the volts are read at the load through Sense HI
  ([components/DCPower.md](components/DCPower.md#the-volts-at-the-load)); a tap switches, and the meter keeps it.
  With Sense HI open the volts and the watts have no number: "Sense HI open", and under it what to do. Frequency and
  period are one measurement, the counter's: the one that is not the reading stands there, at the specification's size -
  the period beside a frequency, the frequency beside a period - and a tap makes it the reading. The
  limit test is a tab of the section (below); the rail has no TRIGGER
  (RUN, SINGLE and HOLD are there; the panel's TRIG key takes one reading, as SINGLE does). Across the card's foot
  the bar graph: continuous, from zero to the newest conversion, the limits as lines on it - none while dB or dBm is
  on, as its scale stays in volts and they are decibels. Its scale runs to where
  the range overloads; those of DC volts to 10 V and AC volts to 1 V run on to the 140 % they show when set by hand,
  that last part in the track's darker shade and the fill orange there. On an overload the whole track is red, as
  wherever the reading has no number (Sense HI open, an input that keeps moving) - and for
  300 ms after a conversion with peaks over its range, so the conversions between a clipped swing's peaks, which
  look sound and are not, never show. The power functions' scale is in watts, to where their amps overload at the
  volts' 40 V; DC power's from the centre. A frequency and a period
  have no bar: the duty cycle and the pulse width stand there.
- **The section** under it shows one of seven views on one frame, picked by its tabs (`App::section`, kept in the
  settings): the trend, the histogram, the statistics, the limit test, the energy in the power functions, what SENSOR
  reads by while it measures, and the 2ND measurement where the front end has one, which is the simulated one
  (`App::section_shown`: elsewhere the trend stands for the last three). The tab row says what CLEAR resets ("65322
  readings in 54:26") and, while REL is on, the reference the values are shown against. Cursors and a look back belong
  to the trend: another tab returns it to now.
  - *Trend:* the readings in columns of time; behind them the average since the last clear as a line and one
    standard deviation either side of it as a band; the limits as lines, REL's zero dashed. At its right the
    highest, the average and the lowest reading as arrows on the plot's own scale with their values, and the
    deviation beside its band's edge. The value scale follows the readings down to one count of the read-out's last
    digit from top to bottom, so it resolves a tenth of that digit - the place the average and the deviation are
    written in - and the noise under the last digit shows as what it is. A tap stops it and sets a cursor, a second one
    a window (the marks and the count then cover the readings between them), a drag pans (back to now it is live again),
    LIVE returns to now. The span is set in *Display*, or smoothly by two fingers to any span between.
  - *Histogram:* the readings since the last clear, counted in steps of a tenth of the read-out's last digit and
    shown in at most forty bars of a round width: a tenth of a count each where the readings are that close, else
    two tenths, half a count, a count, two counts and so on. The scale is in percent of the readings and settles as
    they pile up: its top is a step of a ladder, up as soon as a bar passes it and down only once the tallest bar is
    well under the step below. The average, the deviation's band and the limits as on the trend. Overloads and
    readings without a number stay out of the bars. A clear, a REL change or a new resolution counts again from the
    memory, and a signal spread over more than 4096 steps doubles the step.
  - *Statistics:* three columns by what they tell, a name at the left and its value right-aligned on one edge with
    its unit hung after it:
    - where the readings are: the highest, the average and the lowest, top to bottom as on the trend's strip, with
      when the highest and the lowest came under their names (the time since the first reading counted);
    - how far they spread: peak to peak beside the highest, the standard deviation beside the average;
    - how they came: the drift a minute (the slope of the line through the readings, in the places of the range's
      specification), the readings a second, and the readings left out of the statistics (overloads, a counter without
      a signal) while there are any.

    The readings' values are in the reading's places, the average and the deviation one place finer; the others
    carry a figure space for that place, so a column's points line up and nothing moves as they change. The rows
    spread over the frame at every height the section has: the first row's digits on its top line, the last row on
    its bottom line, the middle one halfway. The Energy view uses the same grid.
  - *Limits:* the limit test ([The limit test](#the-limit-test)): its lamp, where the reading stands in the window,
    the parts it judged since the last clear, the test and its limits. While it is on, its tab carries a dot in the
    verdict's colour on every view.
  - *Energy* (DC and AC power): the power and the current summed over the time measured, since the energy's own
    RESET or the function's start - CLEAR, the readings', leaves it - in the statistics' grid: the energy, the charge
    (AC power's from the RMS current) and the time measured, the sums in five digits; the average power and current
    over that time, and when the count began (its date too from the next day on); and, while there was any, the time
    the readings had no number, which the sums leave out (`core::energy`). It counts while the readings run free, not
    while held or triggered.
  - *Sensor* (while SENSOR measures): what it reads by ([The Sensor tab](#the-sensor-tab)).
  - *2nd:* a second function on the same input: its function (a button that opens the functions to pick from),
    SWAP, its value and its own trend. While it measures, its tab carries a dot on every view.
- **The function keys** along the bottom: DC and AC volts, current and power, then resistance, capacitance,
  continuity, the diode, the counter and the sensor. Resistance and the counter are a key each for two functions -
  2-wire and 4-wire, frequency and period - and measure the one measuring, else the one last measured
  (`App::key_function`, kept in the settings); the reading card switches between the two. Resistance's key reads RES
  whichever it measures (the card's 4W says which); the counter's is named for the one it stands for, FREQ or PERIOD.
  The power functions' ranges are the amps', all of them on autorange.

### The limit test

The section's Limits tab (`LimitsView` in `section.slint`, `bind::push_limits`), in the statistics' grid:
- *The lamp* at the left, from the first row's digits' top to the second row's baseline: PASS filled green and FAIL
  filled red once the verdict has held for the steady time - a part judged, the chime's moment - and outlined in
  their colour while it settles; Off, or a dash while the test is on and has nothing to judge (an overload, no
  reading), in a button's outline.
- *The window ruler* under it, on the third row's digits: the window between the limits in its middle two thirds (a
  quarter of the window's width either side; limits alike get a window 2 % of their value wide), in the bar graph's
  colours - the track's for the window, the over-range's quieter grey either side, the limits as lines in their
  colour. The needle marks the value judged, an arrow at the ruler's end one past it; a line under the track spans the
  lowest to the highest part judged. It reads the reading while the test is off too, against the limits it would
  use. Between the lamp and the ruler why, in the reading's own unit and places: how far the value judged - the
  reading as shown, less REL's reference - is inside the nearer limit, or past the one it failed.
- *The parts* in the middle, judged since the readings started over (CLEAR on the tab row, a new segment): passed,
  with the passed share after it, failed under the low limit and failed over the high one. A part is a verdict that
  held for the steady time (`limit_sound::Parts`), counted once whatever sounds: so moving the probes from part to
  part is no fail, and a part left on them counts once. The tab row says how many: "36 parts in 4:10".
- *The test and its limits* at the right: the rows Settings > Measurement has (`settings::limit_rows`), without their
  lines of explanation, each centred on its row of digits. They are the settings' own components and their taps go
  through the same tables while the settings are shut; the keyboard opens over the screen and goes back to the tab.
  The limits are typed and shown in the unit of the value they judge (`keyboard::limit_units`): the function's, a
  user's sensor's own, decibels while dB or dBm is on. They go to a fifth past the function's largest reading
  (`core::ranges::limit_to`), below zero for DC and, as REL's difference goes either way, for any function while REL is
  on.

The decision rule is simple acceptance (ILAC G8:09/2019, a guard band of zero): the verdict is PASS when the reading
as the read-out shows it - REL's reference taken off, in dB while dB is on - lies within the limits, both included, and
FAIL past either. The reading's specification is not taken off the window, so for a reading within it of a limit the
verdict is a risk shared with the user; for a margin, set the limits inside the tolerance by the specification shown
beside the reading. Settings > Measurement says it under the test's switch.

The view's rows stand on the frame's foot, 58 px apart, while the bar graph is on: switching the test on adds the bar
graph's row of the limits' values and moves the section's top down, and the view stays where the finger is. Without
the bar graph they spread over the frame like the statistics'.

While the test is on, the tab's name carries a dot in the verdict's colour (as the 2nd's while it measures), so the
verdict shows from every view; the bar graph's fill turns a quieter red on FAIL. The test's sound - On PASS (Off,
Chime), On FAIL (Off, Once, Repeat), Steady for (0.5 s, 1 s, 2 s, or one typed on the fourth button, which then shows
it) and Length (Short, Medium, Long) - is in Settings > Sound, under Limit test. With the beeper off the sound's rows
say so and can do nothing; the steady time and the length neither while nothing sounds.

The sound (`app/limit_sound.rs`) plays once a verdict has held for the steady time, never for as long as a reading
fails: the chime - the beeper's tone, a quarter note's rest, a fifth over it half as long again - when PASS has held,
armed by any reading that is not PASS (a FAIL, an overload, the probes off), so every new part chimes and a part
that stays chimes once; FAIL's note - an octave under the tone, twice a note long - when FAIL has held, once (armed by
any reading that is not FAIL) or again every 2 s while it holds. An overload and no reading are no verdict. The app
looks at the newest reading of the function on show each frame (`measure`); the buzzer's thread plays a tune's notes
at their own pitches over whatever sounds, then does what the core's beeper last asked again (`beep.rs`). A choice is
heard as it is picked, as a Tone is. Scripts check `expect tune` (chime, fail, none) and `expect tunes` (how many).

### The Sensor tab

While SENSOR measures, the section has a Sensor tab (`SensorView` in `section.slint`, `bind::push_sensor_rows`), and
the range button - which says what SENSOR reads by: `TC K`, `RTD 4W`, a user's sensor by its name - opens it. At the
left the categories (Thermocouple, RTD, Thermistor, 1N4148, Your sensors): a tap reads by that one at once - the
thermocouple last used, the user's sensor last used. At the right the category's settings, the rows Settings >
Measurement > Temperature has (`settings::sensor_tab_rows`, without their lines): a thermocouple's eight types in one
row and its junction, an RTD's curve, R0 and wires, a thermistor's part (R25 and B on the beta model) and wires, the
1N4148's line. Your sensors are tiles - the one in use lit, a tap reads by it - with EDIT (its page in Settings) and
NEW beside them.

## The curtain

A sheet that comes down from the rail's handle to the function keys, which stay in sight and in use under it
(`curtain.slint`; the design it is built to is `design/demo`). On the screen's ground, on the keys' grid:

- **At the left** the time and the date in the meter's own time ([RTC.md](components/RTC.md)); six switches that
  wear their state - the beeper (it mutes every beep), the touch lock, a screenshot and the readings' log (both to a
  USB stick, and without one they say so and do nothing), the theme (its list opens over the messages' place), and
  remote control with who watches; the brightness; and six status tiles that say how things stand in a line or two
  and open their details: accuracy (the state, the specification in use, the front end's temperature and its
  drift, or its age once it was read a while ago - the converter chip's own sensor,
  [accuracy.md](accuracy.md#the-warm-up)), the network, the USB stick, the software, power, and All settings (the
  settings, on the section shown last).
  A tile is a button two keys wide: what is on is the rail's blue, the status tile whose details are open wears an
  open list's outline, one that opens something carries a mark in its corner, a state that is a warning is in the
  warning colour.
- **At the right** the messages, or the details of the status tile that was tapped in their place (a pane, one flat
  card: its facts as a name and a value, a note, its commands; the network's has the remote page's address as a
  code to scan). No pop-ups: details open in place, and CLOSE or the same tile brings the messages back.
- **The messages** are of two kinds (`app/messages.rs`). What *holds* stays until it ends and cannot be cleared: a
  browser that has the controls (TAKE BACK blocks remote control), a clock that lost its time (SET opens Date & time
  in the settings), warming up, no calibration, an update on offer (DOWNLOAD), a log that runs (STOP). What *happened*
  is a line with its time (and its day, when that is not today), the newest first, and CLEAR ALL takes them all: the
  warm-up's end, a stick put in or ejected or pulled, a screenshot saved, a log stopped, a fault of the front end. The
  same thing again is one line that counts ("3 times since 14:02"). Each has one command at most; one with more to say
  opens its pane at a tap. A refused action is a toast, not a message; a toast goes by itself after three seconds, an
  error's after six.
- **The handle** is the middle of the rail, from the screen's top to the rail's foot. Its pill takes the colour of
  what waits: a warning's or an error's while one holds or came unseen, bright for anything else not looked at
  yet, grey otherwise. Opening and closing the curtain is looking at its messages.
- **It opens and closes** at a tap on the rail's handle or on its own along its lower edge, and it follows a finger
  that pulls either: let go, it goes on to the end it was flicked at, or the one it is nearer to
  (`app/sheet.rs`: the edge under the finger, the finger's speed over its last 80 ms, then the rest of the way by
  itself in a third of a second). It closes with Back (a pane first), with a key that goes to a page, when the
  settings open in its place, and by itself after a minute left alone. On its way the screen under it stays in use: the
  curtain is open - its tiles work, the screen under it does not - only once it is let go for that end.
- **The touch lock** closes the curtain and takes the panel's fingers off the screen: a tap says how to unlock, and
  two seconds on the handle - a padlock now, with a bar under it that fills - unlock. The front panel's keys and
  the remote page keep working (the page can unlock at the tile), and a restart starts unlocked.
- **Power** has RESTART and SHUT DOWN, each armed by a first tap for three seconds and done by a second
  (`/sbin/reboot` and `/sbin/poweroff`, which go through the panel's controller). A log that runs is closed first.
- **The power key** of the front panel opens the power menu (`Overlay::PowerMenu`, `PowerDialog` in
  `overlays.slint`): over the dimmed screen, SHUT DOWN and RESTART as two tiles on the function keys' columns 3-8 and
  CANCEL under them. A tile acts at once - the menu is the question - through the same commands as the Power pane;
  CANCEL, a tap outside the card and Back close it, and the key pressed again while it is open shuts down. It opens
  over whatever is open, which stays under it, and takes the panel's fingers through the touch lock (the key was
  pressed on purpose). The panel's controller switches the meter off by itself some 15 s after the press: a cancel
  tells it to stop (`POWER_CMD CANCEL`, sent by the live loop: `App::take_power_cancel`), and nothing else does - a
  menu left alone, or an app that hangs, leaves the controller's switch-off to happen
  ([dm858-protocols.md](dm858-protocols.md)).

What a tile says and runs is `layout::curtain_tiles`, a pane `layout::curtain_pane`; `bind/curtain.rs` shows them
(`push_curtain`) and fills the tables the callbacks look their actions up in. While all of the sheet is down the
reading and the section are not drawn, the section - its chart is the most there is to set - is not worked out, and
the bar graph has no frames of its own: the meter draws the curtain alone, and with nothing on it changing it draws
nothing. So it is under a page in the reading's place; and with the sheet only part of the way down over the bar
graph, the track is painted into its band and left for the drawing that brings it back into sight.

## A frame, and a touch

On the meter (`src/live.rs`) each turn measures, reads the touch screen and the front panel, and draws: `bind/`
sets the properties, Slint redraws what changed into a frame of our own, and only those rectangles are copied into
the framebuffer's two buffers. The reading is drawn twenty times a second and the bar graph whenever its conversion
moved it a pixel - copied into the frame with no drawing of the screen at all (below); the section under the reading
- the chart, the statistics, the count - ten times a second, and at once with whatever the user does. A finger goes the
  other way: evdev (`src/input/touch.rs`) gives every finger's down,
move and up; `SlintView::touches` hands one finger to Slint as pointer events, so a held button shows pressed and a
slider follows the finger, keeps one on the trend's grid and two of them for the chart (below); the callbacks
they fire and the chart's gestures queue actions, which run on the `App` right after.

The curtain's sheet under a finger, or on its way by itself, has frames of its own like the bar's
(`View::sheet_frame`): where it is now is drawn alone at every vblank, and those flips leave the pace be, so the
reading and the section go on at theirs under it. The frame in which it comes into sight, gets all the way down or
leaves there is everything's.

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
- **One finger on the trend's grid** is the chart's, not Slint's: lifted on the grid before it moved 6 px across it
  taps (a cursor where it came down, or the double tap), moved across further it pans the time, a pixel of the finger
  a column, from the moment it passed the 6 px. A second finger makes it a gesture of two from where both fingers
  are. Slint does not follow it because a `TouchArea` over the grid has the screen draw the grid's place again at
  every step of the finger, on top of the chart's own drawing: a pan with one finger would draw half as much again
  as one with two.
- **A gesture on the trend** acts on the chart if the fingers' midpoint starts on its plot (`trend-grid-x/y`,
  `trend-points`, `trend-rows`), on the main screen with nothing open over it and the trend on show; anywhere else it
  does nothing. Two fingers are a spread across, a spread up and down (each taken as 40 px at least) and a midpoint,
  and each of three motions acts on its own once it has passed 16 px, at any moment of the gesture and from where it
  is then, until a finger lifts: the spread across zooms the span, the spread up and down magnifies the values, the
  midpoint moving across pans the time. A pinch across, then up and down, then on a slant, is one gesture; fingers
  that drift a little as they pan stay within the 16 px and change nothing else. The span follows its spread smoothly
  - the span when the zoom joined times that spread over the one now, so twice as far apart is half the span - from
  10 s up, on a grid of 32 steps an octave (a pixel's jitter moves nothing) that lands on a preset within half a step
  (`Trend::zoom`); asked for the whole history or more from a view that showed less of it, it is All, and a view
  longer than the history (a long span over few readings) goes no further than 4 h. The values are magnified the same
  way over their fitted scale (`Trend::zoom_y`): the axis on show is its span over the magnification, about the
  average of the readings on show - the middle of the trace, wherever the fitted scale has its middle (headroom,
  round divisions, the limits kept in view, wider readings it still holds) - so Auto stays Auto and the trace stays
  in the chart as it pans and the readings come, and no further in than a count of the last digit, the finest a
  fitted scale goes. The value axis is never panned: the midpoint moving up and down does nothing. A pan or a zoom
  that asks for now or later makes the chart live again, on its span and its magnification (`Trend::look_at`). Moves
  are judged a frame at a time (both fingers' steps of a frame, then `Gestures::flush`): one finger's step alone
  would look like a pinch.
- **The curtain's handles and the lock** are the screen's own, before the recognizer (`SlintView::pull`,
  `SlintView::shut_out`): a finger that comes down on a handle has the sheet until it lifts, whatever it does
  meanwhile, and nothing of it reaches Slint (the handles' own taps are a script's and the remote page's). With
  something open over the screen or over the curtain it does not: a touch there closes that first, like a touch
  anywhere else. While the touch screen is locked a finger of the panel reaches nothing from the moment it comes
  down until it lifts, also once the screen has unlocked under it - so the finger that unlocked does not open the
  curtain as it lifts.
- **The pointer is Slint's touch** (`platform::InternalEvent::Touch`, from `i-slint-core`, pinned with Slint): a
  press, its moves and its release, each with the time the finger was there. The panel stamps its events, and the
  touch reader gives each step its age when it was read (`input::touch`). A frame's drawing lets several steps
  gather, and the loop hands them to Slint a millisecond apart: timed by that delivery, 8 px every 8 ms read as
  8000 px/s and a small flick ran the settings to their end. Timed by their stamps, 1000 px/s glides on some 200 px
  (Android's fling, Slint's on Linux) and 3000 px/s some 1300. Steps without a stamp - a script's, the remote
  page's - are timed by their delivery.
- **The cancel**: `PointerExited`, then the touch ended far outside the window. The first drops a `TouchArea`'s
  press without `clicked`; the release that ends the touch clears a press a `Flickable` still holds back (its first
  100 ms), and off the window it clicks nothing (Slint's own cancel is a release where the finger is). The
  brightness slider keeps the value it shows on a cancel.
- **The double tap** is the trend's own (`Trend::tap`): a tap within 400 ms and 20 px of the last one resets the view
  instead of setting a cursor, so no tap waits to see whether a second follows.
- **Lists that scroll:** the settings' pane and the lists put their rows in a `Flickable`, its
  `content-y` two-way bound to a property of the meter global (`settings-scroll`, `list-scroll`) so
  the meter starts a new page at the top and a script can scroll it. One longer than its room shows a thin bar at its
  right, as long as the share of its rows in sight (`ScrollMark`). A list whose rows fit passes presses on at once and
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
on the network may watch the screen, and *Network → Remote access → Remote control* in the settings lets the browser
use the meter -
panel and browser work side by side, and a browser's tap takes the same path as a finger. Control is off by default;
without it the server refuses touches, commands and uploads, and the page only shows the screen. No password, like the
meter's SSH; the changed rectangles are only encoded while a browser watches, so a meter nobody watches pays nothing
for it.

The page polls as fast as the screen changes: a poll that finds the screen unchanged answers `304` with no body
(only the frame's ETag travels), and frames are encoded at most 30 a second - a reading appears in the browser
well under a tenth of a second after the meter shows it. Run the release build: the debug one encodes three times
slower.

The page also installs updates over the network: its *Upload & install* row sends the GEL to
`POST /update`, and the meter asks "Install this update?" on its screen - the same question and the same refusals
(backups, unknown names) as the file browser. The same goes through the command FIFO: `install PATH` is a script
line like any other.

The Wi-Fi settings are a page of the settings' Network section (*Network → Wi-Fi*): the switch; the networks the stick
sees, a tile each (the `iw` scan, the strongest first, a padlock on the secured - a touch picks one, and the page
stays); LOOK AGAIN; another network's name, typed (a hidden network's too); and the chosen network's password on the
letters, and FORGET. APPLY joins the network - or leaves it, with Wi-Fi off - and the rail carries the Wi-Fi glyph with
its signal beside the wired network's while it has joined one. The name goes to wpa_supplicant in hex, and the password
as the key made of it (`net::wpa_conf`): its file knows no escapes, so either may hold any character.
`OPEN_DM_FAKE_WLAN=1` reports a stick on a PC - for the UI previews and the scripts (`=1.2.3.4` sets its address).
On the meter a thread looks at the stick once a second (`net::watch_wifi`, `net::StickFollow`): one that is there at the
start or is put in later joins the network, one pulled out leaves nothing behind. Gone between two looks, or back as
another interface, is a drop, and three in a minute - a hub without power of its own, which the radio's start takes off
the bus each time wpa_supplicant starts it again - stop the supplicant and the stick's radio until the next APPLY, with
a line in the curtain's list.
The wired settings (*Network → Wired*) belong to the wire, and the wire is where the cable is: the meter's own socket
or a USB Ethernet adapter's. On the meter a thread looks once a second (`net::watch_wire`); when the cable has moved
and stayed for two looks (`net::WireFollow`, `net::pick_wire`: the meter's own socket first), the interface it
left gives up its DHCP client and its address and the other takes the settings, and the curtain's list gets a line.
At the start the boot script makes the same choice (`rcS`), and the thread waits until it has.
The wire and Wi-Fi may both be in use: `etc/udhcpc.script` gives each link its address, its way out - the wire's first,
while its cable is in - and its name and time servers, from a lease or from the static settings.

## The settings

The whole screen, on its ground (`settings.slint`; the design it is built to is `design/demo`). The Utility key,
the rail's last button and the curtain's All settings open it on the section shown last; the Display key on
Display. In the rail's row the title - a section's name, a page's after it - with BACK on a page and CLOSE.

- **The sections** in a column at the left, 56 px each: Measurement, Calibration, Display, Sound, Network, Date &
  time, USB stick, Updates, System, Help, About. The column scrolls: it holds more than the screen, and the last one it
  shows is cut at the screen's foot to say so; a section opened by a key or a script is scrolled into sight. The open
  one stands on a piece of the cards' colour; a dot beside one says it wants a look - the warning colour while the
  network has no link or changes wait for APPLY, or the clock is not set; the text's while a release is on offer
  (`settings::dots`).
- **The open section** at the right, in groups: each a card under a small title, a report above them where the
  section has something to say (the address the meter has and by what; no Wi-Fi stick; the clock not set). The pane
  scrolls when they are taller than it.
- **A row** is 56 px tall, 72 with a dim line under its name where there is something to add (Android's list sizes):
  its name at the card's left edge, and what it holds at the right edge, 40 px tall and in the row's middle. What can
  be touched has a body and what is only read is bare text: a switch; a choice of two to four (Off, 1 min, 5 min, 15
  min); a button with an arrow that opens a list under it (the filter, the theme, the value's face, the trend's span,
  the sensor type); a box with the value in it that opens its keyboard; a tile that opens a page of its own (the
  Network section's Wired, Wi-Fi, Remote access and Programs, each with what it is now; the hardware); a command
  (CHECK, EJECT, RESTART); a fact; the brightness slider. A row that can do nothing now is dimmed
  (the limits while the limit test is off). A script presses a row's control by the row's name - a choice's buttons by
  `name: option`, `Scale: Range`.
- **A page's list** - the Wi-Fi networks in range, Help's topics - is tiles on its card as the calibration's are:
  48 px (64 with a line under the name), 4 px apart, a tone over the card and no outline, the chosen one tinted with
  the bar's colour.
- **A list hangs under its button:** its choices the same tiles (48 px, 64 with a line under their name), 4 px apart
  in a panel 4 px round them, their right edge on the button's, starting a little under it; over the button where it
  does not fit below, else on the side with the more room, scrolling (`layout::settings_list`). A tap beside it closes
  it.
- **The network's changes wait:** the wired settings and the Wi-Fi network are kept as they are typed, and a bar at
  the pane's foot says they are not applied, with DISCARD and APPLY - on the Network section and its pages, where they
  were made.
  Only APPLY sets the interfaces up; until then nothing is saved (`App::settings_pending`).
- **A command that cannot be undone waits for a second tap:** RESTART, SHUT DOWN, FORGET (the Wi-Fi network) and
  RESET (every setting as a new install has it, the network too, applied at once) turn to CONFIRM in the warning
  colour for three seconds, and another section lets them go.
- **Bar graph** (Display, on as it starts): off, the reading card ends under the digits and the section under it
  takes the room. A counter keeps the card's band for what it shows there (a duty cycle, a pulse width).
- **Files** (USB stick; also FILES in the curtain's USB pane and Updates' From the USB stick): the whole stick, a
  folder at a time, as a file manager lists it (`app::stick_files`) - how many things it holds and the room left over
  column heads (Name, Size, Changed: a touch sorts by one, again the other way; folders always first), then a line for
  each thing: its kind's icon, its name, its size or how many things it holds, when it changed, and its menu's dots.
  A touch on a folder opens it; on a file, its menu - the meter shows no file's contents. The menu: Install for an
  update (the install question first), Rename on the letters' keyboard (a name its folder has already is refused - FAT
  does not tell capitals apart) and Delete (a second tap; a folder with what is in it, on a worker, never the one the
  running log is written in). The folder that is open has no commands of its own. BACK walks up a folder at a
  time. What is hidden (a dot first) and the system's own folders are left out; a folder on show is read again every
  two seconds. The meter's web page lists the same folders and downloads their files while *Remote control* is on.
- **A newer release** pops up as the calibration's measurement popup does: one box over the screen dimmed, its tab
  strip inside its outline (`UpdatePopup`, `App::update_words`). *Update*: the version and what it is (a new release,
  an early version), when it came out, its size, the version this meter has and the channel, then what DOWNLOAD does -
  or how far the download is, or why it failed. *What's new*: the release's notes, a heading per part
  and its points a list with a bullet each, scrolling (`layout::note_layout` wraps them by the pixel). LATER at its
  foot's left puts the version off until the next start; DOWNLOAD at its right, dim while it downloads. *What's new*
  in Updates and in the curtain's Software pane opens it on its notes, over them. A version tapped in *Updates > Older
  versions* opens the same popup as *An older version*, with CLOSE in LATER's place.
- **Dim when idle** (Display): after 1, 5 or 15 minutes without a touch or a key the backlight goes down to 10 %.
  A touch only wakes it - it presses nothing it could not see, whatever the finger does until it lifts
  (`SlintView::waking`) - and a key wakes it and acts.
- **Temperature** (Measurement): the sensor type, and what it takes. An RTD: its curve, by its alpha - 385 to
  IEC 60751 as it starts, 385 to DIN 43760, 391 or 392, the four the stock has - and its R0 (100 ohm, a Pt100, as
  it starts; 49 to 2100 ohm). A thermistor: its part, from a list - YSI's 44000 series on their Steinhart-Hart
  curves, 100 ohm to 1 Mohm, each +/-0.1 C part named with its +/-0.2 C twin (`YSI 44004 / 44033`) and the beta that
  tells the two 10 kohm parts apart, then common parts on the beta model (generic 10k and 100k 3950 probes,
  Semitec, Murata, Vishay and TDK parts), which set its R25 and B, or the two typed. Either reads on
  two wires or four (Wires; four: the sense pair to the sensor too, and the reading card says `RTD 4W`). A
  thermocouple: its cold junction, measured beside the jacks or fixed at a temperature typed (-20 to 80 C, 20 C as
  it starts). The 1N4148: its line's point, set by typing the temperature it is at now (its forward voltage now is
  taken), and its slope, -2 mV/K as it starts. Each row's note says what the sensor reads now, in the Sensor
  function.
- **Tone** (Sound): the beeper's tone - 1, 2, 3 or 4 kHz, the stock's 2 kHz as it starts; a pick beeps once in it.
  The stock's duty cycle, 90 %, is kept at every tone (`src/app/meter/src/app/beep.rs`).
- **dB and dBm** (Measurement): the dB reference (a power in dBm, -120 to 120, 0 as the DM858 starts; SET 0 dB in
  the reading card takes it from the reading) and the reference resistance (2 to 8000 Ω, 600 Ω as it starts) that dBm
  and dB take the power in.
- **Temperature checks after warm-up** (Measurement, off as it starts): once the meter has warmed up the front end's
  temperature is read again only after a function change; on, every 5 minutes, a short pause in the readings each
  time ([accuracy.md](accuracy.md#the-warm-up)).
- **Board configuration** (Measurement): which of the stock's two HY3131 rows the DC volt 100 mV and 1 V ranges take
  - the stock's `CFGVER`. Auto is the meter's own (`CFG_VER` of its `productconfig.ini`, 0 without one), the one it
  was calibrated with; 0 or 1 set it by hand, for a board whose stored value is wrong (Rigol's answer to a DM858
  that autoranged wrong was `SYSTem:CFGVER 1`). The front end takes it at once.
- **Current fuses** (Measurement): where the ranges of current and power end, 3 A or 10 A. The current's path is the
  same on the DM858 and the DM858E but for the fuses. As it starts this goes by the model: 10 A on a DM858, 3 A on a
  DM858E and on a meter that names none (`model::ten_amps`). 3 A holds at once; 10 A first asks whether both fuses are
  for it, the one on the front and the one inside. A range in use that is gone goes to AUTO.

### User sensors

Measurement > User sensors (`app::usens`, `settings::user_sensors_page`): curves of the user's own, from what the
meter measures to any unit - a 4-20 mA pressure transmitter to bar, a humidity probe's volts to %RH. NEW first, then a
tile each (what it reads to what, how many points; In use). A sensor's page:
- **Sensor:** its name, what it reads (DC volts, DC current, resistance 2-wire or 4-wire, frequency), its unit, DELETE.
- **Curve:** drawn (`ui/uscurve.rs`, a picture like Help's drawings): its outputs on whole steps at the left, a row of
  dots each, the inputs under the first and the last point, the curve solid among the points and dashed past them;
  while SENSOR reads by it, the input now is a line across, its point ringed (in the warning colour past the points).
  Between the points it runs as lines from point to point or as a least-squares fit of degree 1 to 3 (`dmm`'s
  `core::curve`, the input scaled to -1..1 so the equations stay well conditioned); the fit says by how much it misses
  its points. Past the first and the last point it carries on, and the reading is marked extrapolated.
- **Points:** ADD on their title's line - a command on the whole list, never a row - and a tile each: the input, how
  and when it was made, the output. A point's popup (`ui/point.slint`): measured - the meter reads the sensor's
  function while it shows, MEASURE takes the mean of 32 steady readings and their deviation - or typed; the output
  typed; DELETE while the curve keeps two. Its Help: the function's wiring, or on DC current the amps Help with the
  sensor in the drawings and its 4-20 mA loop.

SENSOR reading by one (the Sensor tab, the sensor lists) reads its input in its function and gives the curve's output
in its unit, 4 1/2 digits on the full scale of its points' largest output. The block beside it gives the meter's part
of the uncertainty in the sensor's unit - the input's specification through the curve's slope there; the points' own
references are not in it - what the input reads, and the curve in use, or Extrapolated and from which point. OL past
the input function's top range. The sensors are kept beside the settings, in `sensors.txt`, whole or not at all.

### Calibration

One calibration, which every function reads by (`hal::dm858::calibration`, `app/calibration.rs`): the stock's
calibration files, read once and never written
([dm858-hy3131.md](dm858-hy3131.md#calibration-files-and-the-decode)), with the user's measurements in them. There is
no switch to another one: what a value reads by is chosen value by value, and the factory's point stays one of the
choices.

- **The section:** a line on what the meter reads by (the values on the user's measurements, the ranges they are in,
  the newest of them, those left inactive - or the factory's everywhere); a tile per part of it - each function's
  ranges (resistance's 2-wire and 4-wire together) with its span and how many of its ranges are the user's,
  Frequency's crystal, Power's steps; and EXPORT, which puts the factory's files as they are, the user's file and
  every value of every range in a table (`points.csv`) on the USB stick, in `OpenDM858/calibration/` and a folder of
  the date and time.
- **A function's page** has a tile per range that has a file, with how many of its values are the user's and the
  newest measurement's day (resistance's under 2-wire and 4-wire). BACK climbs a level at a time.
- **A range's page:** the range as a scale - its points where they stand: the factory's, the inactive, the user's,
  and the places nobody has measured (where a range shows to 140 %, DC volts to 10 V and AC volts to 1 V, at 130 % - and
  -130 % on DC: a point there takes the calibrated span past the factory's full scale). Then a card per value, the
  largest first: its header (the value, its lines' columns, "+" for a new measurement) and its choice list - the
  user's measurements, the newest first (when, the reference's exact value, its uncertainty, the count and the
  readings' spread; a menu: Edit, Delete it - two taps), the factory's point (its file and count), and Inactive (the
  range reads between the values around it). A tap makes one the value's; a value without a choice reads by its
  newest measurement, else the factory's point. ADD measures a value of the user's own; RESET, two taps, gives the
  whole range back to the factory's points (the measurements stay listed).
- **The measurement popup** ("+", ADD, Edit): the value, how it is made - Measured (the meter reads the reference on
  the input: the function's range at Slow, the filter and dB off, readings that have not settled skipped, the mean
  of 32 as the converter's count) or Typed (the count, from a record) -, the reference's exact value (as its
  certificate gives it; the value until changed), its uncertainty (% of the value plus a floor: needed for OK; a new
  measurement starts with the newest one's on the range), the reading now and then the count with its spread.
  MEASURE takes it, as often as wanted; OK keeps it; CANCEL leaves everything as it was. A zero is measured with HI
  shorted to LO. The Help tab draws the wiring (the Connections widget) with its steps and says what each field means.
- **Frequency:** the counter's crystal, its error against the nominal 4.9152 MHz - the figure in use and whose it
  is; the meter's own, timed against NTP (this run's or one kept from an earlier one) and the factory's (from its
  frequency file); and Yours, typed in ppm, which goes before the meter's own until BACK TO AUTOMATIC.
- **A reading on a value of the user's** carries what that measurement adds - its reference's uncertainty and its own
  scatter - on top of the data sheet's figure, and the line that gave the period reads "My calibration + 0.002 % + 3 µV"
  in place of "1 year" ([accuracy.md](accuracy.md#on-the-users-own-calibration)).
- **Power** (the last tile; [components/DCPower.md](components/DCPower.md#the-firmware)): the amps' scale is AC
  current's calibration, so its steps take what power adds - each a page with the wiring drawn, ZERO or MEASURE,
  where it is while it measures, and what it found beside what power reads by the calibration in use, with SAVE and
  AGAIN:
  - **Zeros**, every lead out: DC volts and DC current look that nothing is on the inputs, then DC power runs on each
    range from 10 A down and takes the amps' zero there and the volts' (their mean over the ranges) - about a minute;
  - **the volts' scale**, 1 V to 40 V on HI and LO: DC volts reads the reference before DC power's count, and again
    after it to refuse a source that jumped (0.2 %) - only a check: DC current right after DC power reads low for a
    while;
  - **AD2's reference ratio** from 1 A up, 0.1 A or more in through A and out of LO: DC current likewise, power on the
    range DC current read it on - on zeros taken within 15 minutes, as power's zero there moves while currents warm
    the meter and the ratio would take a stale one for gain.

### Help

How to wire each function (`app::wiring`, the Connections widget `ui/connections.slint`): a tile per topic - DC and
AC volts, frequency and period, DC and AC current, resistance 2-wire and 4-wire, continuity, capacitance, the diode,
temperature by a thermocouple and by an RTD or a thermistor on two wires or four, DC power with and without SENSE,
AC power - each a page
with the binding posts drawn, the leads to the part or the instrument, and the steps numbered. The calibration's popup
and Power's steps draw their wiring with the same widget.

Current and power have pages of their own, for someone who has never used the meter for them (`app::help`, set by
`ui/help.rs`): the circuit drawn with the meter in it - for current under the load or over it, the same current all
along; for power under it only, as LO is shared by the volts and the amps - and why it goes there; the short circuit
the meter is across a source; the steps, from switching off to the lead out of A; the limits and the fuse; the meter's
own drop; for current, the way without opening the circuit. The drawings (`ui/circuit.rs`) have Paths, which the
screen may not (`ui/icons.slint` says why): a window of their own (`ui/circuit.slint`) draws each once into a picture,
again when the theme changes.

### The keyboards

Each kind of value has its own (`keyboard.rs`): it says what it types into and what that takes, shows what is typed,
and ends with CANCEL and OK. What stood there is shown dim and is taken as it is until the first key replaces it.
OK refuses a value the field cannot hold, says why in the warning colour, and stays open; a tap beside the keyboard
lets it go. The pads - every keyboard but the letters - stand on the screen's centre, wherever they open from (the
settings, the Limits tab), their keys 100 x 72 px with 28 px digits, the box that shows what is typed 64 px.

- **A number with a unit** (the continuity threshold, the limits) on a pad: the digits, a
  point, a sign where the value may be below zero, and beside them the units the quantity is typed in, largest
  first. A unit's key keeps the number and picks the unit: 10 then mV is 10 mV. The range comes from the function:
  a fifth past its top range's full scale.
- **An address** on the digits and the point: four numbers from 0 to 255.
- **A date, a time, an offset from UTC** on the digits: they fill the pattern (`____-__-__`, `__:__`), the sign key
  before an offset. OK takes only what is one: no 30 February, no 25:00. The date and the time open on their pickers
  first (below); their TYPE opens these.
- **A name or a password** on the letters, a sheet across the screen's foot: four rows of ten, SHIFT, the symbols'
  page, the space. A network's name is 1 to 32 characters, a password none or 8 to 63; the meter's name on the
  network blank (its own, `DM858-<serial>`) or a host name's letters, digits and hyphens, up to 63.

The date's and the time's pickers (`app::pickers`, `ui/pickers.slint`) are popups over Date & time: at the left what
is set and its value large, at the right the picker, TYPE at the foot's left and CANCEL and OK at its right; a touch
outside is CANCEL. The date: a month's calendar, Monday first - today ringed, the picked day filled; the arrows step a
month, the month's name opens its year's months, 2024 to 2099. The time: a 24-hour dial - 1 to 12 on the outer ring,
00 and 13 to 23 on the inner; lifting the finger from the hour turns it to the minutes, every minute picked by its
angle. The hand is an image Rust draws (the screen has no `Path`).

## Adding a screen

1. A `Screen` variant in `src/app/mod.rs`, and the action that opens it (`Action::Screen(...)` from a settings row
   in `app/settings.rs`, or a key in `src/input/panel.rs`).
2. Its buttons in `layout::body`: the items with their actions, placed with `grid` in the body. A button's label
   is what `press` finds it by; a second line goes after a newline.
3. Its title and text in `bind::page_text`: lines on a baseline, as notes, statistics, name-and-value rows or status
   lines (the `PageLine` kinds of `meter.slint`).
4. If it needs a look of its own, a component in `pages.slint`, shown by a property of `Meter` that `bind/` sets.
5. A script in `src/app/meter/tests/` that opens it, presses its buttons, checks the state with `expect` and takes a
   `shot`. CI runs every script and keeps the shots as the `ui-shots` artifact.

A setting is a `Row` of a group in `app/settings.rs` (above); a list is a `ListKind` (`app/overlay.rs`) with its
items in `layout::list_items`, or in `layout::picks` for one that hangs under a settings row.

## The value's faces

The value is drawn in DSEG7 Classic, bundled in bold italic. Faces a user owns are TrueType or OpenType files in
`/data/opendm858/fonts` on the meter: `fonts::register` hands them to Slint's font collection at start (Slint's
`unstable-fontique-012` feature; Slint is pinned to one version, so it cannot change under us), and they are in
the Value font list by family name. `App::set_value_faces` gets the list; a saved face that is gone gives way to
DSEG7. A script or a shot loads only DSEG7, so it draws the same on every machine; `OPEN_DM_FONTS_DIR` names
another folder for both.

**The busy pattern.** While a measurement runs - free, a SINGLE's or a program's - and there is no reading of the
input's path to show, the read-out's last cell runs two neighbouring segments round the ring until the reading comes:
at once after another function, whose readings start with none, and half a second (`BUSY_AFTER` in `app/text.rs`)
after the path moved under a reading on show - a range set by hand or by autorange -, which is of another path from
then. The core says when the path moved (`Snapshot::path_moved`) and whether its trigger model takes readings. Three
dashes stand for the rest: the meter measures nothing - held, or a program has not asked for a reading yet - or a
counter finds no signal. A step stands 100 ms in a script, and on the meter the whole number of the display's frames
closest to it (eight, at 79.75 Hz): the live loop draws each step at once, as it draws a touch, so that every
step stands as long as the others. The pattern is a character of OpenDM858 Segments: DSEG7's 8 cut into its seven
segments, one character for each of the 128 patterns (U+E000 + the lit segments' bits: a 1, b 2, c 4, d 8, e 16,
f 32, g 64), built by `src/app/meter/tools/segments-font.py` with DSEG7's metrics. Slint draws its outlines unhinted, so
a pattern's segments are DSEG7's to the pixel (`ui/fonts.rs` tests it in the same rasterizer). The readout's `Digits`
draw their cells in it with `segments` set. DSEG reserves its name under the SIL Open Font License: a modified
version carries another.

## Drawing only what changed

Slint redraws an item when a property it reads is set to a new value, and it keeps what one drawing changes in three
rectangles at most, merging every further one into the rectangle it enlarges least. Four things follow from that:

- **A frame is drawn a part of the screen at a time** (`bind::Part`, `SlintView::render`): the rail and the reading
  with its specification, then the bar graph, then the section and whatever is open. Each part is shown and drawn on
  its own, so each gets its own three rectangles. In one drawing the digits, the bar and the trend's image - far
  apart - would merge and take the screen between them along: more pixels than the meter draws in a frame.
- **Whatever reads a struct property is redrawn when any of its fields changes**, so what changes with every reading
  is not in a struct with what does not.
- **A model's rows are items of their own:** `bind/` sets only the rows that differ (`sync_rows`). The value is a
  model of cells, one a character (a decimal point shares its digit's cell), so a new reading redraws only the
  digits that changed. The scales' labels, the trend's marks and the statistics' cells are models too.
- **The screen has no `Path`:** the renderer blends a path once for every rectangle of a drawing it lies in, and
  those may overlap - they do whenever more than three things change at once - where the path's edges then come out
  bolder than in a whole frame, and stay so until something draws it again. An icon that stands still is not safe
  from that: a list opening beside it is enough. So the icons are drawn once, at the start, into one image
  (`icons.slint`, `icons.rs`: a window of its own that is drawn into a picture and dropped), and the screen shows
  pieces of that image in the colour each place wants; images and text are drawn once however the rectangles lie.
  The arrows of the trend's marks are drawn with the chart (`plot.rs`), which reaches into the strip for them. A
  test holds every screen, settings page and list to having no `Path`.
- **A line of one pixel at a fraction of one is lost where a rectangle of a drawing ends on it:** its place there
  is cleared and the line is not drawn, until a whole frame. The bar graph's ticks are each on a whole pixel.
- **A rectangle that grows is drawn again whole,** from its start to its new end, and **every drawing walks the
  whole screen** to find what changed, however little that is: on the meter some 2 ms. Hence the section's own pace
  (above), and a bar graph whose track is no item of the screen (below): it follows every conversion, eighty a
  second, by a pixel or two.
- **A clip that changes has every child drawn again,** wherever the child is - and with it whatever of the screen
  lies under the child. A sheet cut by one clipped rectangle that grows with the finger would be drawn whole, and
  the screen under it, at every step. So the curtain's sheet is not clipped as one: its ground is strips, each
  tile, each message and the pane is cut by a clip of its own, and what is no taller than the sheet's handle
  simply appears once the edge is past it, behind the handle. A step of the finger then draws the strip the edge
  is passing, and the tiles it is crossing.
- **An item that looks at a value is drawn again when the value moves, whether what it makes of it changed or
  not.** What comes and goes with the sheet's edge - the rail, the reading and the section under it, its own head
  and brightness row - does not look at the edge's place: `bind/curtain.rs` sets the lines it has passed as a number
  (`curtain-stage`), which changes three times on the way.
- **A stroked `Path` is fitted into its box less the stroke's width,** half of it in from each edge: drawn in a box
  of its viewbox's size it comes out smaller than it is drawn. Every stroked path of the icons' sheet has a box the
  stroke's width larger, half of it out at each edge (`icons.slint`), and a test holds two of them to their size.

### The charts are not items of the screen

A chart as an image of the screen was the most expensive thing on it. Each time the readings moved a column, Slint
cleared the chart's place to the window's colour, drew the panel over that, and blended the image in pixel by pixel:
three passes over some 126 000 pixels, after the one that drew the image, on a core that moves memory slowly.

So the charts are drawn into the pixels the screen has *under* Slint's items (`under.rs`). Slint's software renderer
can be given a frame buffer that fills its own background (`TargetPixelBuffer::fill_background`, behind the
renderer's `experimental` feature - the one thing we use that Slint's stable API leaves out, pinned to the version in
`Cargo.toml`). Ours fills what is about to be drawn with the window's colour and, across the section, with a band of
its own: the panel's colour with the chart on show drawn into it. The panel is the two pieces above and below the
band. Where a chart was drawn again, a rectangle of a colour that draws nothing (`chart-drawn`) is set to another
such colour, and Slint draws that place again: our pixels first, then whatever lies over them - a cursor's read-out,
a list, the keyboard's shade - in Slint's order. While a page stands in the section's place the band is off.

`plot.rs` mixes what covers the panel only partly (the grid's dots, the bands) with the panel's colour itself, the
way Slint blends, so the charts look as they did as images. The tests hold the frames to what a whole frame draws
with a list, a toast, another theme and a page over each view.

### Nor is the bar graph's track

The bar graph's track has a band of its own across the reading card (`bar.rs` draws it: the range to its overload
point and what it shows past that, the fill from zero to the newest conversion, the limits' lines in their cuts; the
card is the
two pieces above and below, as the panel is). Its scale's ticks and numbers and the limits' values stay items: they
change with the range, the track with every conversion.

A chart changes a hundred thousand pixels and is worth a drawing of the screen. The track changes a column or two,
and the drawing's walk over every item costs a hundred times what those pixels do. So the track's band is watched:
the frame knows which of the band's pixels it shows as they are - filled from the band when the screen last drew
the place, and no item drawn on their line in that drawing (`under::Frame` hears every line the renderer draws an
item on; the background it fills itself). A change of such pixels is copied from the band into the frame, and the
screen is not asked at all: its items there are none. Where an item does lie on the track's lines - a list hanging
over it, the keyboard's shade - a rectangle of a colour that draws nothing (`bar-drawn`) is moved onto
what changed, and the screen draws that place again as it does a chart's. What lies over the track is never asked
of the app's state, so a screen or a list to come needs no word about the bar.

With Display > Bar graph off the card has no band at all: one piece of the card's colour, and the band's watching
off (`push_under`), so no old track shows where the section now is. The section's own band has moved with it: its
place is measured again whenever it differs from the one watched, and the chart is drawn into the new one whole.
The bar's row of the limits' values is there only while the limit test is on: without it the track sits 16 px under
the digits - as far as the digits are under the card's top - and the card is 25 px shorter; the bar's band is
measured again where it moved, as the section's is.

In the section's tab row CLEAR (and LIVE, looking back) have a face 8 px short of the row: as clear of the panel
under them as of the reading card over them, the count of readings on their middle.

### Nor are the trend's labels

The trend's labels - the unit over its scale, the scale's values, the times under it, the strip's unit, values and
standard deviation - move with every step of a finger on the chart. As items of the screen each frame of a gesture
was a drawing of the screen over the chart's place and around it, labels and all: some 10 ms on the meter, two
thirds of a frame. So they are drawn with the chart (`glyphs.rs`, `plot::Picture`): the trend's band reaches over
the unit's row above the plot and the times' row under it, and the trend draws its plot and its labels across the
whole band. Its band is watched, as the track's is, so a frame of a gesture is the band copied into the frame and no
drawing of the screen at all; where something lies over it - a cursor's read-out, a list - the screen draws the
band's place again (`band-drawn`).

The labels are drawn as Slint drew them, to the pixel: the same face (Roboto Medium) rasterized by the same library
at the same version (`swash`, already part of Slint), with no hinting, the pen on the nearest quarter of a pixel, a
glyph blended as the renderer blends one, a text cut at its box, and the boxes where the items had them - a text as
wide as its advances rounded up to a whole pixel, which is what places one right-aligned or centred. The histogram
keeps its labels as items (it changes ten times a second at most), and a test holds the trend's way of drawing them
to the screen's: the histogram's labels drawn so are the screen's pixels, every one.

`bar.rs` puts each edge where the renderer put the rectangle that was there before it - on the nearest pixel of the
screen, a half upwards - so the track is, pixel for pixel, the one Slint drew. The tests hold its pixels to the
theme's colours at the range's ends, the zero, the fill's ends and the limits, and its frames to what a whole frame
draws under a list, the keyboard's shade and a page.

A text is drawn inside its box only. A cell's box reaches past it by `value-reach`, a share of the size: DSEG7's
digits stay inside their advance and its point, in its digit's cell, reaches 0.018 past it (0.05); a face a user
added may be italic (0.2). The tests hold the frames to what a whole frame draws, over random readings in both
faces and over every span of the trend.

The trend's columns are slots of time fixed in absolute time (`floor(t / dt)`), kept by `Columns` in
`src/app/dmm/src/core/columns.rs` over the core's reading memory: a frame adds the readings that came since the last
one, and moves the columns on when time passes a slot. Columns built anew - another span, a look back further than the
chart is wide - come from `Blocks`, the memory in blocks of 16, 256 and 4096 readings kept as the readings come: a
column is a few dozen blocks and the readings at its two ends, so a span of hours over a million readings is set in a
frame ([performance.md](performance.md), "The trend over hours"). The chart is drawn again when a column changed: once a
column holds a reading, every slot that passes moves the whole chart one pixel left, but a steady reading that already
fills the chart moves nothing and redraws nothing. The trend and the histogram share one place; the histogram's labels
are items (`trend-ylabels`, `trend-xlabels`), the trend's are drawn with it (above). Only the view on show is computed.
The scripts set the simulator's noise with `noise F`, pick a view with `press Histogram` and check with `expect
section`, `expect trend_span` and `expect trend_points`.

## Scripts and tests

The script language is at the top of `src/script.rs`. A script starts from the default settings, runs on a
simulated clock (a measurement every 100 ms) and with Slint's time standing still, so two runs give the same
pictures. `tap X Y` touches a place, `press LABEL` the control with that accessible label (a button's text, its
first line; a control without a text of its own has a name: `Menu`, `Limits`, `2nd function`), `drag` moves a
finger; `expect` checks the state and stops the script with its line number when it is wrong.

- `cargo test` in `src/app/meter/`: the model, the layout and the UI itself (a press runs its action, a held finger
  shows, a frame draws only what changed, the brightness slider follows the finger, the keyboard types, the browser
  asks, a long folder scrolls and a drag through it installs nothing, a touch on a dimmed screen only wakes it, a second
  finger cancels a held-back press, two fingers magnify the values about the readings' average and pan nothing, the
  curtain's sheet follows a finger and every frame of its way is what a whole frame draws, a locked screen takes a hold
  on the handle alone).
- The trend under random fingers (`src/ui/fuzz.rs`): one and two fingers on the chart and beside it - taps, drags,
  pinches, pans, cancels, a third finger, and now and then two fingers kept down for seconds, pinching, turning and
  panning at once - with readings, clears, spans, scales, functions, ranges, REL and holds
  between them, over hours of readings from the simulated DM858 (its noise and its timing) in quiet and wildly
  swinging stretches, at each rate in turn. After every step: the view in the history and the time, the cursors, the
  axis finite and the right way up, nothing left of a gesture once its fingers are up, no label reading NaN or inf,
  the chart's columns those the memory makes afresh, and now and then the frames adding up to a whole frame. What the
  runs went through is counted and printed - the checks, those of a chart looked back at or on a scale set by
  fingers, the spans pinched, the narrowest and the widest scale, the checks with the memory full - and the brief run
  fails when the fingers stop reaching the chart. `cargo test fuzz` runs three seeds briefly; `OPEN_DM_FUZZ=STEPS
  cargo test --release fuzz -- --ignored --nocapture` runs eight long ones over eight hours of readings, which at
  Fast overfill the memory (`OPEN_DM_FUZZ_HOURS`, `OPEN_DM_FUZZ_SEED`). A failure names its seed, its step and the
  steps before it.
- The curtain in a script (`tests/curtain.txt`): the sheet is open or shut in one step, so a picture after a tap is
  the settled screen (`App::animate` is the running meter's). What the meter would find around it is said: `net`
  (the links), `usb DIR` (a folder as the stick), `clock` (the simulated clock's time, or `lost`), `viewers` (who
  watches), `note` (an event). The threads that write to the stick have their own time: a `shot` and an `expect`
  wait for them (`App::settle_files`), so two runs still give the same pictures.
- `./build.sh test`: every script, the shots in `target/test-shots/`.
- `./build.sh pictures`: the README's pictures again, from the simulator. `tests/readme.txt` shoots them (a reading
  swinging slowly, so the trend has a shape: the script's `swing`; the same in other themes; the curtain; power's
  energy; a histogram; the limit test; a sensor of the user's own) and the command copies them into `docs/images`. The
  script runs with the others, so it stays in step with the screen: after a change to the main screen, run the command
  and commit the pictures with it.
- `./build.sh wiki DIR`: the same for the manual in the wiki. The `tests/wiki*.txt` shoot its pictures
  (`wiki-NAME.png`), and the command copies them into `DIR/images`, DIR being a clone of the wiki. After a change to a
  screen the manual shows, run it and commit the pictures there; the wiki's page *Maintaining the documentation* says
  how its pages are checked.
- `python3 tools/ui-server.py`: the screen of the debug build in a browser, at `http://localhost:8123`, driven by the
  script's commands. It keeps them in `session.txt`, which is a script for later.
- `cargo run -- --ui-bench`: what a frame costs on this machine; `OPEN_DM_UI_STATS=1` with `--live` logs it on the
  meter. The figures are in [performance.md](performance.md).
