# Power: volts and amps at once

The HY3131 measures power itself: two fast converters that sample together, and a block that averages their
product. The stock DM858 does not use it. This page is what the chip has for power (from the datasheet and its block
diagram), what the board lets it see, everything that was measured on one meter, the model of the chip's AC/DC split
that the measurements established, and the firmware built on it: the DC power and AC power functions
([The firmware](#the-firmware)).

## The answer

Power is the mean of the product of volts and amps, not the product of their means. A meter that reads volts, then
amps, misses whatever moves between the two and within them: on a 100 Hz ripple through a resistor the product of
the two readings is 22 % low, however accurate each one is. The chip's two fast converters, AD2 (amps) and AD3
(volts), sample together, and the chip averages their product: that is the basis. What it takes, all measured:

1. **AD2 and AD3 started on one clock edge.** Started by two register writes, as a row write does, they pair their
   samples differently every time: the product at 1 kHz came out anywhere from 29 % low to 4 % high. With the chip's
   crystal stopped while both are switched on, they start on its first edge, and the product repeats.
2. **The phase trimmed** with `SPHACAL` (R36), as the datasheet means it to be.
3. **The volts on the 10 kOhm tap**: the 100 kOhm tap the DC volts row uses is 22 % low at 5 kHz.
4. **Every 53 ms update read, and the AC/DC split rebuilt.** The chip's split into a DC part (window means) and an AC
   part (a high-passed product) is exact above 15 Hz, but a load that changes at 0.3 to 12 Hz is counted up to 3.7
   times - a load switched on and off twice a second read 85 % high. The split is now known exactly (below); from
   consecutive updates the true mean product follows, within about 3 % for sines and steps at 0.2 to 6 Hz. 7 to
   11 Hz, around half the update rate, cannot be recovered, and has to be flagged.
5. **Zeros and scales set against a precise reference**: AD1 with the fast converters stopped meanwhile, or - as the
   firmware does now - the converters' zero on AGND at each start and the user's calibration against DC volts.
6. **The app's own row writes** (a range change, the die probe) restart AD2 the plain way: the start of point 1 has
   to follow each.

What it gives, against an independent truth (the meter's own DC volts, AC volts and DC current, read on their own
rows): DC power within 0.08 %; steady AC from 50 Hz to 5 kHz within 0.1 to 0.4 %, about the truth's own uncertainty;
a bandwidth of about 15 kHz. Not checked: currents past 5 A, AC power from 1 A up, the high-voltage taps with real
voltages, and reactive loads ([Still open](#still-open)).

## What the chip has

From the [datasheet](../datasheet/HYCON_HY3131_Datasheet_V10_EN.pdf), section 13.2 and its block diagram (page 32),
sections 6, 8 to 11:

- **Clocks.** One crystal, 4.9152 MHz (`ENOSC`, R33 bit 5). AD1 samples at that over 30; AD2 and AD3 share one
  clock, the crystal over 2 or over 4 (`SAD2CLK`, R26 bit 3), and one oversampling ratio (`AD2OSR`, R26 bits 2-0,
  32 to 1024). With over 2 and 32, a sample every 13 us (76.8 kHz).
- **Inputs.** AD2's and AD3's + inputs are each one of OP1O, OP2O, PB4, PB7; the - inputs one of RLU, AGND, PB3, PB5
  (R27, R35); one reference for both (`SAD2RH`, `SAD2RL`, R27). Input gains 0.5, 1, 1.5, 2 (`AD2IG` R25 bits 7-6,
  `AD3IG` R35 bits 3-2); reference gains 1 or 1/3 (`AD2RG` R26 bit 4, `AD3RG` R34 bit 4); choppers (`ENCHOPAD2`
  R26 bit 5, `ENCHOPAD3` R34 bit 5) that halve the rate. "When AD2 and AD3 is used at the same time, it is
  suggested to connect AD2IN and AD3IN to AGND or to different PB<x> input."
- **The filters (the block diagram).** Each converter goes through a comb filter (sinc^3) to its 19-bit data, then
  into a low-pass filter of its own and a high-pass filter of its own: two low-pass filters, not one. Two product
  chains, each averaged: the upper one multiplies X (AD2, high-passed) by X, or by Y with `SVXI` (R34 bit 3); the
  lower one squares Y (AD3, high-passed). `SDO23` (R34 bit 2) only chooses what the registers show: AD2's or AD3's
  data word (R03-R05), low-pass mean (R06-R08) and chain (R09-R0D). So with `SVXI` on, the product and AD3's sum of
  squares run at once, and so do both means. The diagram names the upper chain RMS_V and the lower RMS_I: the
  designers meant AD2 for the volts, AD3 for the amps.

  | `SDO23` | `SVXI` | R09-R0D | R06-R08 |
  |---|---|---|---|
  | 0 | 0 | mean of X^2 | X's low-pass mean |
  | 0 | 1 | mean of X*Y | X's low-pass mean |
  | 1 | either | mean of Y^2 | Y's low-pass mean |

- **Formats.** Data words and low-pass means: 19 bits, sign-extended to 24. The chain: 38 bits sign-extended to 40,
  signed (a product can be negative).
- **The window.** `LPFBW` (R29 bits 5-3) sets how many samples a low-pass mean and a chain's mean take. The register
  table says the output rate is the input rate over that number; measured, the outputs come twice as often (below).
- **`SPHACAL` (R36).** "To measure Power, set AD2 and AD3 output in the same phase": bit 7 chooses whether AD2 lags
  (0) or leads (1) AD3, bits 6-0 by how many AD2 clock periods (0.41 us each with the clock over 2). "SPHACAL must be
  set first, then set ENAD2 and ENAD3 as 1."
- **AD1 and the fast ones.** "When AD1 and AD2/AD3 is on, users must not turn on/off AD to avoid different AD1
  Offset problem" (footnote 7).
- **Flags.** INTF (R1E): `RMSF`, `LPFF`, `AD1F`, `AD2F`, cleared when the register is read - the app's own loop reads
  it, so a tool must not.
- **Specifications.** AD2 and AD3's gain drifts 10 ppm/C (30 at most), AD1's 2.5. The op-amps' offset is up to
  2 mV without a chopper and 20 uV with one; only OP1 has a chopper (`OP1CHOP`, R33 bits 7-6, 1 or 2 kHz). AD2 and
  AD3 together draw about 3.1 mA.

What the stock firmware uses: none of its hundred rows (`src/app/hal/src/dm858/stock_config.rs`) switches AD3 or OP2 on.
AC volts goes from SENSE through OP1 and parts outside the chip to PB4 into AD2; AC current from the shunt at PB1
through OP1 into AD2. R36 reads `0C` on the unit measured; no row of ours writes it.

## The V jack's coupling (Q1)

The relays hang on a shift register's outputs, Q0 to Q6; what each one switches is in [FrontEnd.md](FrontEnd.md),
traced on a board, and the bytes for each function and range are in [dm858-595-map.md](../dm858-595-map.md). The one
that matters here is Q1: **with Q1 at 1 the V jack is connected straight through and a DC voltage on it reaches the
front end; with Q1 at 0 it sits behind a 100 nF capacitor.** The stock has Q1 at 0 only in AC volts, frequency and
period. Power needs Q1 at 1, which the stock's AC current bytes have.

A 5 V DC supply, its positive side on the V jack and through a load into the current jack (the wiring below), 9 mA:
with Q1 at 1 and no divider, the undivided voltage got into two current ranges (1 A read 17.7 mA, the top range
overloaded). Against a Keysight 34461A in series, the meter on Slow, 24 pairs each:

| Range | Q1 on, the stock's byte | Q1 off |
|---|---|---|
| top (10 A) | overload | 8.21 mA for 8.62 mA: the range's last digits |
| 1 A | +101 % | -0.6 % |
| 100 mA | **+0.48 %** +- 0.08 | +0.02 % +- 0.07 |
| 10 mA | +0.01 % +- 0.09 | -0.09 % +- 0.11 |

So the firmware writes every DC current range without Q1 (`dc_current_byte` in `src/app/hal/src/dm858/stock_config.rs`).
With the 10 V divider written into the row, Q1 on does not move the current: 100 mA -0.21 % against -0.19 % on its
own row, 1 A -1.50 % against -0.97 % (the 34461A); and in the AD1 tests below the 1 A range read its own row's value
within 0.02 mA at Slow and at Fast.

### The V jack on the current ranges

An AC voltage passes the capacitor, and AC current has Q1 at 1. With nothing in the current jack and 7 V at 57 Hz on
the V jack, the stock's rows and relay bytes read, in % of range:

| | 100 uA | 1 mA | 10 mA | 100 mA | 1 A | 3 A | 10 A |
|---|---|---|---|---|---|---|---|
| DC current | 0.07 | 0.02 | 0.07 | 0.02 | 0.30 | overload | overload |
| AC current | 0.04 | 0.01 | 0.05 | 0.01 | 0.30 | overload | overload |

- **3 A and 10 A** pull RL3 in with the last byte of the stock's table, and RL3 joins the V jack to the input through
  the PTC. The stock's own top range has the byte before that one, RL3 released, and so have these two
  (`range::stock_index`). The shunt is the same, R21, and the current reads alike either way
  ([dm858-595-map.md](../dm858-595-map.md)).
- **The rest** comes through SENSE. The stock's rows open every tap of the divider, so the jack's volts stand on it
  undivided, beside the amplifier. The 10 kOhm tap divides them by 1000 (`TAP_10K`, the tap power reads the volts on).

With both, 9 V DC of either sign and 7 V AC at 57 Hz and 1 kHz on the jack move no range by more than 0.01 %; at 10 kHz
AC current's 1 A range moves by 0.05 % and its 100 uA range by 0.02 %. With 0 V on the jack every range reads the zero
of the stock's row within 0.003 %. Mains voltages on the jack are not tried.

With a current flowing: 10 V DC on the V jack, the DL3031A drawing the current from the same supply through the current
jack. DC current less its zero against the load's own reading; AC current against the load's setting, a square of 50 Hz:

| | 1 A | 3 A | 10 A |
|---|---|---|---|
| DC current | 0.5 A +0.07 %, 1 A +0.03 % | as 10 A, within 0.02 % at 2 A and 2.8 A | 2 A and 5 A +0.04 % |
| AC current | 0.4 A 0.00 % | 1 A -0.42 % | 1.5 A -0.37 % |

With the last byte of the stock's table AC current reads 6.5 mA there on 3 A and 10 A, whatever flows; with 1.5 V on
the jack it reads right. DC current does not bend near a range's top: from 0.6 to 1.18 A the 1 A range stays 0.02 to
0.03 % over the load's reading, and from 30 to 118 mA the 100 mA range reads 0.07 to 0.16 % under the 1 A range, within
what the load wanders there.

## Why not AD1

### Volts and amps in turn

In one relay state (the current range's, Q1 on) AD1 can read the amps with the range's row and the volts with the
DC volts row: the counts for 4.997 V agreed to a ten-thousandth with DC volts' own (2860992 against 2860592 to
2860880), and no relay moves. Each switch of rows needs 0.6 to 1 s for AD1 to settle fully (the 10 V divider's
35 ms, then a 0.3 s tail: -390 ppm at 300-400 ms, -50 ppm at 1 s).

But two readings in turn are not power. 4 V plus a 100 Hz sine of 6 Vpp through 471.6 Ohm:

| | Power |
|---|---|
| truth, (Vdc^2 + Vac^2)/R from the meter's own DC and AC volts | 34.755 mW |
| volts times amps, each read on its own | 27.074 mW, **-22.1 %** |
| AD2 + AD3, the means' product plus the chip's mean product | 34.661 mW, -0.27 % |

On plain DC both are right. Anything that moves - ripple, a pulsed load, a load on a source with resistance - is
lost to the readings in turn.

### AD1 with a fast converter beside it

AD1 for the amps and AD2 for the volts at the same time fails on the datasheet's footnote 7. Each time AD2 is
switched on, or AD1 restarted while AD2 runs, AD1's offset lands on one of two levels, about half the time each,
steady to 1 uA - the same at 0 V, so an offset, not a gain:

| AD2's setting (R26) | 100 mA range | 1 A range |
|---|---|---|
| `B0` (chopper on, clock over 2) | +71 or +277 uA | +2.5 or +10 mA |
| `90` (chopper off), `A0` (`AD2RG` off) | +71 or +279 uA | |
| `B8`, `98` (clock over 4) | +3 or +158 uA | |
| started on one clock edge (below), `B0` | **+276 uA, 13 starts of 13** | +10.0 mA, 5 of 5 |
| started on one clock edge, `B8` | **+156 uA, 6 of 6** | +5.58 mA, 5 of 5 |

AD1 samples at the crystal over 30, AD2 at over 2 or over 4: which of two parities they start on decides the level.
Started together, the level repeats, and creeps 1 to 3 uA in 90 s; but AD2 sampling the volts also leaks about
2.3 uA per volt into AD1. Against AD1's own rows, -15 to +15 mA, 100 mA range, Medium:

| | AD1 amps + AD2 volts | AD2 amps + AD3 volts |
|---|---|---|
| volts, after a straight-line fit to AD1 | +-1.4 mV over +-7.2 V | +-1.4 mV |
| amps | -27 to +6 uA after the meter's own offset; +-6 uA with the leak taken out too | +-6 uA after a gain and offset fit (+11 at zero) |

So AD1 beside a fast converter gains nothing over the two fast converters, and costs a start sequence, an offset to
measure again and again, and a leak to correct.

## AD2 and AD3

### The set-up

The core on an AC current range: its row has AD1 off and AD2 on the amps (OP1 on the shunt at PB1, AD2 on OP1O against
PB3, the input common), and its relay byte has Q1 at 1. Registers written over the row:

| Register | Value | What |
|---|---|---|
| 2A, 2D, 2E, 2F | `22`, `0D`, `28`, `A0` | the 10 V volts through the 10 kOhm tap onto SENSE (AC volts 10 V's divider) |
| R32 | `8D` | OP2 on, its + input on SENSE; OP1 on, on PB1 (as the row); `BB` both on AGND, for the zero |
| R35 | `5C` | AD3 on OP2O against AGND, input gain 2 (the firmware: `54`, gain 1 - [Starting the converters](#starting-the-converters)) |
| R34 | `98` | AD3 on, reference gain 1/3, `SVXI` (the product); the firmware keeps `SDO23` on between its reads (`9C`) |
| R36 | `06` | `SPHACAL`: AD2 0.41 x 6 = 2.4 us behind AD3 |
| R25 | OPS<2> cleared | OP2's negative input as on 100 mA's row: the 10 mA and 1 A rows switch it, and the volts read at AD3's rail there |

X is AD2 (amps), Y is AD3 (volts). The 1 A and 10 A rows set AD2's reference gain and input gain 2 (R26 `90`, R25
`D3`/`D0`) where the smaller ranges have `80` and gain 1.5; power's own rows run the reference at 1 on every range
([AD2's reference from 1 A up](#ad2s-reference-from-1-a-up)). The measurements below were taken at AD3's input gain
2; the firmware's own are in [The firmware](#the-firmware).

### Starting the converters

The core's row write enables AD2, the register write after it AD3: two writes some microseconds apart, a random
phase of the shared clock between them. Pure sines of 6 Vpp, the product against the root of the two sums of
squares (1 for in-phase signals with no noise):

| Started | 100 Hz | 1 kHz |
|---|---|---|
| by two writes, six times | 0.9997 x5, 0.9729 | 0.715, 0.996, 0.715, 1.045, 0.992, 1.013 |
| on one clock edge, three times | 0.9997, 0.9997, 0.9997 | 0.9917, 0.9919, 0.9917 |

Values above 1 mean the samples are not just shifted in time but paired wrongly. The start that repeats: both
converters off (R26 and R34 cleared), `SPHACAL` written, the crystal stopped (R33 bit 5 cleared), both on, the crystal
on (R33 as before): both count from its first edge. Every row the app writes afterwards - a range change, the die
probe's return, which in AC rows also stops AD2 - starts AD2 the plain way again; the start has to follow, and the
updates until the filters refill (three) do not count.

**AD3 after its start.** Every time AD3 is switched on, its output runs high and fades: with the amplifiers on AGND,
at input gain 2, some 430 counts above where it settles, about 100 ms after the start, then down with a time constant
of about a second (35 mV of the volts). Toggled four times each with the power state running: AD3 alone off and on
rose every time it rose at all (3 of 4), AD2 alone or the crystal alone never, the full start and the start without
the `SPHACAL`/R35 writes alike; AD3's reference gain at 1 rose just as much in counts, its chopper on over the toggle
did not help. At input gain 1 the rise was 0 to 54 counts, gone within about a second (time constant 0.3 to 0.5 s).
The firmware runs AD3 at gain 1 - the volts then reach 42 V before its rail - and takes the zero after 16 updates.

### Reading

Several commands in one write to the FIFO run in one frame, about a millisecond apart: a read of the block with
`SDO23` at 0 (X's mean and the product), `SDO23` set, a read (Y's mean and Y's sum of squares), `SDO23` cleared. Both
low-pass filters run all the time, so the second read needs no settling: the means read 10269 and 93471 counts with
`SVXI` on, 10271 and 93473 with it off. Of 40 read-flip-read sequences, 39 saw one window in both reads; a read that
straddles an update shows itself (it matches neither neighbour) and is dropped. After `SVXI` changes, the next three
updates still hold some of the old chain: written right after a read, the change lands late in its update (the
firmware's log: 4 %, 48 % and 95 % the new chain, then all of it; the means move the same way when the amplifiers
switch).

The outputs come **18.73 times a second** (measured over 25 captures: 18.57 to 18.85), every 53.3 ms, twice what the
register table gives for `LPFBW` 110 (8192 samples at 76.8 kHz, 106.7 ms). The low-pass means are a boxcar of
106.7 ms (their response matches sinc^2 of that length: 0.857 at 2 Hz against 0.858, 0.701 at 3 Hz against 0.705):
each output covers the last two 53.3 ms halves.

### The volts path

The 10 V divider the DC volts row uses (2D `90`) puts SENSE on the 100 kOhm tap; the AC volts row's (2D `0D`) on the
10 kOhm tap, which is also the DC volts 100 V divider (2D `09`). Sines of 6 Vpp, AD3 at gain 1, against 100 Hz:

| Volts path | Counts per volt | 1 kHz | 5 kHz | 10 kHz | 20 kHz |
|---|---|---|---|---|---|
| 100 kOhm tap (2D `90`) | 20623 | 0.988 | 0.775 | 0.516 | 0.212 |
| 10 kOhm tap (2D `0D`) | 2061 | 1.001 | 0.996 | 0.967 | 0.667 |
| 10 kOhm tap (2D `09`) | 2062 | 1.001 | 0.997 | 0.973 | 0.682 |
| the amps (OP1, AD2) | | 1.001 | 1.001 | 0.991 | 0.730 |

The 100 kOhm tap is a single pole at about 6.1 kHz. The capacitor array (`ACC`, R30 bits 6-0, 0.2 to 25.4 pF) is no
help: the 5 kHz figure stayed 0.7748 from 0 to 127. Every path falls to about 0.7 at 20 kHz: that is the converters'
comb filter at this rate, the bandwidth of the whole measurement. The 10 kOhm tap gives a tenth of the signal; AD3's
gains win the counts back, not the noise, which is analog:

| AD3 on the 10 kOhm tap | Counts per volt | Low-pass mean's noise | Zero |
|---|---|---|---|
| gain 1, reference 1 (R35 `54`, R34 `88`) | 2062 | 0.24-0.40 mV | 287 counts |
| gain 2, reference 1 (`5C`, `88`) | 4108 | 0.30-0.34 mV | 570 |
| gain 2, reference 1/3 (`5C`, `98`) | 12446 | 0.22-0.33 mV | 2197 |

The zero is AD3's and OP2's (287 counts on both taps), about 0.14 V referred to the input on this tap: it has to be
measured, which OP2's input on AGND does without touching the converters. The 100 kOhm tap's mean is quieter
(0.02-0.1 mV). The 1000 V tap (2C `90`) gave 1245 counts per volt at gain 2, reference 1/3, noise 2.3 mV.

### The amps path

AC current's rows, against AD1's DC current on the same range, three levels each:

| Range | Counts per mA | Zero | The middle point off the line through the ends | Noise |
|---|---|---|---|---|
| 1 mA | 101720 | -4.1 uA | -0.006 % of the span | 0.02 uA |
| 10 mA | 10069 | -72 uA | -0.022 % | 0.23 uA |
| 100 mA | 1027.0 | -420 uA | -0.001 % | 1.2 uA |
| 1 A | 77.7 | -41 mA | -5.5 % | 65 uA |

The zeros are 0.4 to 0.7 % of the range and have to be measured; the choppers (OP1's at 1 kHz, AD2's, AD3's) left
them as they were. The 1 A figures come from 2 % of that range at most - the generator gives 19 mA - and mean only
that the 1 A and 10 A ranges need real currents to be judged.

### Phase

Pure sines at 1 kHz and 5 kHz, started on one edge for each value, the product against the root of the two sums of
squares:

| `SPHACAL` | 0x00 | 0x30 | 0x38 | 0x40 | 0x50 |
|---|---|---|---|---|---|
| 100 kOhm tap, 1 kHz | 0.98794 | 0.99931 | **0.99987** | 0.99990 | 0.99882 |
| 100 kOhm tap, 5 kHz | 0.79678 | 0.99849 | **0.99806** | 0.98727 | 0.93488 |

| `SPHACAL` | 0x00 | 0x04 | 0x06 | 0x08 | 0x0C | 0x84 |
|---|---|---|---|---|---|---|
| 10 kOhm tap, 5 kHz | 0.99737 | 0.99914 | **0.99964** | 0.99948 | 0.99718 | 0.99376 |

The 100 kOhm tap's pole is a 23 us delay at these frequencies (0x38); the 10 kOhm tap needs 2.4 us (0x06). A delay
cannot undo the 100 kOhm tap's loss of amplitude, so the 10 kOhm tap it is.

### The AC/DC split

The chip's product is of high-passed samples, so the full power is the means' product plus the chain:
P = (X - X0)(Y - Y0) + XY, with X0 and Y0 the zeros. Pure sines of 6 Vpp (no DC: the truth is the 100 Hz product),
what the chain keeps and what the window means take:

| f (Hz) | 0.2 | 0.5 | 1 | 2 | 3 | 5 | 7 | 10 | 15 | 20 | 50 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| the chain keeps | 0.03 | 0.17 | 0.65 | 2.05 | 3.01 | 1.92 | 0.60 | 1.08 | 0.993 | 0.995 | 0.996 |
| the means take | 0.97 | 0.98 | 0.95 | 0.87 | 0.72 | 0.43 | 0.15 | 0.02 | 0 | 0 | 0 |
| sum | 1.00 | 1.15 | 1.60 | 2.92 | 3.74 | 2.35 | 0.75 | 1.10 | 0.993 | 0.995 | 0.996 |

A high-pass filter cannot give three times its input. What fits: **the high-pass subtracts the low-pass output made
two updates earlier** - a window whose middle is about 133 ms behind the sample. Simulated (samples at 76.8 kHz, the
106.7 ms window every 53.3 ms) against the measurement:

| f (Hz) | 0.2 | 0.5 | 1 | 1.5 | 2 | 3 | 4 | 5 | 6 |
|---|---|---|---|---|---|---|---|---|---|
| subtracting the output one update back | 0.011 | 0.065 | 0.251 | 0.538 | 0.883 | 1.60 | 2.10 | 2.20 | 1.95 |
| **two updates back** | **0.028** | **0.174** | **0.654** | **1.332** | **2.053** | **3.006** | **2.845** | **1.879** | **0.969** |
| measured | 0.028 | 0.175 | 0.654 | 1.319 | 2.035 | 2.997 | 2.866 | 1.922 | 0.984 |

So the split is exact for anything above about 15 Hz (the window means stand still, the chain sees the whole of it)
and for plain DC. A load that changes at 0.3 to 12 Hz is counted wrongly, up to 3.7 times.

**The rebuild.** With the model, a window's mean of x*y follows from consecutive outputs. An output is the mean of two
halves: X(u) = (h(u-1) + h(u))/2, so the halves follow by h(u) = 2 X(u) - h(u-1), the same for Y (g) and the chain
(s). Within half j the high-pass subtracted a = X(j-2) and b = Y(j-2), so the half's mean product is
q(j) = s(j) + b h(j) + a g(j) - a b, and the power is the mean of q with the zeros taken out. The start of each
recursion is unknown; it shows as an alternation at half the update rate, 9.4 Hz, and is taken out as such. From
every update of eight to twelve seconds, against the truth:

| Sine | 0.2 Hz | 0.5 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 10 | 12 | 15 | 100 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| naive (means' product + chain) | 1.020 | 1.142 | 1.605 | 2.892 | 3.698 | 3.410 | 2.304 | 1.229 | 0.739 | 0.778 | 1.092 | 1.027 | 0.993 | 1.001 |
| **rebuilt** | 0.992 | 0.969 | 0.998 | 0.984 | 0.995 | 0.981 | 1.006 | 1.022 | 1.130 | 1.243 | 1.200 | 1.031 | 0.993 | 1.000 |

On a 3 V offset: 2 Hz 1.639 naive, 0.969 rebuilt; 1 Hz 1.194 and 0.968; 5 Hz 1.437 and 0.981. The rest of the error
at 0.2 to 0.5 Hz is the few periods in a capture. 7 to 11 Hz cannot be rebuilt: two overlapping halves do not tell
apart a real alternation at 9.4 Hz from the unknown start. The rebuild needs every update, without a gap.

**Slow load steps** - a load switched on and off, the commonest slow load: squares of 6 Vpp on 4 V, the truth from
the square's two plateaus (AD1 at Fast on a 0.1 Hz square: 6.25925 and 0.88981 V), d Vh^2/R + (1-d) Vl^2/R, the
scales from the plateaus too:

| Square | 0.2 Hz | 0.5 | 1 | 2 | 3 | 5 |
|---|---|---|---|---|---|---|
| 50 %, naive | -3.0 % | +17.9 % | +25.4 % | +56.3 % | +79.9 % | +38.5 % |
| 50 %, rebuilt | -7.4 % | +3.3 % | -3.6 % | -0.2 % | -0.05 % | -1.3 % |
| 20 %, naive | +14.2 % | +28.3 % | +69.8 % | +84.6 % | +69.0 % | +32.2 % |
| 20 %, rebuilt | -3.2 % | -3.3 % | -1.9 % | +1.0 % | +0.1 % | +2.5 % |

A capture holds 3 to 50 periods: the part-period at its ends is a few percent at the slow end. The rebuild was run over
each whole capture (10 to 16 s), the alternation taken out over all of it. Run in 2 s pieces instead, with the
alternation taken out piece by piece, it was off by up to 24 %: a step in a short piece spoils the estimate. A
firmware runs one recursion for as long as the updates come without a gap and refines the estimate all along.

### Accuracy

Steady waveforms (DC, and AC from 50 Hz up, where the split is exact) through 471.7 Ohm, against each waveform's own
DC level (AD1, DC volts) and true RMS (the meter's AC volts), P = (Vdc^2 + Vac^2) / R, R from plain DC; zeros and
scales set against AD1 in the same run:

| Waveform | Truth (mW) | AD2 + AD3 (mW) | Error |
|---|---|---|---|
| DC 2 V | 6.9011 | 6.8958 | -0.077 % |
| DC 4 V | 27.6361 | 27.6397 | +0.013 % |
| DC 7 V | 84.6646 | 84.6589 | -0.007 % |
| sine 50 Hz on 4 V | 34.8635 | 34.7273 | -0.391 % |
| sine 100 Hz on 4 V | 34.7705 | 34.7482 | -0.064 % |
| sine 1 kHz on 4 V | 34.8133 | 34.7566 | -0.163 % |
| sine 5 kHz on 4 V | 34.7244 | 34.7000 | -0.070 % |
| sine 100 Hz, no offset | 7.7049 | 7.7157 | +0.140 % |
| sine 1 kHz, no offset | 7.7284 | 7.7335 | +0.066 % |
| square 50 Hz, 50 % | 42.5538 | 42.3323 | -0.520 % |
| square 500 Hz, 50 % | 42.3380 | 42.2467 | -0.215 % |
| square 50 Hz, 20 % | 18.1024 | 17.9340 | -0.930 % |
| square 500 Hz, 20 % | 17.8569 | 17.8202 | -0.206 % |
| triangle 100 Hz on 4 V | 32.2142 | 32.1394 | -0.232 % |

AD2 + AD3 agree with themselves better than the truth does: the DC part is 27.00 to 27.05 mW for every symmetric
waveform on the 4 V offset, the sines' AC part 7.67 to 7.72 mW from 50 Hz to 5 kHz. The truth moves more: 0.27 %
higher at 50 Hz than at 100 Hz, and at 20 Hz the meter's AC volts gave nearly twice the AC power, where AD2 + AD3 read
what they read at every other frequency - the AC volts reading is no truth there. The 500 Hz square's AC part is
0.6 % under the 50 Hz one: its harmonics above the 15 kHz bandwidth.

The noise: one update's power varies by 0.02 % (DC, 2.7 V and 5.7 mA), 0.012 % (a 100 Hz sine) and 0.03 % (the
sine on 3 V) of the reading, as a standard deviation; half a second's ten updates by 0.004 to 0.009 %.

### Drift and restarts

Eighteen minutes, every 90 s: the converters started again on one edge; the true zeros (the generator at 0 V, nothing
flowing); the zeros with both op-amps' inputs on AGND (R32 `BB`), at 0 V and with 5 V and 9.6 mA on the jacks; the
5 V point. The 100 mA range, the volts on the 10 kOhm tap at gain 2, reference 1/3:

| | Over 18 minutes | Standard deviation |
|---|---|---|
| amps' true zero | 423 to 448 counts (24 uA): rising for the first 9 minutes, then flat | 6.6 counts |
| volts' true zero | 2132 to 2150 counts (1.4 mV) | 5.0 |
| amps' 5 V point less its zero | 9828 to 9834 counts (550 ppm) | |
| volts' 5 V point less its zero | 56228 to 56240 counts (220 ppm) | |
| amps' true zero less its AGND zero | 143 to 150 counts | about 2 |
| volts' true zero less its AGND zero | 489 to 502 counts | about 4 |
| AGND zero with 5 V on, less at 0 V | amps -0.7, volts -2.9 counts | |

- The amps' zero settles over the minutes after the converters start - their 3.1 mA warms the die - by 24 uA on the
  100 mA range; it has to be followed.
- The AGND zeros move with the true ones, and read the same with a load on: a true zero taken once with nothing on
  the jacks, then the AGND zero measured while the load runs (switching R32 touches no converter), follows the drift
  to about 2 uA and 0.3 mV.
- The starts on one edge repeated: no step between one cycle and the next.
- The source's steadiness shows in the spans above.

### AD2's reference from 1 A up

AC current's rows from 1 A up set AD2's reference at a third (`AD2RG`, R26 `90`); 100 mA and below run it at 1
(`80`). At a third, a start often leaves AD2 high and falling over seconds: on AGND some 200 counts over where it ends
0.2 s after the start and 70 over it when the zero's updates end (a time constant near 0.8 s), and on the inputs
falling for 4 s more. Other starts are flat from their first updates. The zero on AGND, taken in the first second,
caught the fall or did not, so each start's amps zero landed on one of two levels about 100 counts apart: 1.6 mA on
1 A, 10 to 15 mA on 3 A and 10 A, with nothing in the current jack. The 3 A range, eight starts each:

| AD2 | AGND zero | on the inputs, settled | over the zero |
|---|---|---|---|
| reference 1/3, the six starts that fell | 1529 to 1540 | 2022 to 2035 | 492 to 500 |
| reference 1/3, the two flat ones | 1424, 1432 | 2026, 2030 | 598, 602 |
| reference 1/3, input gain 1.5 | two levels again: two starts of eight fell | | 324 to 329, 434 to 439 |
| reference 1/3 set after the converters' start | two levels again: five of eight | | 484 to 515, 590 to 599 |
| reference 1 | 364 to 371 | 565 to 571 | 198 to 203 |

Neither the input gain nor when the reference is set changes it; at reference 1 no start fell, and the AGND zero's
updates scatter 4 counts where they scattered 15 to 40. AC current does not see it: its RMS takes no DC. So power
runs AD2's reference at 1 on every row (`stock_config::power_drops_ad2rg`).

From 1 A up its amps then read fewer counts than in AC current's row, whose calibration is their scale, by the
reference's ratio - 3 by the datasheet, 3.033 on this meter: on the datasheet's 3, against DC current on the same
range, the amps read 1.08 % low on 1 A, 1.10 % on 3 A and 1.09 % on 10 A, from 0.3 to 5 A, every point on a line
within 2 counts. One ratio for the three ranges, so one point gives it: `power amps A`, the unit's own ratio in the
power calibration (`calibration::POWER_AMPS_RATIO`); until it is taken the readings from 1 A up say UNCAL.

## The firmware

Two functions, DC power and AC power (`hal::dm858::power`, the native converter's power watch, the stock front end's
`power_*`): the range is the amps', the reading watts, and each reading carries the volts and the amps it came from.

**Starting.** A configure writes AC current's row for the amps range with the volts path over it and the amplifiers on
AGND. The watch then starts AD2 and AD3 on one edge, drops 16 updates (AD3's rise), takes the converters' zero over 12
- a zero whose volts still move more than 1.2 counts an update starts again, three times at most - moves the
amplifiers to the inputs and drops 5 more: the first conversion comes 37 updates (2 s) after the configure - and a
start whose path does not read back as written, or whose first conversion looks wrong, is put right or made again
([A start that reads wrong](#a-start-that-reads-wrong)). A row of
any other function switches AD3 off and clears R34 to R36, which few of the stock's rows write: with `SDO23`
left on, AC volts would read AD3's side. The first row after a start of the program does so too, as the chip keeps its
registers over one: AD3 left on by a run that ended in power puts DC current's zero off by 0.3 % of the range, on 3 A by
up to 4 %. Die probes are skipped while power runs: a probe stops both converters and would cost a start.

**Every update** is read in the gap between two, timed by the RMS converter's flag: AD3's side with `SDO23` on (Y's
mean and its sum of squares), AD2's with it off (X's mean and the upper chain), and the peak hold, whose samples are
those of the side `SDO23` shows: it stays off between the reads, on the amps, but for AC power's every second update,
which watches the volts. A missed update starts the rebuild again.

**The rebuild from the means alone.** A window's mean product is the chain's output and the mean over its two halves
of `b h + a g - a b`: only the halves of X and Y take part, not the chain's. So the upper chain switches between X times
Y and X squared without a break, and a window needs nothing of the chain but its output. The start's alternation is
followed by a running mean of the signed differences - of all of them for the first 256 halves, then exponential over
256 - which also follows the slow walk the outputs' rounding drives into it. In a model of the chip (unit tests with
noise and the rounding, 18 minutes): within 0.3 % from 0.2 to 13 Hz, and exact at mains frequencies, where the chip's
own split is a percent off at 60 Hz.

**Zeros and scales.** Each start's zero is the converters' own, on AGND. Over it, the true zero's offset - 147 counts
of the amps on 100 mA and some 240 of the volts on this meter - and the volts' scale are the user's power calibration
(`calibration::power_cal`, in the user's calibration file under a function number of its own). Settings >
Calibration takes it in three steps against the meter's own DC volts and DC current ([ui.md](../ui.md#calibration)):
the zeros of every range and of the volts with every lead out (DC volts and DC current look that nothing is on the
inputs first - a load switched off still draws its sense current, the DL3031A 39 uA at 10 V, and a zero would take it
for its own); the volts' scale; and AD2's reference ratio from 1 A up
([AD2's reference from 1 A up](#ad2s-reference-from-1-a-up)). The scale's point is a count over the converters' zero,
so a volts' zero taken after it moves it along. Script commands take the same by hand: `power zero` with the inputs
open takes the offsets of the volts and of the amps range on - `power zero amps` the amps' alone, a supply on the V
jack and nothing in the current jack, `power zero volts` the volts' alone, the V jack open; `power volts V` with V
volts on the V jack (as DC volts reads them) the volts' scale; `power amps A` on a range from 1 A up, its zero taken,
with A amps flowing (as DC current reads them) AD2's reference ratio there. From 1 A the amps' offsets are large -
some 2200, 200 and 200 counts on 1 A, 3 A and 10 A on this meter, 69, 61 and 60 mA - and the readings carry them
until the zero is taken. The amps' scale is AC current's calibration of the range (its points' slope), from 1 A up
times AD2's reference ratio; DC and AC agreed within 0.03 to 0.09 % on 1 mA to 100 mA. Without the power calibration
the readings say UNCAL and read on the nominal scales: 6223 counts a volt, and from 1 A up the datasheet's ratio of 3.

**What the steps found on this meter** (2026-12-20, a 10 V supply and the DL3031A):

- The reference is the DC function's reading before power's count. The reading after only checks that the source
  stayed within 0.2 %.
- The volts' counts at 10 V on the seven ranges agreed within 34 counts (0.05 %), so one scale serves them all. The
  scale taken on 10 A read DC volts' 10.00109 V as 10.00043 V a while later. It had moved 0.13 % since a scale
  taken by hand that morning, before AD1 ran beside the power converters.
- AD2's reference ratio came out at 3.046 at 1 A, 3.040 at 2 A and 3.037 at 2.5 A on zeros taken hours before. That
  is what a 3 mA offset makes of a gain: the 3 A range's zero had moved 10 counts since it was taken
  ([Still open](#still-open)). So the ratio waits for zeros at most 15 minutes old.

**What the display can trust.** A conversion is SATURATED with the amps' mean at the rail, PEAKS_OVER with a clipped
sample of theirs in its windows ([The amps' peaks](#the-amps-peaks)), OVERLOAD with the volts past 40 V (AD3 clips at
42 V) by their value or their peaks, UNSTEADY when content near half the update rate could put it off: the
rebuilt halves' signed second differences, a mean over 4 of them, their spread over 64 halves (3.4 s), the product of
x's and y's against the power of the last 256 conversions - over 0.055, both over 40 counts of noise. The core shows
an UNSTEADY reading as an overload with its reason. The spread, not the RMS: an alternation that stays - the start's,
and the jumps model errors give the recursion while content near 9.4 Hz lasts - kept the flag up for 27 s after a
10 Hz load stopped; as a spread it went in 3 s. Content within about 0.3 Hz of 9.4 Hz looks like a start and is not
seen.

#### The amps' peaks

A load that draws pulses has a small mean and a large peak. Where a peak passes what AD2 takes, the mean, the RMS and
the watts come out low, and look sound: pulses from 10 mA to 0.5 A, a tenth of the time, read 37 mA of their 59 mA on
100 mA. So every conversion watches the peak hold:

| Range | AD2 clips at | A quiet input's samples, at most from their mean |
|---|---|---|
| 100 uA, 1 mA | 256 uA, 2.6 mA | 38 uA (hum) |
| 10 mA, 100 mA | 25.6 mA, 256 mA | 0.4 mA |
| 1 A | 8.2 A | 8 mA |
| 3 A, 10 A | 78 A | 85 mA |

- **A clipped sample** makes the conversions PEAKS_OVER whose windows hold it: 4 updates of DC power, 28 of AC power,
  until its RMS is taken anew. On a range set by hand they are an overload, and the column says "peaks over 250 mA";
  autorange goes one range up.
- **Autorange goes down** to a range only when the peaks stay under 80 % of its end. Each conversion says how far from
  zero the amps went in the last second, their mean and their peaks together, less the noise above
  (`Conversion::peak`, `range::peak_to`, `range::peak_doubt`).
- **The volts' peaks** past AD3's end are an overload, and no reason for another range of the amps. AC power sees them
  in the peak hold; DC power takes them from the volts' mean and RMS, as a sine's.

**One current jack, two shunt paths.** The meter has one current jack: 100 uA to 100 mA take the small shunts behind
the power relay, 1 A to 10 A the 9 mOhm shunt (R21) straight across the input ([FrontEnd.md](FrontEnd.md)). RL3 stays
released on all of them: pulled in, it joins the V jack's supply to the input
([The V jack on the current ranges](#the-v-jack-on-the-current-ranges)).

**Autorange** judges the amps - AC power's RMS - over every range, and starts at the top, 10 A, as DC current's does:
a large current never meets the small shunts. It looks for the range on the rows of DC and AC current, the same shunts,
where power's start takes 2 s on every range (`Acquisition::look`):

- **DC current** looks on every range, 0.13 s, and finds the mean.
- **AC current** looks after it, 0.64 s, for the RMS and the peaks: for AC power on every range, as a current can be DC
  alone or AC alone; for DC power before it leaves the 9 mOhm shunt for a small one, and on a small one once the
  current was seen to swing. Its peaks count from its fourth result on, long before its RMS has settled.
- The range is the lowest that takes the amps - DC power's mean, AC power's RMS with the DC in it - and their peaks.
- **Power starts once**, on the range found. From there its own amps and peaks judge, and a step to another range looks
  there first. AC power's RMS is up to 1.3 s old by then, so its mean judges beside it: it is never over the RMS, and
  shows a step of the DC at once. A search goes over seven ranges at most: a load that switches on and off could keep
  it going.

**Measured** on one meter, a DG922 through 471.7 Ohm, the 10 mA range power-calibrated; the truth the meter's own DC
volts and DC current (the same current range), AC volts and AC current:

| Load | Power | Volts | Amps |
|---|---|---|---|
| DC, 4.5 V and 9.6 mA | -0.02 to +0.00 % | -0.01 to +0.01 % | -0.01 % |
| DC, 1.8 V and 3.8 mA | +0.04 to +0.11 % | +0.05 to +0.11 % | -0.01 to +0.01 % |
| DC, -2.7 V and -5.7 mA | -0.06 to -0.09 % | -0.04 to -0.06 % | -0.02 to -0.03 % |
| DC, 0.45 V and 0.96 mA | +0.05 to +0.27 % | +0.03 to +0.21 % | +0.03 to +0.08 % |
| AC power, sine 400 Hz, 1.27 V RMS | -0.003 % | -0.006 % | +0.005 % |
| AC power, sine 1 kHz | -0.03 % | -0.03 % | +0.01 % |

**With real currents** (2026-12-20): a 10 V supply through a DL3031A load in constant current; every range's amps
zero taken with the load off (`power zero amps`), the volts' scale against DC volts, AD2's reference ratio with
`power amps` at 2.5 A on 3 A. The truth DC volts and DC current at the same current, the current read before and
after; the amps as the screen shows them (to 1 mA on 3 A and 10 A), the watts to their full figures:

| Current | Range | Amps | Watts |
|---|---|---|---|
| 50 mA | 100 mA | -0.04 % | -0.10 % |
| 0.3 A | 1 A | +0.16 % | +0.14 % |
| 0.6 A | 1 A | +0.15 % | +0.11 % |
| 0.95 A | 1 A | +0.10 % | +0.07 % |
| 1 A | 3 A | +0.24 % | +0.03 % |
| 2 A | 3 A | +0.21 % | +0.07 % |
| 2.9 A | 3 A | +0.09 % | +0.03 % |
| 2 A | 10 A | +0.15 % | +0.08 % |
| 3.5 A | 10 A | 0.00 % | -0.03 % |
| 5 A | 10 A | +0.06 % | +0.03 % |

On autorange from the top the watts read +0.30 % at 0.5 A (on 1 A), +0.04 % at 2 A and +0.03 % at 5 A. Most of the amps'
part is their zero moving while the run went on: over its half hour the 1 A range's rose 1.1 mA (35 counts), 3 A's and
10 A's 1 to 3 mA, starts after it agreeing to 0.4 mA on 1 A and to the screen's last place on 3 A and 10 A. The 1 A
range reads to 1.182 A and is OL from 1.2 A. Below 50 mA the load's current wanders by up to 0.2 mA a minute; DC power
and DC current on the same range, one read between two of the other, agree within it - on 10 mA 0.008 mA at 9.7 mA, on
100 mA 0.07 mA from 11 to 91 mA.

At 50 Hz the meter's AC volts reads high itself; against AC current there (within 0.01 %) and the resistor, AC power
was 0.1 % low and DC power's watts within 0.01 %. The power factor of the resistor came out 0.9998 to 1.0001.

Squares of 6 Vpp on 4 V on 100 mA, every conversion over 20 s, against d P_hi + (1 - d) P_lo from the plateaus of a
0.05 Hz square: 2 Hz +0.23 % at 50 % and -0.12 % at 20 %, 1 Hz -0.28 %, 0.5 Hz at 20 % -0.21 %, 5 Hz -0.93 %; 3 Hz at
20 % +2.5 %, flagged. Sines of 6 Vpp on 4 V (the AC part 22 % of the power): 1, 2, 4, 6 and 12 Hz within 0.5 % and not
flagged; 7 Hz +2.5 % and 8 Hz +4.7 %, flagged; 11 Hz +1.8 %, not flagged - it shows far less in the band on the chip
than in the model.

**Rates.** 76.8 kHz samples, a 106.7 ms window every 53.3 ms. A longer window (`LPFBW` 111) halves the update rate and
moves the blind band down to about 4 Hz; a shorter one moves it up into the mains' band. AD1 is free meanwhile.

**On the screen** ([ui.md](../ui.md#the-main-screen)): the volts and the amps beside the watts - AC power with the power
factor and the apparent power - the reason a reading has no number, and the energy on a tab of its own. The energy is
the core's (`core::energy`): each reading's watts and amps over the time it covers - its aperture less what the readings
before it covered, as the windows overlap - while the readings run free. An overload's time, and time no reading
covered (a range change, a start), count apart as time without a reading: on the meter a minute of DC power on one
range lost none.

### AC power

The same set-up gives real power for AC loads, and with it the volts' true RMS (the lower chain) and, in windows with
`SVXI` off, the amps': apparent power and the power factor - the firmware's AC power, above. Mains frequencies are far
above the blind band. What mains needs besides: the 1000 V tap's frequency response and `SPHACAL` for it, ranges that
keep the converters off their rails (the 1000 V tap at gain 1, reference 1/3 reaches the 19-bit limit at about
420 V), and a test with a reactive load - a film capacitor of 1.5 uF in series with 100 Ohm is 45 degrees at 1 kHz,
where the real power should fall to about half of volts times amps; there a phase error matters as tan(45 degrees)
times the error.

**From 1 A up**, a 10 V supply through the DL3031A, the load switching at 50 Hz, two or three bursts a range. The truth
is DC volts times DC current less AC volts times AC current, read in the same burst: the supply's volts dip while the
current is high.

| Range | Current | AC power | DC power | DC power at the mean current, steady |
|---|---|---|---|---|
| 1 A | 0.05 to 1.45 A | -0.02 to -0.05 % | -0.04 to -0.11 % | -0.06 % |
| 3 A | 0.05 to 2.45 A | -0.17 to -0.35 % | -0.24 to -0.35 % | -0.17 % |
| 10 A | 0.05 to 4.05 A | -0.26 % | -0.27 % | -0.10 % |

The load's current wanders by 0.1 to 0.2 % within a burst. The power factor of such a load is far below 1, 0.73 at
0.05 to 1.45 A, though its volts hardly move: the power goes with the mean of the current, the apparent power with its
RMS.

### The volts at the load

The volts are read between the V jack and COM, and the current comes back through COM: they include the drop in the
current lead and in the meter's own current path - its shunt, fuses, wiring and contacts. On the bench here that was
57 mOhm from the load's minus to COM, 0.6 % of 10 V at 1 A and 2.9 % at 5 A; on 10 mA and 100 mA the shunts' 3.3 Ohm
alone drop 0.33 V at 100 mA, 3 % of 10 V.

DC power's SENSE, a switch in the reading card ([ui.md](../ui.md)), reads them at the load. The V lead carries no
current, so on the load's plus it already reads the plus there; the low side is Sense HI, a 4-wire jack, on the
load's minus. Not Sense LO: Rigol allows that jack 2 V from LO, and the load's minus is at the supply's voltage when
the lead to the current jack is off, or the clip lands on the load's plus; Sense HI may be 200 V away.

The stock's 4-wire rows take Sense HI on PB<2> and Sense LO on PB<5> straight to the chip, as their R24 (`SAD1FP`,
`SAD1FN`) and R32 (`SOP1P`) tell against the 2-wire rows' - no relay and no divider: Sense HI with 10 V on it puts AD1
at its rail. AD1, idle in power, reads Sense HI against COM (PB<3>) beside the power converters, set up as on DC
volts' 1 V range - R22, R23, R28, R25's `AD1IG`, R33's `SFT1` and `SAD1I`, R24 `A5` with its `SDIO` kept - so that
range's calibration gives the volts a count (`stock_config::power_row`). The watch takes the drop off the volts, and
the drop times the amps off the watts (`power::PowerWatch`): the mean of AD1's two codes before the newest. AD1 has a
step of the current at once, in one code; the means of AD2 and AD3 take two updates to it, through their low-pass
filter.

- **AD1 beside AD2 and AD3.** Running, AD1 moves AD2's zero by some 30 counts - 1 mA on 1 A, 8 mA on 3 A and 10 A -
  and as the datasheet warns, AD1's phase against the others at a start put AD1's zero and AD2's each on one of two
  levels, 1.6 mV apart for AD1 and 43 counts for AD2. So AD1 runs in every start of power, DC and AC, SENSE on or
  off, and the amps' zeros, taken once in DC power, hold its share in all of them; the start switches it off and on
  with the other two, the crystal stopped
  (`stock_config::power_start_writes`). Over eight starts the amps' zero then stayed within 6 counts and AD1 on one
  level. With SENSE off its input is COM on both sides (R24 `B5`): an open 4-wire jack can charge AD1's pre-filter to
  the rail, which puts DC volts and DC current off for seconds after power
  ([dm858-hy3131.md](../dm858-hy3131.md#the-pre-filter-at-rest)). The zeros are the same within 2 counts.
- **Its zero.** AD1's count with no current, the converters running, is the drop's zero: `power zero amps` takes it
  with SENSE on and Sense HI on the load's minus (`calibration::POWER_SENSE_ZERO`); without it DC volts' 1 V zero,
  within 0.1 mV of it on this meter.
- **Sense HI open.** With AD1 at its rail, or over 0.4 s a drop the current path cannot make at the amps of the same
  updates, Sense HI is not on the load's minus: the reading is OL with "Sense HI open" and what to do
  (`Status::SENSE_OPEN`), the amps still shown. The path drops at least 0.8 times its shunt, less 3 mV for the zeros,
  and at most 1.2 times the shunt and 0.5 Ohm, and 20 mV. A lead that lies at COM, with nothing to read, is so told
  from 0.4 A up on 1 A to 10 A, from 1.1 mA on 10 mA and 100 mA and from 11 uA below; with less current it leaves the
  drop in the volts, 25 mV at the most on this bench.
- **AC power** reads the volts at the jacks: AD1 cannot follow an AC drop.

With a 3 V supply through the DL3031A, the V lead on its plus and Sense HI on its minus, the drop against HI in DC
volts less the load's own reading, their difference with no current taken off:

| Current | Drop on Sense HI | Per ampere | HI less the load's own reading |
|---|---|---|---|
| 1 A | 56.3 mV | 56.3 mOhm | 58.3 mV |
| 2 A | 113.2 mV | 56.6 mOhm | 117.7 mV |
| 3 A | 170.4 mV | 56.8 mOhm | 177.6 mV |
| 5 A | 287.4 mV | 57.5 mOhm | 299.7 mV |

The load reads its volts behind its terminals, whose contacts add the 2.0 to 2.5 mOhm between the two.

### A start that reads wrong

Once in a while a start left the volts wrong until the next start. Five of 30 ranges set by hand between 10 mA and
100 mA did, in one stretch of four minutes of a stress test of starts (function switches, ranges by hand, AUTO,
autorange climbing). None of about 210 starts after it did: the same build, restarts of the app, hours in FREQ in
between. The amps read right every time.

- **On 10 mA** the volts sat at AD3's rail: a mean of 261 500 counts with nothing in the lower chain (106), 41.9 V
  shown as an overload. Each of two single bits gives exactly that: R25's `OPS<2>` (OP2's negative input on the OP2N
  pin, as the stock's 10 mA row has it), or R32 with OP2's input on PB0 in place of SENSE (`CD` for `8D`).
- **On 100 mA** (once) the volts read 3 times the input, falling to 1.5 times over seconds, the lower chain 13 to 34
  million against the zero's 3 000: OP2 ringing. No single register setting gives that, and the readings carried no
  flag but UNCAL: a wrong number on the screen.
- **Where it breaks.** Each fault's zero on AGND read as it should (835 to 849 counts); with `OPS<2>` set the zero
  reads -4 720. So the path was right up to the switch to the inputs and wrong right after it.
- **Not a latch.** OP2 driven to its rail (`OPS<2>` set by hand) and let go reads right at once, on both ranges; OP2
  switched off reads the zero. R20 and R24, the other registers that differ between the two ranges, do not touch the
  volts. So the fault is a set-up that stays wrong until the next start writes it again, as every next configure did.
- **The cause: R2D's last bit.** The chip now and then took a write's last bit as 0, with the bus's MOSI driven at
  20 mA ([SPI.md](SPI.md)). R2D's bit 0 is SS6, the switch of the 10 kOhm tap
  onto SENSE: written `0D`, held as `0C`, the tap is left floating. R2D `0C` set by hand gives both kinds - on 10 mA
  the volts at AD3's rail (the negative one there; floating, it goes either way), on 100 mA 1.3 to 1.6 times the volts,
  noisy and wandering - and the zero on AGND does not see it. In 77 starts once each write ending in a 1 was read
  back, two writes of R2D lost the bit and went again; none read wrong.

What the firmware does about it:

- **MOSI at 10 mA** in the device tree, and **every write ending in a 1 read back** by the SPI device and written
  again until the chip holds it - in every function, not only here ([SPI.md](SPI.md)).
- **The path read back.** The SPI device keeps the value it last wrote to each register. Right after the switch to
  the inputs the front end reads back the power path - R25, R26, 2Ah, 2Dh to 2Fh, R32 to R36, the bits the datasheet
  names (R34's bit 0, a 0 there, reads 1 while AD3 runs) - writes again any that reads otherwise, and says so in the
  log (`power: the switch to the inputs read R32 cd for 8d: written again`).
- **The first conversion checked.** At the first conversion, 9 updates after the switch (good starts are settled by
  the 8th), the watch looks at AD3's mean and the lower chain. A mean at the rail (261 000 counts either way), or - DC
  power - the lower chain over 100 times the zero's, and the start is made again: the row written whole, as a
  configure writes it, both converters started, a new zero. Once only: when the next start reads the same, it is the
  input's and is taken - an overload past 42 V, or a source whose volts ripple by more than about 90 mV RMS. AC
  power's volts move by nature: only the rail counts there. Each finding goes to the log, with R20 to R36 as they
  read then.
- **Tried** with a fault written behind the SPI device's record at the next switch to the inputs: `power fault RR VV`
  before the read-back, `power fault RR VV late` after it.

### Other set-ups, and why not

- **AD2 for the volts, AD3 for the amps**, as the diagram names them: the same measurement; with `SVXI` on the lower
  chain would give the amps' RMS instead of the volts'. The AC current row already has AD2 on the amps.
- **The AC volts stage for the volts** (SENSE, OP1, parts outside the chip, PB4): AC-coupled, so no DC; and it needs
  OP1, which the amps use.
- **AD1 for the DC volts beside the power**: started on one edge with the other two its offset is one level, and that is
  how it reads Sense HI in DC power ([The volts at the load](#the-volts-at-the-load), with what it does to AD2's zero).
  Taking the DC volts themselves from it was not tried.
- **Both enables in one SPI write** (R26 and R34 are not neighbours; a write runs through the registers from its
  first address): the oscillator stop does the same without depending on the bus's timing.
- **Another window.** `LPFBW` 111 (16384 samples): updates 9.4 a second, the blind band about 4 to 5.5 Hz. A larger
  `AD2OSR` slows the samples and narrows the bandwidth with it. Neither removes the blind band; it moves with the
  window.
- **The 100 kOhm tap with `SPHACAL` 0x38**: the phase is right to 5 kHz, the amplitude 1.2 % low at 1 kHz and 22 % at
  5 kHz; quieter (0.02-0.1 mV) - a choice for slow DC loads only.

## Still open

- 10 A past 5 A (the supply gave 5 A).
- The amps' zero from 1 A up once moved as the meter ran - 1.1 mA on 1 A over half an hour of currents to 5 A, 1 to
  3 mA on 3 A and 10 A - and is taken only when the user takes the zeros. Another night's bursts to 5 A, and the
  processor 20 degrees warmer, left it within 0.4 mA on 1 A and 2 mA on 3 A: a warm-up from cold is not measured.
  OP1's own offset is 550 of the 2200 counts on 1 A and 54 of 3 A's 167 (its inputs swapped, R33 `E0`); its chopper
  (`60`) takes that part out, and whether that part is the one that moves is not known.
- AC power's volts at the load: a procedure that measures the current path's resistance - the leads, the meter's own -
  so AC power can take the current squared times it off (SENSE is DC power's; AD1 cannot follow an AC drop).
- Volts past 40 V: the 100 V and 1000 V taps with real voltages, their phase.
- A reactive load (above).
- The scales against AD1 without the user (the fast converters stopped, AD1 on the same relay state), and the zero
  followed while a load runs (windows on AGND): the firmware takes the AGND zero at each start only.
- Why AD3 rises after its start; a range change that leaves AD3 running would save the 2 s start.
- The flag: 11 Hz showed far less in the band on the chip than in the model (+1.8 % unflagged), and content within
  0.3 Hz of 9.4 Hz is not seen.
- Whether a chopper on OP1 (1 or 2 kHz) belongs in the amps path: its ripple averages out of the means and the
  product, not out of the amps' sum of squares.
- Why the lost bits came more often at times: five starts in 30 read wrong in one stretch, none in the 210 after it
  ([A start that reads wrong](#a-start-that-reads-wrong), [SPI.md](SPI.md)).

## How it was measured

On one DM858 in the RAM test image, over the app's command FIFO: `rawcfg`, `reg` and `patch` for registers (a patch
holds over the row writes of the app), `readad` for the block R00-R0F; several commands in one write for one window.
A Rigol DG922 Pro as the source (DC, sines, squares, ramps; its output's 50 Ohm in series), a 470 Ohm resistor from
the V jack's node to the current jack, the 100 mA range unless said. The truth always came from the meter's own
calibrated readings on their own rows (DC volts, DC current, AC volts), never from the generator's settings: its
offset in sine mode is about 1 % off its DC level.

## The wiring

```
supply + ---+--- load --- current jack
            +------------ V jack

supply - ---------------- COM jack
```

The current goes through the load into the current jack and out at COM. The volts are read from the V jack to COM,
so they include the drop of the current lead and the meter's own current path. With SENSE (DC power) the V jack and
Sense HI go on the load's own terminals and read the load's volts ([The volts at the load](#the-volts-at-the-load)):

```
supply + ------- load + ==== load ==== load - ------- current jack
                   |                     |
                 V jack               Sense HI

supply - --------------------------------------------- COM jack
```

Low voltage from an isolated supply only: 40 V at most, never mains.
