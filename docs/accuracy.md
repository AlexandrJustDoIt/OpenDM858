# Accuracy: the specification the read-out shows, and where it comes from

**The meter shows a reading's specification next to it: the limit of its error Rigol specifies for the DM858, applied
to the reading on show. The figure is not measured. It is a limit, not an uncertainty in the GUM's sense - the sheet
states no coverage probability or distribution - so its terms add up as limits do, linearly. This page is the one
place for the tables, the conditions they hold under, what the firmware adds to them and where it shows no figure at
all.** The table below is checked against the
code by a test (`the_accuracy_guide_matches_the_code` in `src/dmm/src/accuracy.rs`): a change to a figure that does not
change this page too fails the build, and so does the reverse.

## The source and its conditions

The figures are the 1-year accuracy of the *DM858 Series Data Sheet*
([docs/datasheet/Rigol_DM858_Series_Data_Sheet_EN.pdf](datasheet/Rigol_DM858_Series_Data_Sheet_EN.pdf)), written
there as +/- (% of reading + % of range) at 23 +/- 5 degrees C. The sheet guarantees them

- after a 30-minute warm-up,
- in the slow measurement mode,
- with the calibration temperature between 18 and 28 degrees C,
- for a year after calibration (its recommended calibration interval is 12 months).

"Range" is the range's full scale, not its 20 % overrange: 0.004 % of the 100 mV range is 4 uV at any reading.

## The tables

Each cell is "% of reading + % of range". A dash is a range the sheet does not list for that model.

<!-- accuracy table: checked by the_accuracy_guide_matches_the_code -->

| Function | Range | DM858 | DM858E |
|---|---|---|---|
| DCV | 100 mV | 0.03 + 0.004 | 0.06 + 0.004 |
| DCV | 1 V | 0.03 + 0.003 | 0.06 + 0.003 |
| DCV | 10 V | 0.03 + 0.004 | 0.06 + 0.004 |
| DCV | 100 V | 0.03 + 0.003 | 0.06 + 0.003 |
| DCV | 1000 V | 0.03 + 0.003 | 0.06 + 0.003 |
| DCI | 100 uA | 0.055 + 0.005 | 0.055 + 0.005 |
| DCI | 1 mA | 0.055 + 0.005 | 0.055 + 0.005 |
| DCI | 10 mA | 0.095 + 0.020 | 0.095 + 0.020 |
| DCI | 100 mA | 0.070 + 0.008 | 0.070 + 0.008 |
| DCI | 1 A | 0.170 + 0.020 | 0.170 + 0.020 |
| DCI | 3 A | - | 0.250 + 0.010 |
| DCI | 10 A | 0.250 + 0.010 | - |
| 2WR | 100 Ohm | 0.050 + 0.020 | 0.050 + 0.020 |
| 2WR | 1 kOhm | 0.050 + 0.020 | 0.050 + 0.020 |
| 2WR | 10 kOhm | 0.050 + 0.020 | 0.050 + 0.020 |
| 2WR | 100 kOhm | 0.10 + 0.05 | 0.10 + 0.05 |
| 2WR | 1 MOhm | 1.00 + 0.05 | 1.00 + 0.05 |
| 2WR | 10 MOhm | 1.50 + 0.05 | 1.50 + 0.05 |
| 2WR | 50 MOhm | 3.00 + 0.05 | 3.00 + 0.05 |
| 4WR | 100 Ohm | 0.050 + 0.020 | 0.050 + 0.020 |
| 4WR | 1 kOhm | 0.050 + 0.020 | 0.050 + 0.020 |
| 4WR | 10 kOhm | 0.050 + 0.020 | 0.050 + 0.020 |
| 4WR | 100 kOhm | 0.10 + 0.05 | 0.10 + 0.05 |
| 4WR | 1 MOhm | 1.00 + 0.05 | 1.00 + 0.05 |
| 4WR | 10 MOhm | 1.50 + 0.05 | 1.50 + 0.05 |
| 4WR | 50 MOhm | 3.00 + 0.05 | 3.00 + 0.05 |
| DIODE | 2 V | 0.050 + 0.15 | 0.050 + 0.15 |
| CONT | 1 kOhm | 0.3 + 0.15 | 0.3 + 0.15 |
| ACV | 100 mV | 0.2 + 0.1 | 0.2 + 0.1 |
| ACV | 1 V | 0.2 + 0.1 | 0.2 + 0.1 |
| ACV | 10 V | 0.2 + 0.1 | 0.2 + 0.1 |
| ACV | 100 V | 0.2 + 0.1 | 0.2 + 0.1 |
| ACV | 750 V | 0.2 + 0.1 | 0.2 + 0.1 |
| ACI | 100 uA | 0.50 + 0.10 | 0.50 + 0.10 |
| ACI | 1 mA | 0.50 + 0.10 | 0.50 + 0.10 |
| ACI | 10 mA | 0.50 + 0.10 | 0.50 + 0.10 |
| ACI | 100 mA | 0.30 + 0.10 | 0.30 + 0.10 |
| ACI | 1 A | 0.50 + 0.20 | 0.50 + 0.20 |
| ACI | 3 A | - | 0.50 + 0.15 |
| ACI | 10 A | 0.50 + 0.15 | - |
| CAP | 1 nF | 5 + 1.5 | 5 + 1.5 |
| CAP | 10 nF | 5 + 1.5 | 5 + 1.5 |
| CAP | 100 nF | 1 + 0.5 | 1 + 0.5 |
| CAP | 1 uF | 1 + 0.5 | 1 + 0.5 |
| CAP | 10 uF | 1 + 0.5 | 1 + 0.5 |
| CAP | 100 uF | 1 + 0.5 | 1 + 0.5 |
| CAP | 1 mF | 2 + 0.5 | 2 + 0.5 |
| CAP | 10 mF | 2 + 0.5 | - |

The AC rows are the sheet's 45 Hz to 1 kHz band. Its other bands are far wider (1.5 + 0.2 from 20 to 45 Hz,
1.0 + 0.1 from 1 to 5 kHz, 3.0 + 0.1 from 5 to 8 kHz on AC voltage), and the meter does not know the signal's
frequency while it measures its amplitude: the read-out says which band its figure is for.

Frequency and period, on a voltage input:

| Frequency | % of reading + % of range |
|---|---|
| 20 Hz to 2 kHz | 0.01 + 0.003 |
| 2 kHz to 20 kHz | 0.01 + 0.003 |
| 20 kHz to 50 kHz | 0.01 + 0.003 |
| 50 kHz to 100 kHz | 0.01 + 0.006 |

## What the firmware makes of the tables

The specified limit of a measured value's error is

    % of reading x |value| + % of range x full scale + what a note of the sheet adds + the rate's counts

with the value as measured, before REL.

**What the sheet's notes add**

- 2-wire resistance without REL: 0.2 Ohm for the leads. With REL, and on 4-wire, nothing.
- DC voltage above 500 V: 0.02 mV for every volt beyond it.

**Where there is no figure**

- A temperature: the sensor sets its accuracy, the sheet has no table.
- A range the sheet does not list for the model: the firmware offers 3 A on the DM858 (the 10 A circuit), which
  Rigol does not specify.
- An AC voltage or current below 5 % of its range: the figures are for sine inputs above that.
- A capacitance without REL, or below 10 % of its range: the figures are for REL and for 10 to 120 % of the range.
- A frequency below 20 Hz or above 100 kHz.

**Frequency and period.** The sheet does not say what "range" is for a frequency. The firmware takes the upper end
of the band the reading falls in: 1 kHz is uncertain by 0.01 % of 1 kHz plus 0.003 % of 2 kHz, 0.16 Hz. A period
takes its frequency's relative limit, since one is the other's reciprocal and the meter counts one to show
either.

**Medium and Fast: an allowance of our own.** The sheet's figures are for the slow mode only, and the meter starts
at Medium. So that a reading at Medium or Fast still carries an honest figure, the firmware adds counts of that
rate's 4.5 digits to the sheet's figure: **one count at Medium, two at Fast**. This is not Rigol's guarantee.
It covers the coarser last place (half a count) and the scatter measured at those rates, up to 0.54 counts at Medium
and 0.9 at Fast ([resolution.md](resolution.md)). The functions whose rate the manual fixes (continuity, diode,
capacitance, frequency, period, sensor) add nothing. The read-out writes the counts out, as in
`0.03 % + 0.004 % + 1 count`. A current shows a digit more than 4.5, so the same allowance reads `+ 10 counts` there at
Medium and `+ 20 counts` at Fast.

## When the read-out shows it

The figure is shown only while the specification can hold. It gives way to a word, in the warning colour, when

- the meter is still warming up (`Warmup`, `src/dmm/src/warmup.rs`: the front end's temperature is still drifting,
  [below](#the-warm-up)),
- a DC volts range from 10 V up or DC current was switched to within about 2 s, and the input filter's tail may still
  hold a few counts of the input before (`Status::SETTLING`,
  [dm858-measurement.md](dm858-measurement.md#settling-autorange-losses)): Settling, in place of warming up while both
  hold,
- the reading has no calibration behind it, or lies past the calibration points beyond the data sheet's overrange -
  the 120 to 140 % the lower volt ranges show set by hand (`Status::UNCAL`, `Status::EXTRAPOLATED`); up to the overrange
  the data sheet holds over the points' outer segment carried on, as the stock reads it,
- the input overloads the range, or there is no reading,
- the specification has no figure for it (the list above).

The meter cannot check the room: the sheet's 18 to 28 degrees C and the year since calibration are for the user to
keep.

## The warm-up

The data sheet's 30 minutes count from a cold start; the meter judges its own. It watches the front end's
temperature - the HY3131's die sensor, read between two readings ([dm858-hy3131.md](dm858-hy3131.md#the-die-sensor))
- and its drift, the slope of a least-squares line through the samples of a window:

- **Warming** it is read every 15 s and judged over the last 3 minutes: settled once a full window drifts less than
  0.05 degrees C a minute.
- **Settled** it is read again only once after each function change - or every 5 minutes with Measurement >
  Temperature checks after warm-up on (off as it starts) - and what came since it settled is judged once it holds
  three samples over ten minutes: warming again above 0.15 degrees C a minute. A function's own load moves the die by
  itself - AC volts run the chip about 1 K warmer than DC within a minute - and a step that then stays is under that
  over ten minutes,
  where a drift that goes on is not.

Each read pauses the measurement - DC volts' readings at Medium come 368 ms apart across it instead of 100, AC
volts' about 630 ms instead of 93 - and the reading after it is marked GAP: every 15 s while warming, when the
readings are not in spec anyway; once settled after a function change, or every 5 minutes with the checks on. The
Accuracy pane gives the temperature with its drift, or with its age once it was read a while ago. The SoC's own
sensor is not used: it follows the CPU's load, not the front end (90 s of a busy CPU took it up 23 degrees C; the die
sensor stayed within its scatter).
The history is kept in RAM (`/tmp`): a restart of the program on a warm meter is warm at once, a power cycle starts
over. The thresholds are provisional until a cold start of the unit is logged ([todo.md](todo.md)).

## On the user's own calibration

A reading on a value that reads by one of the user's measurements (Settings > Calibration, [ui.md](ui.md#calibration))
says so in its figure: the data sheet's terms - how far the meter itself can wander - plus what the measurement
adds: the uncertainty of the reference it was made against, as its certificate gives it (a share of the reading and a
floor), and its own scatter - the standard deviation of the mean of the readings it took (32,
`calibration::MEASURED_READINGS`), carried from counts into the reading's unit along the line the reading is read on
and added to the floor (none for a count typed in). Each measurement carries its own; between two of them the larger
of each term counts. The line that gave the period reads `My calibration + 0.002 % + 3 µV` in place of `1 year`,
since the sheet's year counts from the factory's calibration. This is an allowance of our own, not Rigol's guarantee.
A reading past the outermost points, the user's or the factory's, is beyond calibration: a point at 130 % takes the
span past the factory's full scale.

## The limit test

The limit test does not use the specification: its verdict is simple acceptance - the reading as shown within the
limits, both included - and the specification beside the reading is the margin to keep from a limit where the risk
of a wrong verdict matters ([ui.md](ui.md), The limit test).

## Where the code is

- The tables and the arithmetic: `src/dmm/src/accuracy.rs` (`spec`, `limit`, `rate_counts`), with figures worked
  by hand in its tests.
- One count of a range at a rate: `ranges::resolution` in `src/dmm/src/core/ranges.rs`.
- The model, which decides the DC voltage line and the top current and capacitance ranges:
  `src/hal/src/dm858/model.rs`.
