# The front end, traced

How the DM858's jacks reach the HY3131: the relays, the shunts and the divider, followed on an opened board by its
owner with the meter off, and matched against what was measured on a running meter
([DCPower.md](DCPower.md)). The record is [frontend.json](frontend.json): every connection with how it is known.
[frontend.py](frontend.py) draws the picture below from it and checks its relay bytes against the stock tables
(`python3 docs/components/frontend.py --check`, also run by CI).

![The DM858's front end as traced: the relays, the shunts, the divider network and the HY3131's pins](frontend.svg)

## The relay outputs

The relays hang on a 74AHC595 shift register. The small ones (Hongfa HFD4/4.5-S, two poles) have their coil between
a supply rail and the register's output, with no driver: **they pull in when their bit is 0**. The power relay
(Hongfa HF3FF, one pole) is driven through a transistor: **it pulls in when Q3 is 1**.

| Output | 595 pin | Drives | What it does |
|---|---|---|---|
| Q0 | 15 | RL5 | closes the PTC-protected line from the V jack to the HY3131's RLD (pin 1) through 100 Ohm: the source line of ohms, diode and capacitance. Open in DC volts only |
| Q1 | 1 | RL1 | the V jack's coupling: released, straight through; pulled in, through C3 (100 nF) |
| Q2 | 2 | RL3 | pulled in, joins the input to the PTC; its second pole carries RLU (pin 47) and, through a resistor, PB8 (pin 17) |
| Q3 | 3 | power relay | released, R21 (9 mOhm) is straight across the current input; pulled in, R21 is out and the current goes to the small shunts |
| Q4 | 4 | RL2 | which small shunt: released, the 330 Ohm; pulled in, three 10 Ohm in parallel. One pole carries the current, the other the sense line |
| Q5 | 5 | U2027 | the select input of a 3157 analog switch on the 10 Ohm resistors; its other pins are not traced |
| Q6 | 6 | RL4 | pulled in, the input is on the divider's 10 MOhm; released, it is not: more than 10 GOhm (the stock's "10G", byte 43h). The firmware sets it on 100 mV and 1 V with Measurement > Input impedance >10 GOhm |

## What each function sets

From the relay bytes (`src/app/hal/src/dm858/stock_config.rs`) and the table above:

| Function | Range | Byte | RL5 (Q0): ohms source line | RL1 (Q1): V jack | RL3 (Q2) | Power relay (Q3): current goes to | RL2 (Q4): small shunt | U2027 (Q5) |
|---|---|---|---|---|---|---|---|---|
| DC volts | 100 mV | 03 | open | DC | pulled in | R21 | 10 Ohm | 0 |
| DC volts | 1 V | 03 | open | DC | pulled in | R21 | 10 Ohm | 0 |
| DC volts | 10 V | 07 | open | DC | released | R21 | 10 Ohm | 0 |
| DC volts | 100 V | 07 | open | DC | released | R21 | 10 Ohm | 0 |
| DC volts | 1000 V | 07 | open | DC | released | R21 | 10 Ohm | 0 |
| AC volts | 100 mV | 00 | closed | through C3 | pulled in | R21 | 10 Ohm | 0 |
| AC volts | 1 V | 04 | closed | through C3 | released | R21 | 10 Ohm | 0 |
| AC volts | 10 V | 04 | closed | through C3 | released | R21 | 10 Ohm | 0 |
| AC volts | 100 V | 04 | closed | through C3 | released | R21 | 10 Ohm | 0 |
| AC volts | 750 V | 04 | closed | through C3 | released | R21 | 10 Ohm | 0 |
| DC current | 100 uA | 1c | closed | through C3 | released | small shunts | 330 Ohm | 0 |
| AC current | 100 uA | 1e | closed | DC | released | small shunts | 330 Ohm | 0 |
| DC current | 1 mA | 1c | closed | through C3 | released | small shunts | 330 Ohm | 0 |
| AC current | 1 mA | 1e | closed | DC | released | small shunts | 330 Ohm | 0 |
| DC current | 10 mA | 2c | closed | through C3 | released | small shunts | 10 Ohm | 1 |
| AC current | 10 mA | 2e | closed | DC | released | small shunts | 10 Ohm | 1 |
| DC current | 100 mA | 2c | closed | through C3 | released | small shunts | 10 Ohm | 1 |
| AC current | 100 mA | 2e | closed | DC | released | small shunts | 10 Ohm | 1 |
| DC current | 1 A to 10 A | 04 | closed | through C3 | released | R21 | 10 Ohm | 0 |
| AC current | 1 A to 10 A | 06 | closed | DC | released | R21 | 10 Ohm | 0 |
| resistance, capacitance, continuity, diode | all | 02 | closed | DC | pulled in | R21 | 10 Ohm | 0 |

RL4 (Q6) is pulled in throughout - the 10 MOhm is on the input - but on 100 mV and 1 V with the input impedance at
>10 GOhm, where Q6 is 1 (DC volts 43h).

## What follows from it

- **A meter without power is a 9 mOhm path** from the current jack to COM (measured: 0 Ohm), and its V jack is off
  the divider.
- **A current with a voltage on the V jack.** The stock leaves Q1 at 1 in every current range, the V jack straight
  through, and every tap of the divider open. This firmware has the divider's 10 kOhm tap on SENSE in all of them,
  which keeps the voltage out of the amps, and DC current with Q1 at 0, the jack behind C3
  ([DCPower.md](DCPower.md#the-v-jack-on-the-current-ranges)).
- **The shunt is read between PB1 and PB3.** PB1 (pin 15) is on RL2's sense pole through 10 kOhm, PB3 (pin 10) is
  on COM, where all the shunts and the clamp return. PB0 (pin 16) taps the same sense point through 1.5 MOhm.
- **Q6 off the divider: the high-impedance input.** With RL4 released the divider is off the input, the stock's "10G"
  on 100 mV and 1 V (its `RIGOL_ADC_SetDcvImpe`: relay byte 43h). Measured through 3.3 MOhm: the 1 V range reads the
  source's full voltage then, and 10.2-10.3 MOhm of input with the divider on (100 mV and 1 V alike); 11.2 MOhm
  from 10 V up, where the divider is always on.
- **The 100 mV range amplifies before the converter** (OP1, ten times): linear to within 0.1 mV up to +-140 mV, the
  converter's counts ending at +-143 mV; a swing on the input is clipped there from about 185 mV peaks, silently -
  the HY3131's comparator watches for it, and the reading is OL then
  ([dm858-measurement.md](../dm858-measurement.md)). A high-impedance source picks up mains hum that clips so:
  through 3.3 MOhm the 100 mV range read a fifth of the voltage, on the stock too - it looked like a load of about
  1 MOhm, and is none (a battery behind 46 kOhm read the divider alone).
- **The diode bridge clamps the small shunts**, from the fused current line to COM. R21 is outside it.
- **The 4-wire sense jacks reach the chip directly**: Sense HI on PB<2>, Sense LO on PB<5>, by the stock's 4-wire
  rows (their AD1 inputs and OP1's against the 2-wire rows'); no relay and no divider - 10 V on Sense HI puts AD1 at
  its rail. DC power's volts at the load read Sense HI ([DCPower.md](DCPower.md#the-volts-at-the-load)).

## Too much current

On a range up to 100 mA the current goes through the small shunts, and what is over about 0.4 A through the diode
bridge across them. Rigol gives them 15 minutes over 1 A, then they have to cool. Autorange leaves them in 0.15 s a
range. On a range set by hand, in HOLD and between a program's triggers nothing would, so the core watches the current
in every settled conversion (`Acquisition::watch_current`): after 2 s of too much - the value past what the range
shows, or its peaks past the converter - the front end goes to 10 A, with R21 straight across the jack, and finds the
range for the current from there.

The range set by hand stays the one on show, and its reading an overload with the current that flows: "Too much
current: 150 mA", or "Peaks over range" where only the peaks are too much. The front end goes back to the range set once
the current is under 95 % of its overload point. The time without too much current counts back, so a load that starts,
or draws a pulse now and then, moves nothing. 1 A and 3 A by hand do the same with no relay moving.

R21 takes far less of the circuit's volts than the small shunts. A source with little more than those volts - a single
cell straight across the jack - so gives more current once R21 is in, as it does when autorange goes up.

R21 takes the jack's 10 A, but not for good: over 7 A Rigol gives it 30 s on and 30 s off. The meter cannot switch the
current off, only choose the shunt it goes through. So it counts the 30 s down beside the reading ("Over 7 A: switch
off in 24 s"), and back up while the current is under 7 A (`src/app/meter/src/app/large_current.rs`).

## When the program is gone

The 595 holds its byte for as long as it has power, whatever becomes of the program that wrote it. On a range up to
100 mA the power relay then stays pulled in, and the small shunts carry whatever current the circuit gives, with nobody
there to move the range: with the program killed at 50 mA on the 100 mA range, the path was still 3.4 Ohm 12 s later.

So the meter runs as two processes (`src/app/meter/src/guard.rs`). The guard starts the program and waits; the program
tells it the relays' byte before each write, and four times a second from the measuring thread. When the program ends,
or says nothing for 10 s, the guard writes the last byte with Q3 at 0: the current is on R21, the other relays stay.

| The program, 50 mA on the 100 mA range | The current is on R21 | Then |
|---|---|---|
| crashes (killed, or aborted by a panic) | at once | it is started again after 1 s |
| hangs (stopped with SIGSTOP) | after 10 s | it is stopped, and started again |
| is told to stop, as when the meter is switched off | at once | nothing |

- Started again, the program is on the function and range it was on, and says in the curtain what happened. The wait
  doubles, up to 30 s, while the program does not last a minute.
- An update being written holds the guard off: cut off in the middle it would leave no system to start.
- A guard that is gone holds up nothing: the program measures on without it. `OPEN_DM_NO_GUARD=1` leaves it out, for a
  debugger that stops the program.
- It is no limit on the current; that is the program's ([above](#too-much-current)). A system that stands still as a
  whole takes the guard with it.

## What is not traced

- Which of a relay's common and normally closed contacts a trace lands on, where the record says "or": released,
  the two are joined inside the relay. That is so for RL3's second pole (RLU, PB8), for RL4 pin 7 to RL3 pin 4, and
  for the link at RL2 pin 2.
- The divider network's pins (a Caddock 1776-C481: 10 MOhm with 1.1111 MOhm, 101.01 kOhm, 10.01 kOhm and
  1.0001 kOhm by its datasheet), and where they meet the chip. Its inside is drawn as its values say.
- RL3 pins 2 and 5, RL2 pin 4, U2027's signal pins, the 2222 transistor's other pins, the value of the resistor
  to PB8, and the AC stage between the chip's op-amp and PB4.
