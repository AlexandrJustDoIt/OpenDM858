# opendm858-dmmd: DM858 daemon prototype

One process owns the meter and the front end. It serves SCPI on TCP and takes panel-style keys from stdin. Today it runs
only against the simulated front end; there is no hardware path yet.

```sh
cargo run -- --input 1.234567
printf '*IDN?\n:FUNC ACV\n:READ?\n' | nc 127.0.0.1 5025
```

Options: `--scpi ADDR` (default `127.0.0.1:5025`, `off` disables), `--set rigol|agilent|fluke`, `--input VALUE`,
`--function NAME`, `--range N|auto`, `--rate S|M|F`, `--interval MS`, `--quiet`, `--no-panel`.

Panel keys on stdin (one per line):

```
dcv acv dci aci 2wr 4wr cap cont diode period freq sensor
range <n|auto>   auto   rate <S|M|F>   digits <n>
run hold single  rel reloff  calc <NONE|REL|DB|DBM|MIN|MAX|AVERAGE|TOTAL>
input <value>    display    help    quit
```

`--device` and `--panel` are refused on purpose: the HY3131 register map and the real `/dev/ttyS3` transport are not
implemented. A hardware build has to provide an `opendm858_hal::dm858::frontend::FrontEnd` implementation and the serial
transport; see `../docs/dm858.md`.

```
cargo test     # SCPI execution, ranges, error queue, hold, panel commands
```
