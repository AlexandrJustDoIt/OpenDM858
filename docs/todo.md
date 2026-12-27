# To do

What is known to be open: in the measurement front end, with the features it makes possible. Each entry says what it
is, why it matters and what it takes. The research behind them is in
[components/FrontEnd.md](components/FrontEnd.md) and [components/DCPower.md](components/DCPower.md).

## Checks

### The current ranges with mains voltage on the V jack

Up to 9 V DC and 7 V AC on the V jack move no current reading by more than 0.05 % of its range
([components/DCPower.md](components/DCPower.md#the-v-jack-on-the-current-ranges)). More was not tried.

- **To find out:** what 230 V on the V jack does to a current reading, range by range.

### The warm-up's thresholds

The warm-up judges the front end's temperature (the HY3131's die sensor) by thresholds not yet measured from cold:
settled under 0.05 degrees C a minute over 3 minutes, warming again over 0.15 ([accuracy.md](accuracy.md#the-warm-up)).

- **To log:** the meter off for about two hours, then on; our image back over FEL; the app logs a line a probe
  (`die ... C`) - an hour of them, with a short on the input to see the zero settle as well.
- **Then:** the settle threshold where the drift stands 30 minutes after power-on (the data sheet's warm-up), and a
  time-left estimate from the curve. SCPI's `SYST:TEMP?` reads the die sensor too.

### AC current's relay byte on 1 A

The stock was captured with relay byte 2e on 1 A, where OpenDM858 writes 06
([dm858-595-map.md](dm858-595-map.md)). 2e is the byte of 10 and 100 mA, whose shunt is the 10 Ohm one.

- **To find out:** the stock's byte there once more, settled, with a current flowing.

### Capacitance on a film capacitor

Capacitance measures as the stock does, on the factory's points
([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured)). An electrolytic a Keysight reads at 20.59 uF reads
4.7 % over on 100 uF - within what electrolytics do between methods, but not a test of the calibration.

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
- **Built:** DC power's volts at the load, SENSE in the reading card: AD1 reads the drop from Sense HI, on the load's
  minus, to COM ([components/DCPower.md](components/DCPower.md#the-volts-at-the-load)).
- **Built:** power's calibration in Settings > Calibration ([ui.md](ui.md#calibration)): the zeros, the volts' scale
  against DC volts, AD2's reference ratio against DC current; the script commands (`power zero`, `power volts`,
  `power amps`) still take them by hand.
- **To do:** a procedure that measures the current path's resistance (the leads, the meter's own) so AC power can read
  its volts at the load too, taking the current squared times it off.
- **To check:** SENSE with nothing on Sense HI (it has to say so); volts past 40 V (the 100 V and 1000 V taps), 10 A
  past 5 A.
- **To check again:** the findings that rest on writes whose last bit the HY3131 lost before MOSI drove at 10 mA -
  the list in [components/SPI.md](components/SPI.md#earlier-findings-to-check-again).
- **Wiring:** the supply's positive side on the V jack and through the load into the current jack, its return on
  COM. The volts then include the current path's drop, from the load's minus to COM; with SENSE, the V jack on the
  load's plus and Sense HI on its minus, they are the load's own.

### AC power

The same set-up measures it: the chip's product is real power, and the volts' and amps' true RMS come with it - the
firmware's AC power takes the amps' in windows of their own. Open: a reactive load, the high-voltage taps' phase,
ranges for mains voltages ([components/DCPower.md](components/DCPower.md#ac-power)).

### The duty cycle of strong fast inputs on AUTO

AUTO counts an input between 4 and 40 V of its peak on the 10 V range, which has no duty cycle over 1 kHz: the 12 and
24 V of a fan, a lamp or a motor drive. The 100 V range has it, set by hand
([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured), the counter's duty cycle).

- **It takes:** a rule that sends an input over 1 kHz from 10 V up and keeps it on 100 V, without the overload a range
  set by hand shows for one sent up.
- **Its price:** the 100 V range set by hand counts a sine of 7 V by 1 to 7 ppm from one reading to the next, from 1 kHz
  up, where the 10 V range does by 0.3 to 2. A pulse it counts from 9 V peak to peak on, not always at 8 V.

### A peaks watch for the DC volt 1 V range

The 1 V range clips a swing silently from about 1.8 V peaks, as the 100 mV range does from 185 mV
([dm858-measurement.md](dm858-measurement.md)), and has no watch: the comparator on its input misses a 50 Hz peak,
on OP1 as a follower its thresholds sit off by some 0.3 V, and AD2 moves the reading by 0.6 %.

- **To do:** add the spread estimate for 1 V after metrology research. HARD.
- **The estimate:** the conversions' spread as the 100 mV range had it before the comparator (their middle and 2.8
  times half their swing past 1.7 V) - it catches mains hum, marks a 50 Hz swing from about 1.35 V peaks (early), and
  misses ripple at 100 Hz and up, which the converter's filter hides from the conversions.

### The tops of the 10 V ranges

AC volts 10 V has AD2's counts of 1 V but its front end is not measured past 7 V RMS: set by hand it stays at the data
sheet's 120 %, where 100 mV and 1 V show 140 %. The DC volt 10 V range shows 140 % by its steady readings
([dm858-measurement.md](dm858-measurement.md)); where a swing on it clips past 10 V peaks is not known.

- **To find out:** AC 10 V to 14 V RMS, and DC 10 V with a swing past 10 V, from a source of more than 10 V peaks.
- **Then:** the AC 10 V range set by hand to its measured end.

### DC current's pulses on the small shunts

DC current up to 100 mA reads pulses low once they pass about 0.4 A, where the input's diode bridge starts to take a
part of the current, and says nothing of it: pulses from 10 mA to 0.5 A, a tenth of the time, read 52 mA of their 59 mA
on 100 mA, by autorange too. On 1 A they read right, and up to 0.3 A on 100 mA. AD1 has no peak hold, and AD2 beside it
moves its reading. To find out: a look with AC current's row now and then, or when a reading moves; and what the stock
shows.
