# Accuracy: the uncertainty the read-out shows, and where it comes from

**The meter shows a reading's uncertainty next to it. The figure is not measured: it is the accuracy Rigol specifies
for the DM858, applied to the reading on show. This page is the one place for the tables, the conditions they hold
under, what the firmware adds to them and where it shows no figure at all.** The table below is checked against the
code by a test (`the_accuracy_guide_matches_the_code` in `dmm/src/accuracy.rs`): a change to a figure that does not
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

The uncertainty of a measured value is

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
takes its frequency's relative uncertainty, since one is the other's reciprocal and the meter counts one to show
either.

**Medium and Fast: an allowance of our own.** The sheet's figures are for the slow mode only, and the meter starts
at Medium. So that a reading at Medium or Fast still carries an honest figure, the firmware adds counts of that
rate's 4.5-digit read-out to the sheet's figure: **one count at Medium, two at Fast**. This is not Rigol's guarantee.
It covers the coarser last place (half a count) and the scatter measured at those rates, up to 0.54 counts at Medium
and 0.9 at Fast ([resolution.md](resolution.md)). The functions whose rate the manual fixes (continuity, diode,
capacitance, frequency, period, sensor) add nothing. The read-out writes the counts out, as in
`0.03 % + 0.004 % + 1 count`.

## When the read-out shows it

The figure is shown only while the specification can hold. It gives way to a word, in the warning colour, when

- the meter is still warming up (`Warmup`, `dmm/src/warmup.rs`: its internal temperature is still drifting),
- the reading has no calibration behind it, or lies beyond the calibration points (`Status::UNCAL`,
  `Status::EXTRAPOLATED`),
- the input overloads the range, or there is no reading,
- the specification has no figure for it (the list above).

The meter cannot check the room: the sheet's 18 to 28 degrees C and the year since calibration are for the user to
keep.

## On the user's own calibration

A range with a point of the user's on it (Settings > Calibration, [ui.md](ui.md#calibration)) reads by that point, and
the figure says so: the data sheet's terms - how far the meter itself can wander - plus the uncertainty of the
reference the points were measured against, as a share of the reading. The line that gave the period reads
`My calibration + 0.002 %` in place of `1 year`, since the sheet's year counts from the factory's calibration. This
is an allowance of our own, not Rigol's guarantee. A reading past the outermost points, the user's or the factory's,
is beyond calibration as before: a point at 130 % takes the span past the factory's full scale.

## Where the code is

- The tables and the arithmetic: `dmm/src/accuracy.rs` (`spec`, `uncertainty`, `rate_counts`), with figures worked
  by hand in its tests.
- One count of a range at a rate: `ranges::resolution` in `dmm/src/core/ranges.rs`.
- The model, which decides the DC voltage line and the top current and capacitance ranges:
  `hal/src/dm858/model.rs`.
