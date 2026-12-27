# opendm858-dmm: measurement domain of the DM858

Platform-independent Rust library. No hardware, no I/O, and one dependency, `opendm858-hal`: for the wire enums, the
range tables and the front end's trait (`dm858::frontend::Converter`).

| module | content |
|---|---|
| `settings` | `Function`, `Range`, `Rate`, `Settings`; the numeric values are the stock app's |
| `core` | the measurement core: the acquisition that owns the front end, autorange, the averaging window and the filter, the calculations, the statistics, the limit test, the sensors, energy, the trigger, the memory of readings ([docs/dm858-measurement.md](../../../docs/dm858-measurement.md)) |
| `reading` | the main read-out's `Reading`, SI-prefix display, SCPI number formatting |
| `accuracy` | the data sheet's specification for a reading, with what the firmware adds ([docs/accuracy.md](../../../docs/accuracy.md)) |
| `warmup` | whether the meter has warmed up, from the front end's own temperature |
| `scpi` | SCPI: the Keysight Truevolt and HP 34401A languages, the IEEE 488.2 status model and the executor that runs them on a meter ([docs/scpi.md](../../../docs/scpi.md)) |

The meter app (`../meter/`) drives the core and runs SCPI on it; the tests drive both against the simulator. That keeps
the whole measurement path testable on a PC, including autorange, every calculation and every SCPI command.

```
cargo test     # the core, the ranges, the formatting and SCPI, all against the simulator
```
