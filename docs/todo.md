# To do

What is known to be open: in the measurement front end, with the features it makes possible. Each entry says what it
is, why it matters and what it takes. The research behind them is in
[components/FrontEnd.md](components/FrontEnd.md) and [components/DCPower.md](components/DCPower.md).

## Checks

### AC current with a voltage on the V jack

DC current is written with relay output Q1 at 0: the V jack then sits behind a 100 nF capacitor, and a DC voltage
on it no longer gets into the reading. AC current keeps the stock's relay bytes, with Q1 at 1 and the jack connected
straight through - and a capacitor would not keep an AC voltage out anyway.

- **To find out:** how far an AC or a DC voltage on the V jack moves an AC current reading, range by range.
- **It takes:** a known AC current through the current jack (a function generator and a resistor), a voltage on the
  V jack from the same source, and a reference meter in series.
- **If it does move:** Q1 at 0 would cure the DC part only. The rest needs another way: a relay state that takes
  the jack off the front end, or the voltage's share measured and taken out.

### A large current on the DC current ranges

The relay bytes of DC current were changed and checked with 9 mA. Nothing in the traced circuit makes the top of a
range behave otherwise - Q1's relay is on the V jack's side, not in the current's path - but it was not measured.

- **To find out:** that the 100 mA, 1 A and top ranges read a current near their full scale as before.
- **It takes:** a supply and a load for 100 mA, 1 A and a few amps, and a reference meter in series.

### The warm-up's thresholds

The warm-up judges the front end's temperature (the HY3131's die sensor) by thresholds not yet measured from cold:
settled under 0.05 degrees C a minute over 3 minutes, warming again over 0.15 ([accuracy.md](accuracy.md#the-warm-up)).

- **To log:** the meter off for about two hours, then on; our image back over FEL; the app logs a line a probe
  (`die ... C`) - an hour of them, with a short on the input to see the zero settle as well.
- **Then:** the settle threshold where the drift stands 30 minutes after power-on (the data sheet's warm-up), and a
  time-left estimate from the curve. SCPI's `SYST:TEMP?` reads the die sensor too.

### The calibration's guided step on the other functions

The user's calibration points are checked on the meter on DC volts 100 mV: a +130 mV point measured from the
generator moves the range's reading there from 129.80 mV to 130.00 mV, the switch and RESET bring the factory's back.
AC volts, the ohms and the currents go through the same step and decode and are not tried.

- **To check:** a point on each with a reference on the input, the reading against the reference after it.

### The first reading after 1 V to 10 V

Seen on the meter, DC volts with 0 V on the input from a generator switched on a second before: the first reading
after a step from the 1 V range to 10 V read +408 mV, the next two +22.6 and +2.1 mV, then the input's 0.3 mV - about
300 ms to settle, where the core's settle time for that change is shorter. The same step with the input steady for a
while read clean. It matters wherever the range steps up through 10 V: the trend and the statistics keep the stray
reading.

- **To find out:** the settling after that change against what the input did just before (open, hum, a step), and
  the other steps into the divider's ranges.
- **Then:** settle times that cover it, or a settle that waits for two conversions in a row to agree.

### Capacitance on a film capacitor

Capacitance measures as the stock does, on the factory's points (docs/dm858-hy3131.md, item 4). An electrolytic a
Keysight reads at 20.59 uF reads 4.7 % over on 100 uF - within what electrolytics do between methods, but not a test of
the calibration.

- **To check:** a film or C0G capacitor near the middle of each range against a reference meter (the calibration's own
  error), and each range's scatter against the fourth digit's half count (docs/resolution.md).

## Features

### DC power: volts times amps

Measured: the chip's two fast converters sample the amps and the volts together and average their product; volts
and amps read in turn by the main converter are not power (a 100 Hz ripple came out 22 % low). The set-up, the
start of both converters on one clock edge, the phase trim, the volts' tap, the rebuild of the chip's AC/DC split
from every update, and the accuracy are in [components/DCPower.md](components/DCPower.md).

- **Built:** DC power and AC power in the HAL and the core
  ([components/DCPower.md](components/DCPower.md#the-firmware)), measured on the meter. On the screen
  ([ui.md](ui.md#the-main-screen)): their keys after the amps (one key each for resistance and the counter), the volts,
  amps and power factor beside the watts, the reasons a reading has no number, the Energy view.
- **Built:** DC power's volts at the load, SENSE in the reading card: AD1 reads the drop from Sense LO, on the load's
  minus, to COM ([components/DCPower.md](components/DCPower.md#the-volts-at-the-load)).
- **Built:** power's calibration in Settings > Calibration ([ui.md](ui.md#calibration)): the zeros, the volts' scale
  against DC volts, AD2's reference ratio against DC current; the script commands (`power zero`, `power volts`,
  `power amps`) still take them by hand.
- **To do:** a procedure that measures the current path's resistance (the leads, the meter's own) so AC power can read
  its volts at the load too, taking the current squared times it off.
- **To check:** volts past 40 V (the 100 V and 1000 V taps), 10 A past 5 A, AC power on 1 A to 10 A.
- **To check again:** the findings that rest on writes whose last bit the HY3131 lost before MOSI drove at 10 mA -
  the list in [components/SPI.md](components/SPI.md#earlier-findings-to-check-again).
- **Wiring:** the supply's positive side on the V jack and through the load into the current jack, its return on
  COM. The volts then include the current path's drop, from the load's minus to COM; with SENSE, the V jack on the
  load's plus and Sense LO on its minus, they are the load's own.

### AC power

The same set-up measures it: the chip's product is real power, and the volts' and amps' true RMS come with it - the
firmware's AC power takes the amps' in windows of their own. Open: a reactive load, the high-voltage taps' phase,
ranges for mains voltages ([components/DCPower.md](components/DCPower.md#ac-power)).

### A peaks watch for the DC volt 1 V range

The 1 V range clips a swing silently from about 1.8 V peaks, as the 100 mV range does from 185 mV
([dm858-measurement.md](dm858-measurement.md)), and has no watch: the comparator on its input misses a 50 Hz peak,
on OP1 as a follower its thresholds sit off by some 0.3 V, and AD2 moves the reading by 0.6 %.

- **To do:** add the spread estimate for 1 V after metrology research. HARD.
- **The estimate:** the conversions' spread as the 100 mV range had it before the comparator (their middle and 2.8
  times half their swing past 1.7 V) - it catches mains hum, marks a 50 Hz swing from about 1.35 V peaks (early), and
  misses ripple at 100 Hz and up, which the converter's filter hides from the conversions.

### The tops of the 10 V ranges

The DC volt 10 V range carries a swing to the generator's +-10 V and is not measured past 10 V (it stays at the data
sheet's 120 %); AC volts 10 V has AD2's counts of 1 V but its front end is not measured past 7 V RMS.

- **To find out:** with a supply over 10 V (and the generator on it for a swing): DC 10 V's linear end and where a
  swing clips; AC 10 V to 14 V RMS.
- **Then:** the 10 V ranges set by hand to their measured end, as 100 mV and 1 V.

### AC current's crest

AC current reads through the same RMS converter as AC volts and likely clips a high crest the same way; its rows
have no peak hold yet. To find out on a current source with pulses, then the same watch.

### Frequency on whole cycles

FREQ and PERIOD restart the counter every 55 ms and read it mid-cycle: a cycle of quantization in every window. The
chip's own gate - CTA preset, `CTF` at its end, as capacitance runs it - holds whole cycles only, good to one SYSCLK
tick. A gate with no input edge yet does not start: CTA stays at its preset.

- **To do:** FREQ and PERIOD on the chip's gates, with a gate long enough for the slowest input and a timeout for none.
