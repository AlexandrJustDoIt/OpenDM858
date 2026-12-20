# The HY3131's SPI bus

**The HY3131 now and then took a register write's last bit as 0. On the DM858 that came from the bus's MOSI line,
driven at the R40's default 20 mA: at 10 mA the loss is gone to within one write in 40 000. The device tree drives
MOSI at 10 mA, and the firmware reads back every write that ends in a 1 and writes it again until the chip holds
it.** The figures are from 2026-12-19, a DM858 booted from RAM over FEL, mainline Linux 6.12.

HYCON's note on the HY313x's SPI ([APN-HY3131001](../datasheet/HYCON_HY313x_SPI_Application_Note_APN-HY3131001_EN.pdf),
2017) gives the cause: MOSI may change while SCK is low, except after the last bit of each byte - the chip takes that
bit on SCK's falling edge, and MOSI must hold for 100 ns past it. In mode 0 a master moves MOSI on that very edge;
HYCON's cure is software SPI that keeps the hold.

## The bus

| | |
|---|---|
| Controller | SPI3, `spi@1c1f000` (`sun6i-spi`): the stock's `/dev/spidev3.0`, ours `/dev/spidev0.0` |
| Pins | CS0 PA5, clock PA6, MOSI PA7, MISO PA8; no pulls |
| Mode | 0, MSB first, 8-bit words: the chip answers nothing in modes 1 to 3 |
| Clock | 1 MHz: the 24 MHz oscillator divided by 24 |
| Chip select | set by the driver around each transfer |

- A read is `[(reg << 1) | 1, 0xff, 0xff, ...]`; its data comes a bit late, `out[i] = (rx[i+1] << 1) | (rx[i+2] >> 7)`,
  as the stock reads it ([dm858-hy3131.md](../dm858-hy3131.md)).
- A write is `[reg << 1, value]`; a longer write runs through the registers from its first address.

## A write's last bit

A test program, with the app stopped, wrote R36 (`SPHACAL`, power's phase trim) with values cycling through
`01 03 05 55 ff 81 07 a5 00 02 aa fe`, and read it three times after each write:

| Set-up | Writes that held a wrong value |
|---|---|
| 1 MHz, the pins at their 20 mA | 25 to 28 in 20 000; 57 and 76 in 40 000 |
| 250 kHz | 43 in 20 000 |
| chip select held 2 us, 50 us, 0.5 ms, 2 ms after the last bit | 31 in 20 000, 15 in 10 000, 4 in 5 000, 7 in 2 000 |
| a 0 written after it, into R37 (the datasheet's test register: "write 0 only") | 46 and 36 in 20 000 |
| the four pins at 40 mA | 31 in 20 000 |
| the four pins at 10 mA | 1 in 20 000; 3 and 5 in 40 000 |
| the clock alone at 10 mA | 158 in 40 000 |
| MOSI alone at 10 mA | 3 in 40 000 |
| MOSI at 10 mA, the clock at 20, 30, 40 mA | 0, 1, 1 in 40 000 |
| the device tree's MOSI at 10 mA, booted | 0 in 120 000 |

- Every wrong value was the one written with its bit 0 cleared: a 1 held as 0, never the other way. The three reads
  agreed, so the write went wrong, not a read.
- Not the end of the transfer (a byte after it does not help), not the bus's speed, not chip select's timing.
- MOSI's drive strength decides it, and the clock's works the other way, as HYCON's note explains: the chip takes a
  byte's last bit on the clock's falling edge, where mode 0 moves MOSI on to the next bit (or to its idle 0), and
  needs MOSI held 100 ns past it. A fast MOSI edge breaks the hold now and then; a slow clock edge moves the chip's
  sampling later and breaks it more often.
- In the app before the fix, at 20 mA, R22, R27, R28 and R2D lost their bit six times in 91 configures - and at times
  far more often: five power starts in 30 read wrong in one stretch.

## What the firmware does

- **The device tree** drives MOSI (PA7) at 10 mA, `drive-strength = <10>`; the clock and MISO stay at 20 mA.
- **`SpiDev::write` reads back** a write ending in a 1 to a register whose bit 0 is a setting - INTE, R21 to R33,
  R36; elsewhere bit 0 is a status, a counter's, a 0 or a test mode - and writes it again until the chip holds it,
  three tries at most. The log says which, at most once a minute
  (`spi: writes that lost their last bit, written again: R2D 2`).
- **Power's start** reads its path back after the switch to the inputs and checks its first conversion
  ([DCPower.md](DCPower.md#a-start-that-reads-wrong)).

## What it may have touched

Every function's row writes 5 to 9 bits that a lost last bit clears: about one configure in 30 to 100 left a register
wrong until the next configure. The bits, by the datasheet's map:

| Register | Its bit 0 | Set in (all or some ranges; FREQ for both counters) |
|---|---|---|
| R21 | `SCMPRL<0>`: the comparator's low threshold | ACV, ACI, FREQ, CAP, ohms, CONT, DIODE, power |
| R22 | `AD1OSR<0>`: AD1's oversampling | DCI, ACI, ohms, power; ACV's and FREQ's range 0 |
| R23 | `AD1INBUF`: AD1's input buffer | ACV, ACI, FREQ, CAP, ohms, CONT, DIODE, power |
| R24 | `SAD1FN<0>`: AD1's filter input | DCV, DCI, ohms, CONT, DIODE, SENSOR; CAP's ranges 6 and 7 |
| R25 | `OPS<1>`: OP1's gain of 10 (100 mV, 10 mA) | DCV, DCI, ACI, CAP, SENSOR, power; ACV's and FREQ's range 3 |
| R27 | `SAD2RL<0>`: AD2's and AD3's reference | every function |
| R28 | `SAD1RL<0>`: AD1's reference, the DC functions' scale | every function but CONT and ohms' ranges 0 to 4 |
| R2D | `SS6`: the divider's 10 kOhm tap onto SENSE | DCV 100 V, power; ACV's and FREQ's range 2 |
| R2F | `SMODE<0>`: the divider's mode | DCV 100 mV and 1 V, SENSOR; ACV's and FREQ's range 0 |
| R31 | `SFUVR<0>` | most rows |
| R32 | `SOP1P<0>`: OP1's input | DCV, DCI, ACI, ohms, CAP, CONT, DIODE, power |

The die probe of the warm-up writes R28 with it set and puts the row's R25 and R28 back after each probe, every 15 s
while the meter warms: a lost bit there left DC volts' scale wrong until the next configure.

**Checked with readings.** Two builds, with the read-back and without, each through 2 400 configures over SCPI on the
generator's signals - DC volts 10/100 V, 1/10 V and 0.1/1 V, DC and AC current 10/100 mA, AC volts 10/100 V, FREQ and
PERIOD, DC and AC volts in turn - with three readings after each: in neither did a reading stand apart from the same
configure's others, the first configure of each case aside (its history differs). Bits were lost rarely that evening -
the build with the read-back caught three in its run (R23, R2F, R31) - so the comparison shows that the read-back
costs nothing, not how often a reading went wrong before: that rate swings, from five power starts in 30 one afternoon
to no reading in 2 400 configures that evening.

### Earlier findings to check again

Each was found while bits were being lost, and the bits it rests on were among them. None is taken back yet; each needs
its own test with the fix in place:

- **The counter starts only when R25 is written between ENCTR's edges** - "write-timing races started it at random
  before" ([dm858-hy3131.md](../dm858-hy3131.md), `cap_ctr_restart`). R25's bit 0 is set in CAP's rows and the
  counters' range 3, and it goes out at every window restart: a lost bit is a counter that does not start.
- **CAP:** the frozen counter restarted after 0.5 s, and windows of 95, 97 and 96 uF on one capacitor, now blended;
  CAP's rows carry R21, R23, R25 and R28 with the bit set. Needs a capacitor on the jacks.
- **"Two quick autorange steps at one OSR read 0.77 V for 1 V"**, which made AD1 restart for a row at the R22 it
  already runs ([dm858-hy3131.md](../dm858-hy3131.md), `apply`): R28 (AD1's reference) or R24 fits that error.
- **"AD1's readings after the run were not usable (0.48 V for 4.51 V)"** ([DCPower.md](DCPower.md)).
- **"The first reading after a probe read 20 uV high on 0.5 V"**, which made the core wait 100 to 200 ms after each
  probe (`end_die_probe`): the probe writes R28 and puts R25 and R28 back.
- **Settling:** DC volts' 400 ms and the Settling flag, AC volts' settling, the first reading after a range set by
  hand - measured over many changes, but one wrong configure among them could have stretched a time.
- **The noise of every range**, one configure each.
- **The UI's guards against impossible numbers** - ohms clamped at zero, the trend's buffer before an overload -
  against spikes on autorange's steps.
- **Power on 3 A and 10 A**: "OP1 reads the mA jack at its rail"; R25 is `d3`/`d1` on those rows.

Seen the same every time, so not lost bits: the thermocouple's cold junction 24 C high, continuity 5 % off two-wire
ohms, AD3's rise after a start at input gain 2, the counters counting on the 100 mV range only.

## Still open

- Why the rate of lost bits swings: five power starts in 30 in one stretch, then none for hours.
- Whether the stock firmware loses them too: its pins' drive is not known (its device tree was not read).
- Writes that keep HYCON's 100 ns hold (MOSI held past each byte's last falling edge, a bit-banged write) against the
  10 mA drive and the read-back.
