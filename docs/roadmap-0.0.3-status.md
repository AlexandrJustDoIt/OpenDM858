# 0.0.3 roadmap status (work-in-progress)

This file tracks what was implemented for the 0.0.3 roadmap items and what still needs to be verified on real hardware. **No 0.0.3 release was cut** (release only on explicit command).

Branch/commits (main): `7879934` (duty/pulse width), `ba28da8` (AD1CHOP toggle), `bb5864b` (LIMIT pass/fail), plus the SETTLED/internal-temp commit that accompanies this doc.

## Done

### 1. #5 Duty cycle + pulse width (freq/period counter) — `7879934`
- `hal/src/dm858/stock_hw.rs`: the reciprocal counter already computed duty as `ctc/cta` but only logged it. `CTC` is now accumulated over the same publish window as `CTB/CTA` and duty is published as `duty % = ctc_sum / n_sum * 100`.
- `hal/src/dm858/frontend.rs`, `dmm/src/reading.rs`, `dmm/src/engine.rs`: added `duty_pct: Option<f64>` to raw/engine readings and plumbed it through.
- `meter/src/screen.rs`: on FREQ/PERIOD the screen shows `Duty %`, `Width` (pulse width = period * duty/100) and the reciprocal (Period/Freq) below the main value.
- No register/board changes; reuses existing CTA/CTB/CTC counter path.

### 2. #3 AD1CHOP toggle — `ba28da8`
- `dmm/src/settings.rs`: new `chop: bool` setting (default `true`, stock behavior), persisted in state.
- `hal/src/dm858/frontend.rs` + `dmm/src/engine.rs`: `chop` carried in front-end config; changing it forces reconfigure (`set_chop` clears stats/config).
- `hal/src/dm858/stock_hw.rs`: when `chop == false`, for DCV/DCI/2WR/4WR the AD1CHOP bits (R22 bits 4:3, mask `0x18`) are cleared on configure. Trade-off: less offset stepping, more drift/noise. Other functions unchanged.
- `meter`: **System -> AD1 Chop On/Off** toggle (toast + saved).

### 3. #8 LIMIT pass/fail — `bb5864b`
- `meter/src/app.rs`: limit mode (on/off, `limit_lo`/`limit_hi`, PASS/FAIL verdict). Compares `reading.value` (after current calculation) against bounds; OL/NaN => no verdict. Bounds/state persisted (`limit_on/limit_lo/limit_hi`).
- Beeper on FAIL reuses the continuity GPIO path (`/dev/ord_gpio_ctl` SWITCH/STATE_SET), guarded so it does not fight continuity/diode beeping (no FAIL beep while continuity/diode owns the beeper; limit re-asserts after continuity releases).
- `meter/src/screen.rs`: **Menu -> Limit** page (On/Off, Low/High via keyboard, live PASS/FAIL). Main reading is colored green (PASS) / red (FAIL) when limit is active.
- `meter/src/keyboard.rs`: numeric keypad accepts `-` (negative bounds) and has LimitLo/LimitHi targets.

### 4. #1 SETTLED / internal-temp indicator (partial) — this commit
- `hal/src/dm858/frontend.rs`, `dmm/src/reading.rs`, `dmm/src/engine.rs`, `hal/src/dm858/stock_hw.rs`: plumb `internal_temp_c: Option<f64>` (CJ/die temperature). Populated from the Sensor (thermocouple) path which already reads the two internal CJ codes (`cj`); other modes currently report `None`.
- `meter/src/app.rs`: track a stability window over recent readings; show `settled` when the reading stays within a small band (~0.02% of value, min floor) over a ~20 s window with enough samples. Resets on function/range change, OL, or non-finite reading. Keeps a small history of internal temp samples.
- `meter/src/screen.rs`: top bar shows `SETTLED` (green) / `WARMING` (dim/amber) and, when known, the internal temperature (`… xx.xC`).

## Needs verification on real hardware (do not forget)

### #5 Duty / pulse width
- [ ] Feed a known square wave (e.g. 1 kHz, 25% / 50% / 75% duty, several amplitudes within range) and confirm: frequency, period, duty %, and pulse width all match the source/bench counter.
- [ ] Confirm FREQ and PERIOD modes both display correctly and the reciprocal value is right.
- [ ] Check behavior at very low/high frequencies and with no signal (should show no duty/width, no stale value).
- [ ] Confirm no regression to autorange / the existing freq/period reading.

### #3 AD1CHOP
- [ ] On a stable DCV/DCI/resistance source, compare chop ON vs OFF: confirm OFF reduces offset stepping but increases drift/noise as expected (trade-off, not a free win).
- [ ] Confirm toggling reconfigures cleanly (no stuck reading, no wrong range) and the setting persists across reboot.
- [ ] Confirm ACV/continuity/diode/cap/freq/sensor are unaffected (chop only applied to DCV/DCI/2WR/4WR).

### #8 LIMIT
- [ ] Verify PASS (green) / FAIL (red) coloring on a real reading that crosses the bounds.
- [ ] Verify FAIL beeps; PASS/idle silent. Confirm no conflict with continuity/diode beeper (continuity has priority; limit resumes after).
- [ ] Verify OL/non-finite reading gives no verdict (not a false PASS).
- [ ] Verify negative bounds entry works, bounds persist across reboot, and limit compares the displayed (post-calc) value as intended.

### #1 SETTLED / internal temp
- [ ] Confirm the SETTLED indicator flips to SETTLED on a stable DC input after the warm/stable window, and drops back on range/function change or an unstable/open input.
- [ ] Confirm internal temperature is shown during Sensor (thermocouple) measurements and the value is plausible (CJ temperature). Note: internal temp is currently only sampled in the Sensor path (where CJ codes are read); other modes show stability only, no temp.
- [ ] Decide/tune the stability threshold/window (currently ~0.02% over 20 s, min 6 samples) against real noise so it is useful, not flickery.
- [ ] Issue #1 also asked for "watch internal temp plateau" and "tempco logging/correction" — **not implemented**. Current indicator is reading-stability based; temp-plateau detection and tempco logging/correction remain open.

## Not done / open (from the 0.0.3 plan / issues)
- 0.0.3 item 4 / #1 full scope: temp-plateau detection, tempco logging/correction.
- The rest of the roadmap (#2 AC path true-RMS extras, #4 input impedance, #6 burst digitizer, #7 Allan deviation/statistics, #9 audible tracking) — not started.
- Earlier open verification: 1000 uF / 4700 uF capacitance not rechecked on current firmware (2200 uF was verified OK ~2.13 mF; older report said 1000/4700 problematic).
- SENSOR/continuity calibration is per-unit and provisional (constants temporary) — calibration function still to be implemented (do not hardcode).

## Notes
- Version in `meter/Cargo.toml` is still 0.0.2; bump to 0.0.3 when cutting the release.
- Build verified: `cargo test` (dmm+meter) and `cargo build --release --target armv7-unknown-linux-musleabihf` pass locally. Real-hardware verification is still required for every item above.
