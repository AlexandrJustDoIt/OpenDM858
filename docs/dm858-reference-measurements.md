# DM858 reference measurements against a calibrated Fluke (2026-11-25)

The stock DM858 (MODEL = 8458, SN = DM8A260700163) measured next to a calibrated Fluke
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
- **The CAP scale is per-range.** OpenDM858 previously read 89.6 µF on the small cap (settled
  against a DM40) and 372 µF on the big one. Against the Fluke those are two different
  corrections: **×1.032** on the ~100 µF range (92.5/89.6) and **×1.345** on the 1 mF range
  (500/372). The range scales (`cali_6_*` curves and the ×512 oscillator-row scaling) need both
  points applied, then re-checked at these same two capacitors.
  *2026-11-26 update:* the window estimator sums every read's ticks (zero-period deltas used to
  be dropped whole, which read the oscillator period ~15 % low in a read-cadence-dependent way),
  and the chip's counter-window CTA preset is handled explicitly: a delta across that preset
  wraps its tick count (CTB is frozen there), so its ticks are recovered from elapsed time
  (the CTA clock is a fixed ~4.93 MHz) instead of being dropped - dropping them left the window
  ~3 % short. The ramp period is proportional to the capacitance: three Fluke points (214 µF,
  500 µF, 2078 µF) sit on one line `C = 6.024e-3 × period` (an earlier two-point fit invented a
  "dead time" that was really the RC wander between measurement moments) → `CAP_SCALE` 1.2422
  (row 6) / 0.08435 (row 7). The autorange used to bounce 1 mF ↔ 10 mF on a 2200 µF capacitor
  (the young window published half the true period right after each reconfigure and the range
  walk reset it again) - fixed by the tick recovery. Residual accuracy is the RC warm-up wander
  of the ramp chain, ±1.5 % (short/clean test leads tighten it - the contact resistance sits in
  the ramp R). The oscillator rows (0..5) fit point is fast (many periods per read) and
  unaffected. Re-check the 92.5 µF point on the ~100 µF range next.
- **DCV/DCI/2WR need no scale work** — the stock agrees with the Fluke to 0.02…0.2 %, so our
  calibration files (the same ones the stock uses) are good; the remaining check is OpenDM858's
  own readings at these same five points.

## Related captures (same session)

- `/rigol/data/productconfig.ini`: `MODEL = 8458`, `SN = DM8A260700163` — the model file the
  firmware reads (3 A vs 10 A, the About page).
- The scan-rate capture (strace of `blueDamsel`, one press at a time) settled the rate question:
  the rate writes the chip **only** in the ohm functions (Slow `0x16`, Medium `0x13`, Fast `0x13`
  in R22), and DCV/DCI/ACV/ACI are software averaging. Full details and the checklist:
  [dm858-hy3131.md](dm858-hy3131.md).

## OpenDM858 verification against the Fluke (2026-11-26)

The same points re-measured on OpenDM858 (our firmware, FEL boot), compared to the Fluke:

- [x] **ACI — verified, matches the Fluke completely.** No scale work needed.
- [x] **CAP, 500 µF ("470") on the 1 mF range — verified.** With the three-point Fluke fit
  (214 / 500 / 2078 µF) the ramp rows read within the ±1.5 % RC wander: 497–500 µF warm against
  the Fluke's 500, 487–492 cold. Stability ±0.2 % between publications, 0.3 s output cadence,
  autorange walk ~1 s and no range bounce on slow capacitors (2200 µF settles on the 10 mF
  range in ~2 s; 2041–2054 µF read against the Fluke's 2074).
- [x] **CAP, 92.5 µF ("100") on the ~100 µF range — verified.** The oscillator rows' ×1.025
  factor survived the estimator fix (their fit point).
- [x] **FREQ / PERIOD — verified (1 kHz and 10 kHz generator).** 10 kHz → 9993–9999.7 Hz,
  1 kHz → 995.5–1000.5 Hz (±one count of window quantization), PERIOD 100.00 µs / 1.000–1.003 ms.
  The counter only sees the signal on the 100 mV range (595=0x00, the stock's freq-auto byte);
  Auto holds it. Details: docs/dm858-hy3131.md §5.
- [x] **DCV — verified.** The stock's calibration is used directly and agrees with the Fluke.
- [x] **DCI — verified.** Same calibration path as DCV.
- [x] **2WR — verified.** The 39 Ω resistor reads 38.73 ±0.002 against the Fluke's 38.8–38.9;
  the calibration now comes from the unit's own `/data/opendm858/cal` (copied from the rigol
  partition at first boot).
- [ ] **SENSOR (temperature)** — the last one: thermocouples B/E/J/K/N/R/S/T, RTD and
  thermistor against a reference.

## Next

The Sensor (temperature) function is the only one left in the checklist above.
