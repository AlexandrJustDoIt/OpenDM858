# To do

What is known to be open: in the measurement front end, with the features it makes possible, and in the UI. Each entry says what
it is, why it matters and what it takes. The research behind them is in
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

## Features

### DC power: volts times amps

Measured to be possible with the relays in one state: the main converter reads the current with one register row
and the voltage with another, in turn. Nothing clicks, both readings keep their full resolution, and DC volts'
calibration looks as if it carries over ([components/DCPower.md](components/DCPower.md)).

- **To do first:** how long the converter needs to settle after each change of row, which sets how fast power can
  be shown; then each pair of a voltage and a current range against a reference.
- **Then:** a power function in the core (a reading made of two), its place in the UI, energy as its sum over
  time.
- **Wiring:** the supply's positive side on the V jack and through the load into the current jack, its return on
  COM. The voltage is taken before the shunt, so it includes the shunt's drop.

### AC power

The board allows it and each half was seen working, the whole was never run: the current on one fast converter,
the voltage on the other, and the chip's own product of the two. The open questions - the phase between the two
paths, the voltage path's accuracy, a calibration - and a first test with a generator and a 100 Ohm resistor are
in [components/DCPower.md](components/DCPower.md#ac-power).

- **Order:** after DC power, on the same wiring.

### A high-impedance input on the low DC volt ranges

Relay output Q6 drives the relay that puts the divider's 10 MOhm on the input, and the firmware keeps it at 0: the
10 MOhm is always there. With Q6 at 1 the relay is released and the 10 MOhm is off the input - taken to be the
stock's choice between 10 MOhm and more than 10 GOhm on the 100 mV and 1 V ranges
([components/FrontEnd.md](components/FrontEnd.md)).

- **To find out:** that the low DC volt ranges still read right with Q6 at 1, which register row the stock uses
  for it, and the input current then.
- **Then:** a setting, and its mark on the read-out.

## UI

### The trend's gestures under fuzzing

Tried by hand on a meter, the touch engine holds; the trend does not always: odd behaviour at the edges of what it
is given, not in ordinary use. It has unit tests and UI scripts for the cases that were thought of, and nothing
that looks for the ones that were not.

- **To do:** a fuzzer for the trend's model - random sequences of touches (one and two fingers, starts and ends in
  any order, cancels, points outside the plot), of new readings, of clears and of range and function changes
  between them - with the invariants checked after every step: the view stays inside the data or the axis
  limits, spans stay positive and finite, nothing panics, a gesture that ends leaves no gesture state behind.
- **And:** every failure found kept as a fixed test, with the smallest sequence that shows it.
- **Start with:** what was seen on the meter - touching and moving: one finger dragging the plot, and what a
  finger that keeps moving does to it.

### The trend is slow when its vertical scale changes

Seen on the meter: changing the vertical scale of the trend is slow, where moving along time is not.

- **To find out:** where the time goes - the redraw of the whole plot for every step of the gesture, the axis and
  its labels laid out again, or the columns of the history worked out again though only the scale changed.
- **It takes:** the frame times of a vertical pinch and drag from the meter's own statistics, against a
  horizontal one, then the cure that fits: nothing recomputed that the scale does not change, and the redraw kept
  to the plot.
