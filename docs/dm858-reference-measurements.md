# DM858 reference measurements against a calibrated Fluke (2026-11-25)

The stock DM858 (MODEL = 8458, SN = DMXXXXXXXXXX) measured next to a calibrated Fluke
multimeter — the readings below are the reference the OpenDM858 scales are tuned against. The
source was a lab supply (the readings compare against the Fluke, not against the supply's own
display); the capacitors are ordinary electrolytics, and their Fluke values show how far the
printed values are.

## Readings

| Point | Setting | Fluke (reference) | Stock DM858 | Stock − Fluke |
|---|---|---|---|---|
| DCV | supply 3.000 V | 3.001 V | 3.0015…3.0018 V | +0.5…+0.8 mV (~0.02 %) |
| DCI | supply 0.500 A | 0.495…0.496 A | 0.49498…0.49500 A | within both meters' noise |
| 2WR | resistor | 38.8…38.9 Ω | 38.750 Ω | −0.05…−0.15 Ω (~0.2 %) |
| CAP | "100 µF" | **92.5 µF** | 92.1 µF | −0.4 % |
| CAP | "470 µF" | **500 µF** | 505 µF | +1 % |

The stock is inside its accuracy everywhere: DCV 0.05 %, DCI 0.5 %, 2WR 0.1 %+counts, CAP 2 %.

## What it means for OpenDM858

- **The capacitors lie, the meters do not.** The "470 µF" electrolytic measures **500 µF** on the
  Fluke (the usual +20 % tolerance), the "100 µF" one 92.5 µF. Every earlier comparison against
  printed values was therefore off by the capacitor, not by the meter.
- **No CAP scale is fitted to a handheld.** OpenDM858 measures capacitance as the stock does - the same rows, gate
  and arithmetic ([dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured)) - so the factory's `cali_6_*` points
  apply as they are; a handheld meter is no calibration reference for them.
- **DCV/DCI/2WR need no scale work** — the stock agrees with the Fluke to 0.02…0.2 %, so our
  calibration files (the same ones the stock uses) are good. OpenDM858's own readings at these points are
  [below](#opendm858-verification-against-the-fluke-2026-11-26).

## Related captures (same session)

- `/rigol/data/productconfig.ini`: `MODEL = 8458`, `SN = DMXXXXXXXXXX` — the model file the
  firmware reads (3 A vs 10 A, the About page).
- The scan-rate capture (strace of `blueDamsel`, one press at a time) settled the rate question:
  the rate writes the chip **only** in the ohm functions (Slow `0x16`, Medium `0x13`, Fast `0x13`
  in R22), and DCV/DCI/ACV/ACI are software averaging. Full details and the checklist:
  [dm858-hy3131.md](dm858-hy3131.md).

## OpenDM858 verification against the Fluke (2026-11-26)

The same points re-measured on OpenDM858 (our firmware, FEL boot), compared to the Fluke:

- [x] **ACI — verified, matches the Fluke completely.** No scale work needed.
- [x] **CAP against a Keysight (2026-12-20).** A "22 uF" electrolytic the Keysight reads at 20.59 uF reads
  21.55 uF on the 100 uF range (the oscillator's count, the factory's points) and 24.1 uF on the 1 mF range (the
  charge ramp's) - 4.7 % and 17 % over, the 1 mF one within that range's 0.5 % of range. Electrolytics read apart by
  method (the oscillator's 21 Hz, the ramp's 200 ms charge, dielectric absorption, leakage); a film capacitor on each
  range is the check of the calibration still to make. The sense leads on or off change nothing.
- [x] **FREQ / PERIOD with a function generator (2026-12-26).** On AUTO, 154 signals one after the other: sines, logic,
  PWM and pulses of either sign, from 3 Hz to 1 MHz and from 50 mV to 20 V peak to peak. All but one read right, half of
  them within 1.2 s, the slowest after 5.1 s. From 1 kHz up they settle within 0.006 %, slower ones within 0.1 %; 50 Hz
  for a minute stays within 1 mHz.
  - The one not read: pulses of 2 us and 75 mV right after 20 V, which hold the pin off 0 V for some seconds.
  - With a tenth of 11 kHz on it, 50 Hz of 2.4 V read 50.08 Hz once before it settled.
  - The limits of the 100 V and 750 V ranges are not tried with a signal.
  - Details: [dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured).
- [x] **ACV with a function generator (2026-12-26).** Its "1 V" is 0.9885 V, by DC volts on a 0.1 Hz sine. AC volts read
  it, on AUTO:

  | 20 Hz | 25 Hz | 30 Hz | 40 Hz | 45 Hz | 57 Hz | 60 Hz | 100 Hz | 400 Hz | 1 kHz | 5 kHz | 8 kHz |
  |---|---|---|---|---|---|---|---|---|---|---|---|
  | 0.9884 | 0.9884 | 0.9891 | 0.9896 | 0.9896 | 0.9905 | 0.9909 | 0.9923 | 0.9941 | 0.9939 | 0.9871 | 0.9839 |

  - Single readings on the 1 V range lie within 0.11 % of their mean at Fast and Medium (45 to 60 Hz), 0.012 % at Slow.
  - 10 mV to 7 V, squares, triangles, pulses of a 10 % duty cycle, and steps between levels read right within 1.3 s,
    most of them within 0.5 s; a step from 0.05 to 7 V within 1.6 s.
  - With DC under it (0.1 V on 5 V and 9 V, 1 V on 5 V and -5 V) the first reading comes 0.9 to 2.9 s after connecting,
    on the 10 V range and within its tolerance.
  - 100 V and 750 V are not tried with a signal.
  - Details: [dm858-hy3131.md](dm858-hy3131.md#the-filters-of-the-rms-converter).
- [x] **DCV — verified.** The stock's calibration is used directly and agrees with the Fluke.
- [x] **DCI — verified.** Same calibration path as DCV.
- [x] **2WR — verified.** The 39 Ω resistor reads 38.73 ±0.002 against the Fluke's 38.8–38.9;
  the calibration now comes from the unit's own `/data/opendm858/cal` (copied from the rigol
  partition at first boot).
- [ ] **SENSOR (temperature)** — thermocouples B/E/J/K/N/R/S/T, RTD and
  thermistor against a reference.
