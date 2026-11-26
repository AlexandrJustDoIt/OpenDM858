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
  *2026-11-26 update:* the window estimator now sums every read's ticks (zero-period deltas used
  to be dropped whole, which read the oscillator period ~15 % low in a read-cadence-dependent
  way), and the ramp rows were calibrated against the Fluke with a two-point fit (214 µF and
  500 µF, minutes apart in one boot): the ramp oscillator runs short by a fixed **1029 ticks**
  of dead time and 169.7 period ticks per µF → `1.2148` (row 6) / `0.0825` (row 7). Both
  capacitors then land on their Fluke values; cold vs warm wander is ±1.3 % (RC tempco — the
  period creeps +1 % over half an hour of warm-up) and the electrolytics wander on their own.
  The oscillator rows (0..5) fit point is fast (many periods per read) and unaffected. Re-check
  the 92.5 µF point on the ~100 µF range next.
  *Also fixed:* the chip presets CTA at the counter-window end while CTB is frozen — a delta
  across that preset wrapped to ~1 M ticks with zero periods and poisoned young windows into
  reading 3 mF (the autorange walked 6→7→6 on it). Deltas are now checked against physics
  (a read cannot span more ticks than its periods plus one in flight).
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
- [x] **CAP, 500 µF ("470") on the 1 mF range — verified.** With the two-point Fluke fit
  (214 µF / 500 µF points) it reads 497–500 µF warm against the Fluke's 500 and 487–492 cold
  (RC warm-up wander ±1.3 %), stability ±0.2 % between publications, 0.3 s output cadence,
  autorange walk ~1 s. The window estimator was fixed to sum every read's ticks (zero-period
  deltas used to be dropped whole) and deltas across the chip's counter-window preset are now
  dropped as unphysical.
- [ ] CAP, 92.5 µF ("100") on the ~100 µF range — re-check the oscillator rows' ×1.025 factor
  after the estimator fix (their fit point, 2026-11-26).
- [ ] DCV
- [ ] DCI
- [ ] 2WR

## Next

Finish the checklist above: the 92.5 µF capacitor on the ~100 µF range, then DCV/DCI/2WR
against the Fluke (accuracy).
