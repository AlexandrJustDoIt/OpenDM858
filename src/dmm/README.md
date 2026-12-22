# opendm858-dmm: measurement domain of the DM858

Platform-independent Rust library. No hardware, no I/O, no dependencies besides `opendm858-hal` (for the wire enums, range
tables and the `FrontEnd` trait).

| module | content |
|---|---|
| `settings` | `Function`, `Range`, `Rate`, `Settings`; the numeric values are the stock app's |
| `reading` | `Reading`, SI-prefix display, SCPI number formatting |
| `engine` | `Meter`: autorange, REL, dB, dBm, min/max/average/total, hold/single, sample blocks |
| `scpi` | SCPI: the Keysight Truevolt and HP 34401A languages, the IEEE 488.2 status model and the executor that runs them on a meter (`docs/scpi.md`) |

The meter app (`../meter/`) drives the core and runs SCPI on it; the tests drive both against the simulator. That keeps
the whole measurement path testable on a PC, including autorange, every calculation and every SCPI command.

```
cargo test     # engine, ranges, formatting, SCPI parsing, all against the simulator
```

Open points, on purpose:

- `PF` is rejected: the app has the calculation, but its definition for this meter is not in the smali.
- `dBm` uses 50 Ω until the meter's reference-resistance menu is checked (`engine::DBM_REFERENCE_OHM`).
- Only voltage, current and resistance have range tables; the other functions report “unknown” instead of guessing.
