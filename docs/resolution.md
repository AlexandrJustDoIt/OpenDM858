# Resolution: how many digits each reading shows, and why

**The DM858 is a 5.5-digit meter at its Slow rate and a 4.5-digit one at Medium and Fast (Rigol's DM858 Series User
Manual 5.2, confirmed by the data sheet). This page is the one place for what that means: the counts behind the
digits, the resolution of every range, how the read-out lays the digits out, where the code keeps each rule, and
what has to be measured before the meter may show more.** The range table below is checked against the read-out by a
test (`the_resolution_guide_matches_the_read_out` in `meter/src/app/tests.rs`): a change to the digits that does
not change this page too fails the build, and so does the reverse.

## Digits and counts

- **n.5 digits** is n full digits and a leading half digit. Here the counts are per decade of a range: 5.5 digits are
  100,000 counts a decade, 4.5 digits 10,000, 3.5 digits 1,000.
- The DM858's ranges read 20 % over their full scale (the data sheet), except DCV 1000 V, ACV 750 V and the 3 A and
  10 A current ranges, which stop at it. A 5.5-digit reading is therefore 120,000 counts at most: `119.999 mV` on
  100 mV. The leading place shows 0 or 1 - the half digit.
- **A range's resolution is its decade over the counts.** A range that is not a power of ten takes the decade above
  it: 750 V reads to 10 mV (`750.00 V`, 75,000 counts), 3 A to 100 uA (`3.0000 A`), 50 MOhm to 1 kOhm
  (`50.000 MOhm`). At 5.5 digits 1000 V reads `1000.00 V`: its full scale is 100,000 counts of the 1000 V decade.
- **Resolution is not accuracy.** The digits say what the reading resolves at its rate; the data sheet's accuracy
  (some hundredths of a percent on DCV) is far coarser than the last digit, as on any 5.5-digit meter.

## The rating per rate and function

| Rate or function | Digits | Counts a decade |
|---|---|---|
| Slow (DCV, DCI, ACV, ACI, 2WR, 4WR) | 5.5 | 100,000 |
| Medium, Fast (the same functions) | 4.5 | 10,000 |
| Sensor, Frequency, Period (fixed) | 5.5 | 100,000 |
| Continuity, Diode (fixed) | 4.5 | 10,000 |
| Capacitance (fixed) | 3.5 | 1,000 |

The rate is selectable on DCV, DCI, ACV, ACI, 2WR and 4WR only; the other functions run at the rate the manual fixes
for them (`Rate::fixed_for`). In the code the rating is `Rate::resolution_halves` in `dmm/src/settings.rs`, tested;
the read-out, the table below and its test follow it.

## Why the rate sets the digits

A reading is the mean of the conversions in a window: Fast 25 ms, Medium 100 ms, Slow 400 ms
(`dmm/src/core/timing.rs`; 100 and 400 ms are whole cycles of both 50 and 60 Hz, 25 ms is not). How many conversions
that is depends on how long one takes, which the register row the function writes decides (`hal/src/dm858/timing.rs`,
held to the rows by its tests):

| Function | One conversion | Per reading: Fast, Medium, Slow |
|---|---|---|
| DCV, Sensor | 6.25 ms (AD1 over 1024) | 4, 16, 64 |
| DCI | 25.78 ms (over 2048, chopped) | 1, 3, 15 |
| 2WR, 4WR | 25.78 ms; Slow 200.78 ms (over 16384, chopped) | 1, 3, 1 |
| Continuity | 1.5625 ms (over 256, the chip's fastest) | 16 (fixed Fast) |
| Diode | 50.78 ms (over 4096, chopped) | 1 (fixed Fast) |
| ACV, ACI | 13.3 ms, 53.3 ms (the RMS converter's results) | in quadrature, as many as fit |

The HY3131 itself is a 50,000-count front end (its datasheet, `docs/datasheet/HYCON_HY3131_Datasheet_V10_EN.pdf`):
AD1's linearity is +/-(0.01 % + 2 counts) of 50,000 after calibration, its zero drifts +/-0.03 counts per degree, its
gain 2.5 ppm per degree, the chip's own reference 70 ppm per degree. One conversion resolves no more than that; the
Slow rate's 5.5 digits come from averaging - 64 DCV conversions have an eighth of one conversion's white noise - and
from the long conversions of the ohm rows. Medium averages a quarter as many: one digit less, so the last place shows
the reading and not the converter's noise.

## How the read-out lays the digits out

- **Fixed places per range:** a sign cell (`-` or a blank), the integer places the full scale with its overrange
  needs, the point, the decimals of the resolution. Leading zeros are blank. On 100 mV at Medium: `- 12.34`,
  `  12.34`, `-  1.23`, `   0.12` - the sign and the point stay where they are whatever the reading; another range
  (autorange) moves them. A value rounding to zero has no sign.
- **Cells:** every character is a cell at least as wide as an 8, a point shares its digit's cell
  (`meter/ui/readout.slint`), and the value's size is measured on every cell an 8: the digits never shift and the
  size changes with the range, not with the reading.
- **The SI prefix is the range's** (`100 mV`, `1 kOhm`, `10 nF`), never the reading's: 50 mV on the 1 V range reads
  `0.0500 V`.
- **Continuity** reads its 1 kOhm in ohms: `1000.0 Ohm` at 4.5 digits, so 0.1 Ohm. **Diode:** its 2 V full scale
  (2.4 V with the overrange) reads to the millivolt at 4.5 digits, `0.612 V`.
- **No range of their own:** frequency and period (their ranges are input amplitudes), a TOTAL (it outgrows any
  range): the value's magnitude picks the prefix and the point, to the digits of the rating - `1.23456 kHz`,
  `12.3456 kHz`, `123.456 kHz`; 999.9996 kHz rounds to `1.00000 MHz`. The digits keep their cells, the point moves.
- **Sensor:** four integer places and two decimals, to a hundredth of a degree (a thermocouple reaches 1372 degrees).
- **dB and dBm:** three integer places and three decimals.
- `OL` is an overload, `---` no reading. Scripts compare the read-out without its blank places (`-12.34 mV`).
- **The statistics read as the read-out does:** MAX, MIN, AVG, SDEV and P-P (the trend's column and the Math
  screen) and the trend cursor's value are written in the read-out's prefix and its range's resolution, without blank
  places: a statistic of one reading is the reading as shown. The trend's axis labels take the same prefix, their
  decimals following the axis step. An overload on show keeps its range's places. The average of many readings
  resolves more than one (see below); it is shown at the readings' resolution, so the column reads alike.

These cases are pinned by `every_range_reads_to_its_resolution`, `the_sign_and_the_point_keep_their_places_on_a_range`
and `the_statistics_read_as_the_read_out_does` (`meter/src/app/tests.rs`).

## Every range at its rating

The full scale of each range as the read-out shows it (Ohm for the ohm sign, u for micro):

<!-- resolution table: checked against the read-out by meter/src/app/tests.rs -->
| Function | Range | Slow | Medium, Fast |
|---|---|---|---|
| DCV | 100 mV | `100.000 mV` | `100.00 mV` |
| DCV | 1 V | `1.00000 V` | `1.0000 V` |
| DCV | 10 V | `10.0000 V` | `10.000 V` |
| DCV | 100 V | `100.000 V` | `100.00 V` |
| DCV | 1000 V | `1000.00 V` | `1000.0 V` |
| ACV | 100 mV | `100.000 mV` | `100.00 mV` |
| ACV | 1 V | `1.00000 V` | `1.0000 V` |
| ACV | 10 V | `10.0000 V` | `10.000 V` |
| ACV | 100 V | `100.000 V` | `100.00 V` |
| ACV | 750 V | `750.00 V` | `750.0 V` |
| DCI | 100 uA | `100.000 uA` | `100.00 uA` |
| DCI | 1 mA | `1.00000 mA` | `1.0000 mA` |
| DCI | 10 mA | `10.0000 mA` | `10.000 mA` |
| DCI | 100 mA | `100.000 mA` | `100.00 mA` |
| DCI | 1 A | `1.00000 A` | `1.0000 A` |
| DCI | 3 A | `3.0000 A` | `3.000 A` |
| DCI | 10 A | `10.0000 A` | `10.000 A` |
| ACI | 100 uA | `100.000 uA` | `100.00 uA` |
| ACI | 1 mA | `1.00000 mA` | `1.0000 mA` |
| ACI | 10 mA | `10.0000 mA` | `10.000 mA` |
| ACI | 100 mA | `100.000 mA` | `100.00 mA` |
| ACI | 1 A | `1.00000 A` | `1.0000 A` |
| ACI | 3 A | `3.0000 A` | `3.000 A` |
| ACI | 10 A | `10.0000 A` | `10.000 A` |
| 2WR | 100 Ohm | `100.000 Ohm` | `100.00 Ohm` |
| 2WR | 1 kOhm | `1.00000 kOhm` | `1.0000 kOhm` |
| 2WR | 10 kOhm | `10.0000 kOhm` | `10.000 kOhm` |
| 2WR | 100 kOhm | `100.000 kOhm` | `100.00 kOhm` |
| 2WR | 1 MOhm | `1.00000 MOhm` | `1.0000 MOhm` |
| 2WR | 10 MOhm | `10.0000 MOhm` | `10.000 MOhm` |
| 2WR | 50 MOhm | `50.000 MOhm` | `50.00 MOhm` |
| 4WR | 100 Ohm | `100.000 Ohm` | `100.00 Ohm` |
| 4WR | 1 kOhm | `1.00000 kOhm` | `1.0000 kOhm` |
| 4WR | 10 kOhm | `10.0000 kOhm` | `10.000 kOhm` |
| 4WR | 100 kOhm | `100.000 kOhm` | `100.00 kOhm` |
| 4WR | 1 MOhm | `1.00000 MOhm` | `1.0000 MOhm` |
| 4WR | 10 MOhm | `10.0000 MOhm` | `10.000 MOhm` |
| 4WR | 50 MOhm | `50.000 MOhm` | `50.00 MOhm` |
| CAP | 1 nF | `1.000 nF` | `1.000 nF` |
| CAP | 10 nF | `10.00 nF` | `10.00 nF` |
| CAP | 100 nF | `100.0 nF` | `100.0 nF` |
| CAP | 1 uF | `1.000 uF` | `1.000 uF` |
| CAP | 10 uF | `10.00 uF` | `10.00 uF` |
| CAP | 100 uF | `100.0 uF` | `100.0 uF` |
| CAP | 1 mF | `1.000 mF` | `1.000 mF` |
| CAP | 10 mF | `10.00 mF` | `10.00 mF` |
| CONT | 1 kOhm | `1000.0 Ohm` | `1000.0 Ohm` |
| DIODE | 2 V | `2.000 V` | `2.000 V` |

## More digits than 5.5

Showing a digit is a claim that the reading resolves it. Before the rating of a rate or function goes up (more halves
in `Rate::resolution_halves`), the meter has to show, for every range it affects:

1. **Noise below the new digit.** The standard deviation of readings at the rate, on a shorted input and on a stable
   source near full scale, at most half a count of the new resolution; a digit that flickers is noise, not
   resolution. A 6.5-digit 100 mV range counts 0.1 uV: its readings would have to scatter less than 0.05 uV over
   400 ms, where the chip's own specification is 2 counts of 50,000.
2. **The same digit everywhere on the range:** linearity across the range within a count of the new resolution,
   against a reference (the Fluke, `docs/dm858-reference-measurements.md`), and the calibration tables
   (`kernel/sunxi/caldata`, interpolated) fine enough not to step.
3. **Stability over the reading:** drift within the window and from reading to reading below a count - warm-up
   (`dmm/src/warmup.rs`), the chopper (DCV's row runs AD1 unchopped, the ohm and DCI rows chopped), the reference's
   70 ppm per degree.

Ways to get there, each to be measured, not assumed: a longer window or the filter (white noise falls with the square
root of the conversions averaged, until drift takes over - the Allan deviation of a long run shows where); AD1's own
longer conversions (an oversampling ratio up to 32768, 200 ms a conversion); the chopper on DCV; a reference
temperature correction. Short of a new rating, the statistics already resolve more than a reading: the average of n
readings resolves about the standard deviation over the square root of n.

**How to measure it:** a shorted input (and a stable source near full scale), 200 readings per range and rate, ours
and the stock's on the same wiring; the standard deviation in counts of the present rating and of the proposed one;
a run of hours for the Allan deviation; the Fluke alongside for linearity. Measured so far: nothing per range and
rate yet - the noise per range and rate is among the meter sessions still to run (`docs/dm858-measurement.md`).

## Where the rules live in the code

| What | Where |
|---|---|
| The rating per rate and function | `Rate::resolution_halves`, `Rate::fixed_for` - `dmm/src/settings.rs` |
| Full scales, overrange, the converter's ceiling | `hal/src/dm858/range.rs` |
| Places, resolution, prefix, sign, counters | `places`, `Places`, `read_parts`, `range_decimals`, `fixed`, `counter_places`, `range_prefix` - `meter/src/app/text.rs` |
| The statistics, the axis prefix, the cursor | `push_trend`, the Math screen - `meter/src/ui/bind.rs`, through `App::places` |
| The cells and the value's size | `Digits`, `Value` - `meter/ui/readout.slint`; the shape in `meter/src/ui/bind.rs` |
| Conversion periods | `hal/src/dm858/timing.rs` |
| Rate windows | `dmm/src/core/timing.rs` |

## Still open

- **SCPI** writes a reading in scientific notation with a settable number of decimals (six by default), whatever
  the range; the stock's format is not recorded.
- **The noise per range and rate:** not measured yet (how: "More digits than 5.5" above).
- **The diode's range label** reads 2.1 V (`full_scale_label`), its decode's full scale is 2 V (`stock_hw.rs`).
