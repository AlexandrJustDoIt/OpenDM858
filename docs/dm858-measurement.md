# The measurement core

One part of OpenDM858 measures: the core in `src/app/dmm/src/core/`. It owns the front end, makes the readings, keeps
them, and works out what follows from them. The screen, SCPI, the web page, the trend chart, the statistics, the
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
  UNCAL (no calibration: a nominal scale), EXTRAPOLATED (past the outermost calibration points and the overrange:
  their outer segment extended where the data sheet no longer holds), FILTER_FILLING, FILTER_RESET, GAP (not contiguous
  with the reading before: a configure, a hold, a trigger wait), LOST (conversions were missed before it),
  LIMIT_LO/HI/PASS (the limit test's verdict, while it is on),
  RANGE_SET (the first reading on a range that was set by hand, at once or by the search autorange starts with:
  the trend's scale starts over there; a range autorange takes while it measures marks nothing), PEAKS_OVER (with
  OVERLOAD, why it is one: the input's peaks within the reading reached where DC volts' 100 mV range comes near
  clipping, ran the converter of AC volts, AC current or power's amps to its rail, or are over the range a frequency
  or a period is counted on; below), OFF_RANGE (with OVERLOAD: too much current for the range set by hand, measured
  off its shunt, [FrontEnd.md](components/FrontEnd.md#too-much-current));
- `aux`: a thermocouple's cold junction, a counter's duty cycle.

## The rate: an averaging window

A reading averages the conversions of a window: Fast 25 ms, Medium 100 ms, Slow 400 ms (`core/timing.rs`). Medium and
Slow are whole cycles of both 50 Hz and 60 Hz, so mains hum picked up by the input averages out wherever the meter is
used; Fast is not, and does not reject it. The converter's period per configuration comes from the register rows the
stock writes and the datasheet's rate formulas (`src/app/hal/src/dm858/timing.rs`, held to the rows by a test; the
digits each rate shows are in [resolution.md](resolution.md)): DCV converts every 6.25 ms (16 conversions a Medium
reading), DCI every 25 ms, ohms 200 ms at Slow and 25 ms otherwise (the chopped rows: 25.8 ms measured), continuity
every 1.56 ms (the chip's fastest, the stock's row: the beeper judges each conversion, so a short contact is heard), ACV
and ACI every 53.3 ms (the RMS converter's results, as measured on the meter: one a reading at Fast and Medium, seven at
Slow; why no faster: [dm858-hy3131.md](dm858-hy3131.md#the-filters-of-the-rms-converter)). Frequency and period take a
reading from each gate of the counter, which is as long as the window and runs on to the end of the input's cycle. The
gate is the counter's own (`Setup::gate`): Slow's from the front panel, whatever the rate, while SCPI's aperture sets
the others until another function is chosen. Its ticks are the HY3131's crystal's, as timed against NTP
(`timing::counter_clock_hz`, [components/RTC.md](components/RTC.md)). Capacitance has no rate: it takes a reading from
each gate that ends on a whole cycle (0.85 s), or from a charge on 1 mF and 10 mF
([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured)). AC readings combine their conversions in quadrature,
periods and capacitance as a harmonic mean, the rest as a mean, each weighted by its aperture.

## Settling, autorange, losses

After a configure (`core/acquire.rs`) a conversion counts once its aperture began the configuration's settle time
later, and the `discard` conversions after the first such one drop too (the converter's filter still holds older
input). The settle times (`src/app/hal/src/dm858/timing.rs`) are generous seeds until the meter measures them; DC volts'
are measured. Its ranges from 10 V up read through the input divider's taps into the converter's input filter, and 10
V's tap charges it through about 1 MOhm, a 35 ms time constant: with the 50 ms the other ranges take, 10 V's first
reading coming from the 1 V range read 0.5 V high on 1 V. 10 V waits 400 ms, 100 V and 1000 V 150 ms. What is left is
the filter's dielectric absorption, about a thousandth of the step on it: after 1 V to 10 V on 1 V the first reading is
a few millivolts high (3 mV at Medium, 2.5 mV at Slow), fading over a second or two. The readings begun within 2 s of a
switch to one of these ranges - another function or range, not a rate - carry `SETTLING` (the tail in the timing table,
`Timing::tail_ns`), and the specification block says Settling in place of the figure until then. DC current's readings
carry it on every range: its shunts give the filter 0.3 V at most and 27 mV at 3 A, so what a voltage measured before
left there shows. The functions that do not read through the filter leave nothing on it
([dm858-hy3131.md](dm858-hy3131.md#the-pre-filter-at-rest)).

Autorange is a search across conversions: the first settled conversion on a range decides whether it is the range. A
range overloads above its full scale times the smaller of its overrange (120 %, none on the top ranges) and its
converter's ceiling (the ACV RMS rail); autorange moves up on an overload - straight to the range that fits when the
value is known, one range up when the converter's code is at its rail - and down after a reading that fits a smaller
range (its full scale, or 90 % of its overload point where that is lower), so no input bounces between two ranges. A
conversion of a range being left is never part of a reading, so an autoranged reading is never an overload below the
top range. Power looks for its range on the current function, whose conversions come sooner than power's own
([components/DCPower.md](components/DCPower.md#the-firmware)).

Frequency and period are ranged by the input's volts, which their value says nothing of. The front end looks at the
input beside the counter, finds the thresholds that count it, and asks for the range over this one or under it, with a
count or without (`RANGE_UP`, `RANGE_DOWN`); autorange takes that step. On a range set by hand an input over it is an
OVERLOAD, PEAKS_OVER saying why, as its count can be wrong
([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured)). Their ranges are AC volts', so they start on the one
AC volts or the other counter was on, from another function on the top one. The front end waits for the input itself -
100 ms, or 500 ms for the coupling capacitor when it comes from a function that lets DC through - and then looks for its
edges. A count during which the input changed is not a reading.

**Peaks over the 100 mV range.** The 100 mV range amplifies ten times (OP1) before the converter. A steady input is
linear to within 0.1 mV up to +-140 mV and the converter's counts end at +-143 mV (an overload, loud: the counts are
at their rail). A swing riding on the input - mains hum on a high-impedance source, a ripple - is clipped by the
amplifier from about 185 mV peaks on, before the converter averages it, so the conversions look sound and the reading
is silently wrong (measured with 50 mV and a sine: no error up to 180 mV peaks, -0.5 mV at 190, -2 mV at 200, at 50
and 60 Hz alike; a 3.3 MOhm source with mains hum read a fifth of its voltage). The HY3131's comparator watches the
amplifier's output between the conversions: its latch is set by a peak past +-162 mV at the input, the ends of its
reference ladder and the nearest it comes to where the clipping starts; the front end reads it with each conversion
and marks the conversion after a peak ([dm858-hy3131.md](dm858-hy3131.md#from-the-datasheet)). No conversion of
such a reading is clean to keep: the converter's filter spans 25 ms, four conversions, and mains hum peaks every
20 ms, so each conversion holds clipped peaks, and leaving the worst out would cut the wave's tops and shift the
average. So on the range set by hand the reading is an OVERLOAD, PEAKS_OVER saying why. Autorange steps up to 1 V at
the first such conversion (`core/acquire.rs`), with no reading of the 100 mV range - neither its value nor an OL -
and 1 V's headroom carries the swing (measured: 50 Hz on 50 mV up to 1 Vpp, peaks +550 and -450 mV, reads on 1 V as
through the 10 V range's divider, within 0.25 mV). It stays at least there - its search too - until five readings in a
row have peaks under 80 % of the comparator's point, estimated from their conversions (their middle and 2.8 times half
their swing: a conversion's filter averages much of a mains swing away, half the conversions' swing measured 0.51 of a
50 Hz sine's peak, 0.39 of a 60 Hz one's); each time going back meets the peaks again at once it waits twice as long,
so it never goes back and forth. Checked on the meter: every wrong reading marked at 50 and 60 Hz and either
polarity, the mark from 160 mV peaks on; none on a steady +-130 mV or 0 V, after a range change too; a swing around
+-10 mV with peaks to +-1 V both ways marked too. The watch marks the conversions after a peak, not those between,
which look sound: the bar and the beeper take the range as overloaded for 300 ms after a marked one
(`core/instrument.rs`). The latch is armed for the side of each conversion's sign; a count at
the converter's rail keeps its sign for it (a negative overload watches the negative peaks).

**The 1 V and 10 V ranges.** The 1 V range reads the input straight (the converter on PB<0>): linear to within
0.3 mV up to +-1.40 V against the 10 V range, its counts at their rail between 1.40 and 1.42 V - so set by hand it
shows to 140 % as 100 mV does (`range::shown_to`). It clips a swing the same way, from about 1.8 V peaks (50 Hz on
+0.5 V against the 10 V range: -2.6 mV at 1.8 V peaks, -30 mV at 2.0, -142 mV at 2.5, -425 mV at 10 V; the 100 mV
range's 185 mV is the same 1.85 V or so at the converter's input), and no watch for it is built yet: the comparator on
PB<0> trips on a steady +1.6 V or -1.7 V but misses a 50 Hz peak of 2 V; on OP1 made a follower of PB<0> it catches
the swings but trips at +1.3 V and only from -1.7 V; AD2 with its peak hold would see the peaks but running it moves
the 1 V reading by 0.6 % ([todo.md](todo.md)). The 10 V range reads a steady voltage within 0.7 mV of the 100 V range
up to 14.2 V (from a supply, so positive only), 1.2 mV low at 14.6 V, and is at its rail by 15 V: set by hand it shows
to 140 % too, where Rigol's software reads OL from 12 V. It carries a 50 Hz swing to +-10 V peaks (the generator's most)
as the 100 V range reads it, within 1.5 mV; a swing past 10 V is not measured.

**AC volts.** The 100 mV and 1 V ranges are linear to 140 % on a 1 kHz sine, within 0.02 % against the range over
them, and set by hand show that far; autorange keeps the data sheet's 120 %. AD2's samples reach their rail
(+-2^18) on a sine of about 147 % of full scale: the reading is 0.1 % low at 150 %, 1.5 % at 160 % (`range::ceiling`;
the 10 V range has the same counts per percent of range, its front end not measured past 7 V). A wave with more crest
than a sine reaches the rail sooner, and the RMS converter says nothing of it: on 1 V, 100 Hz pulses read right to a
crest factor of 4 at half scale and 2 at full scale, then fall away - 16 % low at a crest factor of 2.5 at full scale,
30 % at 3, where the data sheet promises a crest factor of 3. So the AC rows keep AD2's peaks (the peak hold, read and
cleared with each RMS result): a sample at the rail marks the result PEAKS_OVER, an OL on a range set by hand and a
step up in autorange as in DC volts - where the range over it reads the pulses right (0.995 V on 10 V) - and the box
says "Peaks over range". An RMS shows no peaks, so autorange goes back by the readings' count alone, waiting longer
each time it meets them again. DC past the range counts as peaks too: the converter then sits at its end and its RMS is
0.

**AC current** has the same converter and the same watch: AD2's samples reach their rail at 2.6 times a range's full
scale, the DC under the AC included. Pulses from 10 mA to 0.5 A, a tenth of the time, 147 mA RMS, are an OL on 100 mA,
where the clipped wave would read 73 mA. Autorange reads them on 1 A, within 0.1 %. A current's conversions say how far
from zero it went, so autorange goes down only to a range whose rail is over that by a quarter, without trying. What
the converter's offset and noise may add to the peaks is taken off first (`range::peak_doubt`): 0.24 A on 1 A, 0.4 A
on 3 A and 10 A. DC within that is found by the range under it, whose peaks watch sends autorange up again.

**AC volts while the input's DC moves.** AC volts settle for 200 ms, which the relays, the amplifier and the RMS
converter's filters take (measured). After a step of the DC under the signal, or an overload, the input's coupling
capacitor drains for a second or so longer, and part of that is in the RMS. The front end takes it off, and marks a
result UNSTEADY where that is not good to the data sheet's tolerance
([dm858-hy3131.md](dm858-hy3131.md#the-filters-of-the-rms-converter)). Such a result makes no reading and moves no
range: the core waits for the next. After 3 s of them, the time the data sheet asks for after connecting, it is no drain
but the input itself, changing below 20 Hz: the reading is an OVERLOAD, UNSTEADY saying why, and the box says "Unsteady
input".

A conversion the front end could not hand over in time is lost: the front end's index jumps, the core counts it,
drops the block it falls in, and marks the next reading LOST. The core runs on a thread of its own (real-time
priority on the meter), so a slow frame of the screen does not make it miss one.

## Filter, quantity, REL, limits

The filter (`core/filter.rs`) is Keithley's: the average of 10 or 50 readings, moving or repeating, starting over when a
reading leaves 1 % of the range's full scale. Its default, Auto (`FilterSpec::effective`), averages where the stock
does, at Slow: DCI over 8 readings and the ohms over 16 (3.2 s and 6.4 s), moving, starting over when a reading strays
ten counts of the 5.5 digits shown (0.01 % of the decade the range reads in: 1 mA on 3 A), so a step shows at once;
elsewhere it leaves the readings as measured. A reading records the filter it went through (its configuration's
`filter`). A moving filter's readings share most of their conversions: the statistics describe the filtered readings,
whose spread is about 1/sqrt(N) of the unfiltered ones' for N readings averaged (white noise), and they are not
independent. dB and dBm are stored quantities: a reading is stored in dB or dBm, as the DM858 defines them (dBm at the
reference resistance, 600 Ω as it starts; dB the dBm less a dB reference, 0 dBm as it starts - Measurement > dB and
dBm). REL is a switch of its own beside the calculations, as the DM858's Relative, and a lens: the readings stay as
measured and the reference is subtracted where they are shown - MIN, MAX and AVERAGE too - so REL on, off or zeroed
keeps the history. REL goes on zeroed on the reading on show, every time, and only ever on a reading in volts - turned
on in dB, it turns dB off and waits for the next one; dB and dBm turn it off. A reference is never an overload or a
reading without a number. The limits judge each reading as shown.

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
- Another function ends a beep at once; HOLD ends it, as no conversion is taken.
- The limit test's sounds are not the core's but the app's: one after a verdict has held
  (`src/app/meter/src/app/limit_sound.rs`, [ui.md](ui.md#the-limit-test)).
- The curtain's Beeper switch mutes all of it (kept in the settings): the rules run on, and what they tell the
  buzzer goes through a gate the app holds (`src/app/meter/src/app/beep.rs`), so a beep that was sounding stops at once
  and one that is due when the switch goes on again sounds.

The bar graph is fed the same way (`core/bar.rs`): between two frames the core keeps the conversion to show - the
newest, a value over an overload, in continuity the lowest - so a contact too short for any reading (a reading is an
overload when any conversion of its block is) still reaches the bar; the screen flips it in at the next vblank
([dm858-display.md](dm858-display.md)). A conversion that leaves its reading without a number has none for the bar
either (`Acquisition::no_value`).

## Statistics and memory

The statistics (`core/stats.rs`) count the readings since the last clear: n, mean, the sample standard deviation
(n - 1), the lowest and the highest (with the readings they came from), an exact running total; overloads and readings
without a signal are counted apart, not included. MIN, MAX and AVERAGE on the read-out, the trend's column,
the Statistics view and `CALC:AVER` are these numbers.

The memory (`core/memory.rs`) keeps the newest million readings in a ring that one writer fills and any reader reads
without locks; a reader gets a reading whole or learns that it is gone. The trend chart's columns
(`core/columns.rs`) read it.

What clears what:

| Event | Memory (trend) | Statistics |
|---|---|---|
| Another function, sensor type, chopper setting; dB/dBm on or off, a new dB reference or reference resistance | cleared | reset |
| The same function again; REL on, off or zeroed; MIN/MAX/AVERAGE; range, rate, filter | kept (a gap) | kept |
| Hold, Single | a gap, a lone reading | kept |
| An overload, no signal | a marked reading | counted, not included |
| Clear | cleared | reset |

## The front end

The core drives a front end through `Converter` (`src/app/hal/src/dm858/frontend.rs`): `configure` takes a concrete
range and starts an epoch, `poll` hands over each conversion once (with its epoch, index, time, aperture, value and
flags) or says when the next is due. Neither blocks. The HY3131 front end (`src/app/hal/src/dm858/native.rs`) reads the
chip by its own flags on the DC functions, ohms, continuity, diode and AC: the chip sets `AD1F` or `RMSF` in `INTF` as a
result lands, and the reader takes each conversion just after the chip's running period says it landed - the data first,
then `INTF` - probing `INTF` alone only to narrow where the next lands. It counts conversions by time: one a read held
up by the system missed is counted lost, never handed over twice. Frequency, period, capacitance and the sensor keep
the driver's own reads, which gate them by themselves (`native/polled.rs`: a reading of the driver is a conversion,
its overload on a ranged function the rail, 0 Hz no signal, a missing calibration flagged). With `OPEN_DM_NATIVE_STATS`
set the reader writes a line every 2 s: its looks, the results found and taken, probes, skips, phases lost, the latest
look and the period it measures. `OPEN_DM_FE_TRACE` logs the driver's every step (each RMS result, each gate, each
capacitance overload); without it the log, which lives in RAM, holds only what happens rarely and stays small over days
of measuring. The simulator (`sim.rs`) has two profiles: Ideal (exact, settled at once, nothing lost; the UI
scripts run on it) and DM858 (the converter's timing, settling, noise, mains hum, one result register that loses
what is not fetched in time, the rail, reciprocal counter gates), with every
conversion tagged with the truth so the tests can check what the core made of it.

## SCPI

SCPI (`src/app/dmm/src/scpi/`, [scpi.md](scpi.md)) runs on the same core, through the app. `READ?` stops the trigger
model, arms it with the trigger settings and answers the readings it takes - fresh ones, taken after a configuration
change and its settling; `INIT` arms it and `FETC?` answers what it took once it is done; `TRIG:COUN` and `SAMP:COUN`
count apart; a `READ?` that would wait for a bus trigger is -214. The reading memory SCPI reads is a window of the
core's memory: the acquisition's readings, the oldest taken out by `R?` and `DATA:REMove?`. An overload is 9.9E+37 by
its sign, a reading without a number 9.91E+37.

Numbers are written as Keysight's meters write them, nine digits with their signs (`+1.49998600E+00`). The rate is
the integration time in power-line cycles: `[SENSe:]<function>:NPLC 0.4|5|20` (Fast, Medium, Slow; a value between
rounds up, beyond 20 is 20 and -222), a resolution the fastest rate that reaches it on the range in use. Each function
keeps its own range, rate and null on SCPI's side, the present function's following the core.

## Tests

The core and the trend are tested in simulation: properties under timing jitter and stalls, the settle and discard
rules mutation-checked. What was measured on a meter is in
[dm858-reference-measurements.md](dm858-reference-measurements.md) and [resolution.md](resolution.md).
