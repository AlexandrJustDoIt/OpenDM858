# The measurement core

One part of OpenDM858 measures: the core in `dmm/src/core/`. It owns the front end, makes the readings, keeps them,
and works out what follows from them. The screen, SCPI (`dmmd`), the web page, the trend chart, the statistics, the
limits and the continuity beeper read it; none of them makes or changes a number of its own.

## A reading

A reading (`core/reading.rs`) is one block of consecutive, settled conversions of one configuration. It is never
changed once made, and it carries:

- `seq`, one more for every reading of the session, without gaps;
- `t_ns` and `aperture_ns`: when its first conversion began and when its last one ended, on the core's clock;
- `n`, the conversions it combines;
- `cfg`, the configuration it was taken in (`core/config.rs`: function, sensor type, range, autorange, the
  converter's period, the conversions per reading, the chopper, the filter, the stored quantity, the calibration);
- `value`, in SI units (or dB/dBm), averaged over its conversions and the filter, never clamped or zeroed;
- `status`: OVERLOAD, SATURATED (the converter at its rail), NO_SIGNAL (a counter without a whole input cycle),
  UNCAL (no calibration: a nominal scale), EXTRAPOLATED, FILTER_FILLING, FILTER_RESET, GAP (not contiguous with the
  reading before: a configure, a hold, a trigger wait), LOST (conversions were missed before it), LIMIT_LO/HI,
  RANGE_SET (the first reading on a range that was set by hand, at once or by the search autorange starts with:
  the trend's scale starts over there; a range autorange takes while it measures marks nothing);
- `aux`: a thermocouple's cold junction, a counter's duty cycle.

## The rate: an averaging window

A reading averages the conversions of a window: Fast 25 ms, Medium 100 ms, Slow 400 ms (`core/timing.rs`). Medium
and Slow are whole cycles of both 50 Hz and 60 Hz, so mains hum picked up by the input averages out wherever the meter
is used; Fast is not, and does not reject it. The converter's period per configuration comes from the register rows
the stock writes and the datasheet's rate formulas (`hal/src/dm858/timing.rs`, held to the rows by a test; the digits
each rate shows are in [resolution.md](resolution.md)): DCV
converts every 6.25 ms (16 conversions a Medium reading), DCI every 25 ms, ohms 200 ms at Slow and 25 ms otherwise
(the chopped rows: 25.8 ms measured), continuity every 1.56 ms (the chip's fastest, the stock's row: the beeper judges
each conversion, so a short contact is heard), ACV every 13.3 ms and ACI every 53.3 ms (the RMS converter's results, as measured
on the meter). The counters (frequency, period, capacitance) count over a gate of the window's length that ends on a
whole input cycle; frequency and period take the HY3131's crystal as timed against NTP (`timing::counter_clock_hz`,
docs/components/RTC.md). AC readings combine
their conversions in quadrature, periods and capacitance as a harmonic mean, the rest as a mean, each weighted by its
aperture.

## Settling, autorange, losses

After a configure (`core/acquire.rs`) a conversion counts once its aperture began the configuration's settle time
later, and the `discard` conversions after the first such one drop too (the converter's filter still holds older
input). The settle times are generous seeds until the meter measures them.

Autorange is a search across conversions: the first settled conversion on a range decides whether it is the range. A
range overloads above its full scale times the smaller of its overrange (120 %, none on the top ranges) and its
converter's ceiling (the ACV RMS rail); autorange moves up on an overload - straight to the range that fits when the
value is known, one range up when the converter's code is at its rail - and down after a reading that fits a smaller
range (its full scale, or 90 % of its overload point where that is lower), so no input bounces between two ranges. A
conversion of a range being left is never part of a reading, so an autoranged reading is never an overload below the
top range.

A conversion the front end could not hand over in time is lost: the front end's index jumps, the core counts it,
drops the block it falls in, and marks the next reading LOST. The core runs on a thread of its own (real-time
priority on the meter), so a slow frame of the screen does not make it miss one.

## Filter, quantity, REL, limits

The filter (`core/filter.rs`) is Keithley's: the average of 10 or 50 readings, moving or repeating, starting over when a
reading leaves 1 % of the range's full scale. Its default, Auto (`FilterSpec::effective`), averages where the stock
does, at Slow: DCI over 8 readings and the ohms over 16 (3.2 s and 6.4 s), moving, starting over when a reading strays
ten counts of the 5.5 digits shown (0.01 % of the decade the range reads in: 1 mA on 3 A), so a step shows at once;
elsewhere it leaves the readings as measured. A reading records the filter it went through (its configuration's
`filter`). dB and dBm are stored quantities: a reading is stored in dB. REL is a lens: the readings stay as measured and
the reference is subtracted where they are shown, so REL on, off or zeroed keeps the history. A reference is never an
overload or a reading without a number. The limits judge each reading as shown.

## The beeper

The beeper (`core/beeper.rs`) hears every conversion the acquisition takes, not the readings made of them, and the
core tells the buzzer at once from its own thread; a thread of the app's switches the stock driver, whose ioctls can
sleep. Continuity converts every 1.56 ms (the chip's fastest) through AD1's pre-filter at 10 kOhm, where the stock
row has 100 kOhm: after a contact the conversions settle with a time constant of some 2 ms in place of 5 ms
(measured on the meter), so a firm contact sounds some 10 ms after it closes, and a touch shorter than that may not
reach the threshold at all - the input network itself settles too. The rules:

- **Continuity** sounds from the first conversion at or under the threshold (10 Ohm to start with) and holds while
  the conversions stay under twice it - a light touch reads some ohms and wanders about the threshold. It sounds
  50 ms at least, so the shortest touch is heard, and stops on the second open conversion in a row but no sooner than
  10 ms after the last closed one, so a scratchy contact or a read the system held up does not chop it.
- **Diode:** within 30 mV of zero (until 40 mV) the same continuous beep; a good junction, 30 mV to 2 V (until it
  leaves 25 mV to 2.05 V), one 100 ms chirp once two conversions in a row say so - a conversion caught while the
  probes land on a short or leave it does not chirp.
- **Limits:** a reading outside them sounds until one is inside or the limits go off.
- Another function ends a beep at once; HOLD ends it, as no conversion is taken.
- The curtain's Beeper switch mutes all of it (kept in the settings): the rules run on, and what they tell the
  buzzer goes through a gate the app holds (`meter/src/app/beep.rs`), so a beep that was sounding stops at once and
  one that is due when the switch goes on again sounds.

The bar graph is fed the same way (`core/bar.rs`): between two frames the core keeps the conversion to show - the
newest, a value over an overload, in continuity the lowest - so a contact too short for any reading (a reading is an
overload when any conversion of its block is) still reaches the bar; the screen flips it in at the next vblank
([dm858-display.md](dm858-display.md)).

## Statistics and memory

The statistics (`core/stats.rs`) count the readings since the last clear: n, mean, the sample standard deviation
(n - 1), the lowest and the highest (with the readings they came from), an exact running total; overloads and readings
without a signal are counted apart, not included. MIN, MAX, AVERAGE and TOTAL on the read-out, the trend's column,
the Math page and `CALC:AVER` are these numbers.

The memory (`core/memory.rs`) keeps the newest million readings in a ring that one writer fills and any reader reads
without locks; a reader gets a reading whole or learns that it is gone. The trend chart's columns
(`core/columns.rs`) read it.

What clears what:

| Event | Memory (trend) | Statistics |
|---|---|---|
| Another function, sensor type, chopper setting; dB/dBm on or off, a new dB reference | cleared | reset |
| The same function again; REL on, off or zeroed; MIN/MAX/AVERAGE/TOTAL; range, rate, filter | kept (a gap) | kept |
| Hold, Single | a gap, a lone reading | kept |
| An overload, no signal | a marked reading | counted, not included |
| Clear | cleared | reset |

## The front end

The core drives a front end through `Converter` (`hal/src/dm858/frontend.rs`): `configure` takes a concrete range
and starts an epoch, `poll` hands over each conversion once (with its epoch, index, time, aperture, value and flags) or
says when the next is due. Neither blocks. The HY3131 front end (`hal/src/dm858/native.rs`) reads the chip by its own
flags on the DC functions, ohms, continuity, diode and AC: the chip sets `AD1F` or `RMSF` in `INTF` as a result
lands, and the reader takes each conversion just after the chip's running period says it landed - the data first,
then `INTF` - probing `INTF` alone only to narrow where the next lands. It counts conversions by time: one a read held
up by the system missed is counted lost, never handed over twice. Frequency, period, capacitance and the sensor still
run through the first interface (`adapter.rs`: a reading of it is a conversion, its overload on a ranged function the
rail, 0 Hz no signal, a missing calibration flagged). With `OPEN_DM_NATIVE_STATS` set the reader writes a line every
2 s: its looks, the results found and taken, probes, skips, phases lost, the latest look and the period it measures.
The simulator (`sim.rs`) has two profiles: Ideal (exact, settled at once, nothing lost; the UI
scripts run on it) and DM858 (the converter's timing, settling, noise, mains hum, one result register that loses
what is not fetched in time, the rail, reciprocal counter gates, the thermocouple's cold-junction phases), with every
conversion tagged with the truth so the tests can check what the core made of it.

## SCPI

`dmmd` runs the same core. `READ?` stops the trigger model, arms it and returns fresh readings (after a function change,
settled readings of the new function); `INIT` arms it and `FETC?` returns what it took (-230 when there is no reading
of the present configuration); `TRIG:COUN` and `SAMP:COUN` count apart; `READ?` that would wait for a bus trigger is
-214. An overload is 9.9E+37 by its sign, a reading without a number 9.91E+37.

Numbers are written as the stock firmware writes them, eight decimals in scientific notation (`-6.25665493E-06`,
`0.00000000E+00`; `DIG` takes 4 to 8). `CONF?` answers as the stock does: the function by its 34401A name, the range in
use and the resolution the read-out shows there (`VOLT 1.00000000E+01,1.00000000E-04`; a function without a range
answers with its name). The rate can also be set the stock's way, as integration time in power-line cycles:
`[SENSe:]<function>:NPLC 0.4|5|20` (Fast, Medium, Slow; a value between rounds up, `MIN` is 0.4, `MAX` and `DEF` 20)
on DCV, DCI, RES and FRES, and `<function>:NPLC?` answers it. Two differences remain: the rate is one for all
functions, where the stock keeps an NPLC per function, and `CONF?` gives the resolution of our read-out - 4.5 digits
at Fast, where the stock's says 3.5.

## Checked on the meter, still to come

The core and the trend are tested in simulation (properties under timing jitter and stalls, the settle and discard
rules mutation-checked). On the meter: the converter's periods and settling per range, the noise per range and rate,
mains rejection, accuracy against the stock and a reference meter (the top ohm range's calibration units among them,
see [dm858-hy3131.md](dm858-hy3131.md#calibration-files-and-the-decode)), the autorange and overload points, and a
native HY3131 front end (conversions from the chip's `INTF` flags, the counter's reciprocal gates).
