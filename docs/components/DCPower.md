# DC power: volts and amps at once

The HY3131 can measure power and the stock DM858 does not offer it. This page is what the chip has for it, what the
board does with the chip, what was measured on a meter, and how a DC power reading (volts times amps) can be built
on that. The power reading itself is not in the firmware yet.

## What the chip has

From the [datasheet](../datasheet/HYCON_HY3131_Datasheet_V10_EN.pdf):

- Three converters. AD1 is the precise one (24 bits, slow). AD2 and AD3 are fast ones (19 bits), each with an input
  selector of its own: the + input is one of OP1O, OP2O, PB4, PB7, the - input one of RLU, AGND, PB3, PB5.
- Two op-amps, OP1 and OP2, whose + input is one of SENSE, FB, RLU, AGND and four PB pins.
- A block after the fast converters that gives the mean of the square of one of them, or - with `SVXI` - the mean
  of AD2 times AD3: real power. `SPHACAL` (R36) trims the phase between the two.

## What the stock firmware uses

All hundred register rows of the stock (`hal/src/dm858/stock_config.rs`) were read for this:

- No row switches AD3 on (R34 bit 7) and none switches OP2 on (R32 bit 7).
- AC volts: OP1 on SENSE, then parts outside the chip, then PB4 into AD2.
- AC current: the shunt at PB1 into OP1, its output into AD2. DC current: the same into AD1, or PB1 straight into
  AD1 on the rows without gain.
- So both AC paths need the one op-amp the stock uses, and the stock's table of main and second measurements has
  no pair of a voltage and a current.

## The relay outputs

The relays hang on a shift register's outputs, Q0 to Q6; what each one switches is in [FrontEnd.md](FrontEnd.md),
traced on a board, and the bytes for each function and range are in [dm858-595-map.md](../dm858-595-map.md). The
one that matters here is Q1, the V jack's coupling: **with Q1 at 1 the jack is connected straight through and a DC
voltage on it reaches the front end; with Q1 at 0 it sits behind a 100 nF capacitor.** The stock has Q1 at 0 only
in AC volts, frequency and period, where a 5 V DC source reads 1 mV.

## What was measured

On one DM858, with register writes over the command FIFO (`reg RR VV`, `readad`) and the relays left as each
function sets them. Every change was undone by choosing the function again.

**The second op-amp works.** AC volts, 1 V range, a function generator at 1 kHz on the V jack. OP2 on with its
+ input on SENSE (`reg 32 88`), AD3 on with its data in the read-out (`reg 34 85`; R35 is `50`, OP2O - AGND, in
the stock's row already). The mean-square register:

| Input | The stock's path (AD2) | OP2 and AD3 |
|---|---|---|
| 0.6 Vpp | 7.07e8 | 4.84e6 |
| 0.3 Vpp | 1.76e8 | 1.21e6 |
| OP2's + input on AGND | | about 4500 |
| OP2 off | | about 1.2e5 |
| AD3's gain 1 for 0.5 | | 1.92e7 |

Half the input gives a quarter on both paths, the signal goes with OP2's input and with OP2 itself, and the gain
step gives 3.96 times. So OP2's feedback is wired on the board and OP2 carries what is on SENSE to a fast converter,
at about a third of the stock path's gain.

**Volts and amps at once.** A 5 V DC supply: its positive side on the V jack and through a load into the current
jack, its return on COM (the wiring below). 10.3 mA flowed.

| What | Result |
|---|---|
| DC current, 100 mA range, 5 V on the V jack | 10.32 mA |
| DC current, 10 mA range, 5 V on the V jack | 10.251 mA |
| DC current, 1 A range | 18.7 mA |
| DC current, top range, and auto range | overload: AD1 at 3.69e6 counts |
| AC volts | 1.09 mV: the AC path blocks DC |
| DC volts, 10 V range (byte `07`): OP2 on SENSE into AD2 (`reg 26 b0`, `reg 29 60`; R27 is `55` already) | 4680 counts for 4.997 V, 37 with OP2 on AGND |
| the same, DC volts' main reading meanwhile | 5.02 V for 4.997 V |
| DC current, 1 A range (byte `06`), the divider written in (`2a 22`, `2d 90`, `2e 28`, `2f a0`), OP2 on SENSE into AD2 | **4900 counts**: the volts, while AD1 measures the amps |
| the same without the divider | saturated |

So in one relay state, by registers alone, the amps go the stock's way into AD1 and the volts go through the
divider, SENSE and OP2 into a fast converter.

**The voltage got into two current ranges, and Q1 is why.** In the table above the 1 A range reads 8 mA too much
and the top range an overload - and auto range starts on the top range, so DC current on auto showed "OL" and
stayed there. With the lead pulled from the V jack, auto range settled on 9.41 mA. Then the two ranges' rows were
written again with other relay bytes (`rawcfg`), the 5 V back on the V jack and 9 mA flowing:

| Range | The stock's byte | Reading | Q1 off | Reading |
|---|---|---|---|---|
| top (10 A) | `02` | 3.7e6 counts, overload | `00` | 1988 counts, 9 mA |
| top, Q0 on as well | `03` | 7350 counts, 39 mA | `01` | 1814 counts, 9 mA |
| 1 A | `06` | 17.7 mA | `04` | 8.9 mA |
| 100 mA | `2e` | 9.00 mA | `2c` | 9.02 mA |
| 10 mA | `2e` | 8.94 mA | `2c` | 8.98 mA |

Without a voltage the top range read the same with `00` as with `02` (1820 and 1864 to 1972 counts).

Then against a reference: a Keysight 34461A in series with the current jack, the meter on Slow, the 5 V on the V
jack. The supply's current wandered by a percent meanwhile, so on the two ranges where the answer was not plain the
two bytes took turns twelve times and every reading was divided by the reference's readings just before and after
it (24 pairs each):

| Range | Q1 on, the stock's byte | Q1 off |
|---|---|---|
| top (10 A) | overload | 8.21 mA for 8.62 mA: the range's last digits |
| 1 A | +101 % | -0.6 % |
| 100 mA | **+0.48 %** +- 0.08 | +0.02 % +- 0.07 |
| 10 mA | +0.01 % +- 0.09 | -0.09 % +- 0.11 |

So the firmware writes every DC current range without Q1 (`1c`, `1c`, `2c`, `2c`, `04`, `00`, `00`:
`dc_current_byte` in `hal/src/dm858/stock_config.rs`). With that, DC current on auto settles on the current with
the 5 V on the V jack, and the ranges from 10 mA up read it. The 100 uA and 1 mA ranges were changed without a
measurement of their own (they need a smaller current than the 9 mA at hand): with the V jack open, as in
calibration, Q1 has nothing to let in, and the top range reads the same either way then. Still to do: those two
ranges against a reference, with and without a voltage on the V jack; a large current on the top ranges. AC current
keeps the stock's bytes on every range: not measured.

**Q1 on is harmless once the divider is in, and the main converter can take both readings.** Power needs Q1 on:
it is what lets the V jack's DC in. Same wiring, 5 V and 9 mA, the 34461A in series, the meter on Slow, each state
in turn four times:

| State | 100 mA range against the reference | 1 A range |
|---|---|---|
| the range's own row, Q1 off | -0.19 % +- 0.10 | -0.97 % +- 0.09 (one digit of that range is 1 %) |
| the 10 V divider written into the row, Q1 on | -0.21 % +- 0.08 | -1.50 % +- 0.09 |
| the same with OP2 and AD2 on, reading the volts (4903 counts, steady) | +1.49 % +- 0.31 | +73 % +- 12 |

So what got into the current was the undivided voltage: with the divider in, Q1 on does not move the 100 mA
range. A fast converter running beside AD1 does, and badly where the shunt's signal is small.

Then the volts on the main converter, in the current's relay state: DC volts' 10 V row written in while the meter
stood on DC current's 100 mA range.

| State | AD1 counts for 4.997 V |
|---|---|
| DC volts, 10 V range, as the firmware sets it (byte `07`) | 2860992, 2860688 |
| that row in the current range's relay state, Q1 on (byte `2e`) | 2860592, 2860880, 2860560, 2860672 |
| the same with Q1 off (byte `2c`) | 15536, 12160 |

The same counts to a ten-thousandth: in one relay state AD1 reads the volts with one row and the amps with another.

## A DC power reading

What the measurements allow, best first:

1. **AD1 for both, in turn.** The relays stay as the current range has them, with Q1 on. Two register rows take
   turns: the current range's row with the divider written in, and the volts row. No relay moves, both readings
   keep AD1's resolution and DC volts' calibration may carry over (the counts above agree). Power is the product
   of two readings taken one after the other; energy is its sum over time.
2. **Both at once**, the volts on a fast converter through OP2 beside the amps on AD1. It works, but the fast
   converter shifts AD1 (the table above) and gives the volts 19 bits only. It is the way for real AC power, not
   for DC.

What it needs before it is a feature:

- **The time to change rows**: how long AD1 takes to settle after its input and the divider change, which sets
  how fast power can be read.
- **Which ranges pair, and a check of each pair** against a reference: tried so far are the 100 mA range with the
  10 V divider (both readings right) and the 1 A range with it (the current within its last digit).
- **Plain DC current keeps Q1 off**, so a voltage on the V jack disturbs nothing outside the power function.
- **The burden.** The voltage is taken before the shunt, so it includes the shunt's drop.

## AC power

Not tried as a whole; the board allows it ([FrontEnd.md](FrontEnd.md)), and each half has been seen working.

| What real AC power needs | On the board |
|---|---|
| The voltage at the chip while a current range is set | RL4 keeps the V jack on the divider's 10 MOhm in every relay state |
| The current on a fast converter | the stock's AC current path: the shunt at PB1, OP1, AD2 |
| The voltage on the other fast converter | OP2 on SENSE into AD3: unused by the stock, measured working at 1 kHz (above) |
| One reference for both | the shunts return to COM, which is PB3; the voltage is taken against the same ground |
| The product | in the chip: with `SVXI` the mean of AD2 times AD3, and `SPHACAL` (R36) to trim the phase |

So no relay state of its own: an AC current range as it is, with OP2, AD3 and the product switched on by
registers. What is not known:

- Both converters and the product running at once: never run.
- The voltage through OP2 skips the stock's AC stage: about a third of its level, its frequency response and
  accuracy unmeasured.
- The phase between the two paths, and whether one trim value holds over frequency.
- Whether the two fast converters disturb each other. One of them running shifts AD1 badly (above); AC power does
  not use AD1.
- A calibration for each pair of a voltage and a current range.

A first test: a function generator into a 100 Ohm metal film resistor (about 3.3 V and 33 mA from a 50 Ohm source
set to 5 Vrms), wired as below, the 100 mA range. Compare the chip's product with volts times amps taken one after
the other. Then a film capacitor of 1.5 uF in series: at 1 kHz that is 45 degrees, and the real power should fall
to about half of volts times amps.

## The wiring

```
supply + ---+--- load --- current jack
            +------------ V jack

supply - ---------------- COM jack
```

The current goes through the load into the current jack and out at COM. The V jack takes the supply's positive
side, before the load. Low voltage from an isolated supply only, while this is an experiment.
