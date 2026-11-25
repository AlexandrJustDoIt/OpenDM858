# opendm858-dmm: measurement domain of the DM858

Platform-independent Rust library. No hardware, no I/O, no dependencies besides `opendm858-hal` (for the wire enums, range
tables and the `FrontEnd` trait).

| module | content |
|---|---|
| `settings` | `Function`, `Range`, `Rate`, `Settings`; the numeric values are the stock app's |
| `reading` | `Reading`, SI-prefix display, SCPI number formatting |
| `engine` | `Meter`: autorange, REL, dB, dBm, min/max/average/total, hold/single, sample blocks |
| `scpi` | parser for the Rigol, Agilent 34401A and Fluke 45 command sets; no meter access |

The engine is driven by the daemon (`../dmmd/`): `Meter::measure(&mut front_end)` takes one reading. That keeps the
whole measurement path testable on a PC, including autorange and every calculation.

```
cargo test     # engine, ranges, formatting, SCPI parsing, all against the simulator
```

Open points, on purpose:

- `PF` is rejected: the app has the calculation, but its definition for this meter is not in the smali.
- `dBm` uses 50 Ω until the meter's reference-resistance menu is checked (`engine::DBM_REFERENCE_OHM`).
- The SCPI subset is based on the three standard languages; the DM858's exact command table still has to be checked
  against its programming manual.
- Only voltage, current and resistance have range tables; the other functions report “unknown” instead of guessing.
