# DM858: observed pairs (595, HY3131 config) and order (stock, strace 2026-11-20)

> **Status: observations/correlations for preparation, NOT an actuation instruction.**
> The data was extracted by passive strace of the stock `blueDamsel` (fd 8 = `/dev/sn74ahc_ctl`, fd 7 =
> `/dev/spidev3.0`) and correlated with `FM_UpdateConfig`. It does **not** confirm the electrical meaning of bits Q0-Q7,
> does **not** define a safe byte/state/transition, and is **not** permission to write/latch the 595. The 595 latch is
> unreadable; its current state in any session is unknown. Actuating the 595 is allowed only after hardware confirmation
> of the Q -> function/load mapping and of a safe target state/transition, in sync with a compatible HY3131 config.
> **All ranges are unlocked:** the DM858E is hardware-identical to the DM858, its "3 A" limit was software-only in stock
> (exact list of ranges: `DM858 Series Data Sheet.pdf`). External inputs may be left unconnected. *The 595 map has been
> recovered and works on the instrument (DCV, ACV, DIODE, CONT, 2WR verified): see [dm858-595-map.md](dm858-595-map.md);
> this document is the raw observation record.*

Sources: `/tmp/opencode/bd_strace.log`, `/tmp/opencode/analyze_strace3.py`, `/tmp/opencode/build_pairs.py` (local
analysis), `hy3131_config_tables.txt` (`/run/media/.../BuckupMMC_DM858/`), RE of `CRIGOL_ADC_UpdateConfig`/`Switch595`
in `blueDamsel`, `docs/dm858-hy3131.md`.

## Switching order (stock, confirmed by RE)

`CRIGOL_ADC_UpdateConfig` (0x9adf4): when the configuration changes, it selects/copies a 52-byte HY3131 set (26
`{reg,value}` pairs for registers `14 1e 1f 20 21 22 23 24 25 26 27 28 29 2a 2b 2c 2d 2e 2f 30 31 32 33 34 35 36`,
stride 52, indexed by function/range), patches fields if needed, and writes it to the HY3131 via `ADCInitial` (**26
separate 2-byte SPI transactions** `[reg<<1, value]`). Then, **if the computed 595 mode byte differs from the cached
`m_595Mode` (this+12)**, it calls the 595 write (`Switch595`, inlined): `write(fd_sn74, &mode_byte, 1)` to
`/dev/sn74ahc_ctl`, and stores `m_595Mode = mode`.

In total: **HY3131 config -> (if `m_595Mode` changed) 595 write**. Intermediate 595 bytes were observed on transitions;
`Switch595` writes only when the byte changes (cache), so an unchanged byte is not visible in the log.

HY3131: `/dev/spidev3.0` (on 6.12 it is `/dev/spidev0.0`), mode 0, 8 bits, 1 MHz. 595: 1 byte, MSB-first (PE8 RCLK, PE10
SRCLK, PE9 SER), `Q7=b7 ... Q0=b0` (bit -> load is unknown).

## Conversion of the 595 byte -> Q bits/outputs (calculation)

Rule (confirmed by RE): byte `B = b7...b0`, shifted **MSB-first** in the order `b7, b6, b5, b4, b3, b2, b1, b0` (`b7`
goes onto the SER line first), after 8 SRCLK clocks an RCLK pulse (latch). Mapping: **`Qn = bn`**.

| Byte | b7 b6 b5 b4 b3 b2 b1 b0 | Q at level 1 (the rest 0) | Sequence on SER (MSB-first) |
|---:|:------------------------:|:----------------------------|:-------------------------------------:|
| `0x00` | 0 0 0 0 0 0 0 0 | - | `0,0,0,0,0,0,0,0` |
| `0x02` | 0 0 0 0 0 0 1 0 | Q1 | `0,0,0,0,0,0,1,0` |
| `0x03` | 0 0 0 0 0 0 1 1 | Q1, Q0 | `0,0,0,0,0,0,1,1` |
| `0x04` | 0 0 0 0 0 1 0 0 | Q2 | `0,0,0,0,0,1,0,0` |
| `0x06` | 0 0 0 0 0 1 1 0 | Q2, Q1 | `0,0,0,0,0,1,1,0` |
| `0x07` | 0 0 0 0 0 1 1 1 | Q2, Q1, Q0 | `0,0,0,0,0,1,1,1` |
| `0x1e` | 0 0 0 1 1 1 1 0 | Q4, Q3, Q2, Q1 | `0,0,0,1,1,1,1,0` |

The electrical meaning of the Qn levels (which circuit/relay/shunt/input is driven and whether the level is active) is
**unknown**.

## Quick reference: 595 byte -> observed (settled) stock states

Summary of observations (strace 2026-11-20 and an interactive session, DM858E; settled = byte of the steady state,
intermediate ones not counted). The same byte occurs in different functions/ranges.

| 595 byte | Observed settled states (examples) |
|---:|---|
| `0x00` | ACV Auto (r0, e.g. 100 mV auto); Freq Auto (input via r2 auto, obs.); intermediate in DCI->ACI transitions |
| `0x02` | CONT; DIODE (after a transition); ohm 2WR (obs. r0-r6 in this session, byte did not change with range); ohm 4WR (incl. auto/ranges, obs.); CAP (r0-r7, settled in this session) - *a common byte for a group of modes, semantics not determined* |
| `0x03` | DCV r0-r1 (e.g. 100 mV/1 V and auto input), Sensors (obs. r2 auto) |
| `0x04` | ACV r1-r4 (manual ranges 1 V...750 V); Freq r1,r3,r4 |
| `0x06` | DCI r4-r5 (1 A, 3 A DM858E - **do not apply 10A/r6**); ACI r5 (obs. transition, DM858E) |
| `0x07` | DCV r2-r4 (10 V...1000 V), also intermediate on entering ACV/DCV |
| `0x1e` | DCI r0-r3 (100 uA...100 mA, incl. auto); ACI r0-r3 (incl. auto) |

For a refinement of settled/intermediate values and the link to a specific `FM_UpdateConfig`, use the table of pairs
below and the raw timeline.

## Observed pairs (one stock session, best-effort correlation)

Notation: `FM` = `FM_UpdateConfig m_eDMMFunc, range, rate, realfunc, bmaincfg, autorange`. `595 (obs.)` - byte writes to
fd 8 in the event window (may belong to a neighboring transition; see the notes). `HY3131 (obs.)` - set of `RRVV` pairs
for the standard registers reconstructed from the nearest significant burst (last value of a register in the burst);
when `std<26` the set is incomplete. `match` - nearest base entry from `hy3131_config_tables.txt` (diff over the
matching standard registers; the actual write may be patched). **The correlation is approximate; for an exact match use
the raw strace/timeline.**

| Event (FM) | Interpretation (obs.) | 595 (obs., window/sequence) | HY3131 (obs. canon) | match |
|---|---|---|---|---|
| `4,2,0,4,1,0` | ohm 2WR, range 2 (reported 1 kohm) | - | `1400 1e00 1f00 2020 21cf 2216 2390 2485 2510 2600 2755 2800 2900 2b00 2c00 2e00 2f94 3080 3233 3320` (std 20) | `@0x52e9c r1` (diff 1/20) |
| `4,3,0,4,1,0` | ohm 2WR, 10 kohm | - | as above (same nearest burst) | `@0x52e9c r1` (diff 1/20) |
| `4,4,0,4,1,0` | ohm 2WR, 100 kohm | - | `1400 1e00 1f00 21cf 2216 2485 2520 2600 2755 2900 2c00 2d00 2f94 3080 31d2 3233 3320` (std 17, incomplete) | - |
| `4,5,0,4,1,0` | ohm 2WR, 1 Mohm | - | `1400 1e00 1f00 20c0 21cf 2216 2393 2500 2855 2900 2a00 2b08 2c00 2d00 2e80 3080 31d0 323c` (std 18, incomplete) | - |
| `4,6,0,4,1,0` | ohm 2WR, 10 Mohm | (see note) | `1400 1e00 1f00 2060 2100 2202 2388 2401 2501 2600 2755 2831 2900 2a22 2b00 2c00 2d09 2e28 2fa0 3080 31c7 3233 3320` (std 23) | `@0x528ec r5` (diff 1/23) |
| `0,3,2,0,1,0` | DCV manual, range 3 | `0x07` (settled for the DCV 100V ranges in this session) | as the row above (nearest burst before FM) | `@0x528ec r5` (diff 1/23) |
| `0,0,2,0,1,1` | DCV Auto | `0x03` | `1400 1e00 1f00 2060 2100 2202 238c 2435 2501 2600 2755 2831 2900 2a00 2b00 2c00 2d00 2e08 2f81 3080 31c7 323c 3360` (std 23) | `@0x528ec r2` (diff 1/23) |
| `7,0,2,7,1,0` | CONT | `0x02` (settled); then `0x07` - transition to ACV | `1400 1e00 1f00 20c0 21cf 2200 2393 2485 2520 2600 2755 2800 2900 2a00 2b40 2c60 2d00 2e44 2f94 3080 31d3 3233 3320` (std 23) | `@0x52d30 r6` (diff 1/23) |
| `1,4,2,1,1,0` | ACV manual, range 4 | `0x07 -> 0x04` (settled `0x04`) | `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29e0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c 3400 3550 360c` (std 26) | `@0x52a58 r4` (diff 1/26) |
| `1,0,2,1,1,1` | ACV Auto | `0x00` (settled) | `1400 1e00 1f00 20f6 21dd 2207 2303 2452 25d0 26b0 2795 2811 29e0 2a00 2b00 2c00 2d00 2e08 2f91 3080 31c7 323a 3328` (std 23) | `@0x52a58 r0` (diff 1/23) |
| `2,5,2,2,1,0` | DCI manual, range 5 (DM858E 3A, obs.) | `0x06` (settled) | `1400 1e00 1f00 2000 2100 2213 2388 2495 2531 2600 2755 2831 2900 2a00 2b00 2c00 2d00 2e00 2f80 3080 31c7 3233 3320` (std 23) | `@0x52bc4 r3` (diff 1/23) |
| `2,0,2,2,1,1` | DCI Auto | `0x1e` (settled); `0x00` after - start of the ACI transition | `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2811 29f8 2a00 2b00 2c00 2d00 2e08 2f91 3080 31c7 323a 3320` (std 23) | `@0x52a58 r0` (diff 2/23) |
| `3,5,2,3,1,0` | ACI manual, range 5 (obs. transition) | `0x00 -> 0x06` (settled `0x06`) | `1400 1e00 1f00 2092 21dd 2207 2303 2452 25d0 2690 2725 2811 29e0 2a00 2b00 2c00 2d00 2e00 2f90 3080 31c7 323d 3328` (std 23) | `@0x52d30 r3` (diff 1/23) |
| `3,0,2,3,1,1` | ACI Auto | `0x1e` (settled); after that `0x04->0x02` - transition to CAP | `1400 1e00 1f00 2052 21dd 2207 2303 2400 2593 2680 2725 2811 29e0 2a00 2b00 2c00 2d00 2e00 2f90 3080 31c7 323d 3328` (std 23) | `@0x52bc4 r5` (diff 1/23) |
| `6,7,0,6,1,0` | CAP manual, range 7 | `0x04 -> 0x02` (settled `0x02`) | `1470 1e00 1f00 2072 21de 22a4 2393 2485 2511 2600 2755 2855 2900 2a80 2b00 2c08 2d00 2e00 2f8e 3080 31c2 323c 332c 3400 3500 3600` (std 26) | `@0x52710 r0` (diff 0/26) |
| `6,3,0,6,1,1` | CAP Auto | - (byte stayed `0x02`) | `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29f0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c 3400 3550 360c` (std 26) | `@0x52a58 r4` (diff 1/26) |
| `10,4,0,1,1,0` | Freq, range 4 | `0x04` (in the window) | `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29f0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c 3400 3550 360c` (std 26) | `@0x52a58 r4` (diff 1/26) |
| `10,2,0,1,1,1` | Freq Auto | `0x00` (settled); `0x04` after - transition to 4WR | `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2831 29f8 2a22 2b00 2c00 2dd0 2e88 2fa0 309c 31c7 3238 3320 3400 3550 360c` (std 26) | `@0x52a58 r1` (diff 1/26) |
| `5,6,2,5,1,0` | ohm 4WR manual, range 6 | `0x04 -> 0x02` (settled `0x02`) | `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2831 29f8 2a22 2b00 2c00 2dd0 2e88 2fa0 309c 31c7 3238 3320 3400 3550 360c` (std 26) | `@0x52a58 r1` (diff 1/26) |
| `5,3,2,5,1,1` | ohm 4WR Auto | - (stayed `0x02`) | `1400 1e00 1f00 20c0 21cf 2213 2393 24a7 2520 2600 2755 2800 2900 2a00 2b40 2c60 2d00 2e44 2f94 3080 31d3 3233 3320` (std 23) | `@0x52e9c r6` (diff 1/23) |
| `8,0,2,8,1,0` | DIODE | - (stayed `0x02`) | `1400 1e00 1f00 20c0 21cf 2216 2393 2485 2500 2600 2755 2855 2900 2a00 2b08 2c00 2d00 2e80 2f86 3080 31d0 323c 33a0` (std 23) | `@0x52e9c r4` (diff 0/23) |
| `4,6,0,4,1,0` (05:24:17) | ohm 2WR manual (intermediate? before 2WR Auto) | - (stayed `0x02`) | as above (nearest burst) | `@0x52e9c r4` (diff 0/23) |
| `4,3,0,4,1,1` | ohm 2WR Auto | - (stayed `0x02`) | `1400 1e00 1f00 20c0 21cf 2216 2393 2435 2520 2600 2755 2800 2900 2a00 2b40 2c06 2d00 2e44 2f94 3080 31d2 323c 33a0` (std 23) | `@0x52d30 r5` (diff 0/23) |

### Notes and ambiguities
- **ohm 2WR 50 Mohm:** reported by the user, but no separate `FM_UpdateConfig` was recorded in the capture - the
  pair/byte is not confirmed.
- **Intermediate bytes:** temporary values were recorded on transitions (e.g. `0x07->0x04->0x00` for ACV->Auto,
  `0x06->0x1e` for DCI->Auto). The settled byte in the table is marked according to the meaning of the transition and
  agrees with previously collected observations; verify against the timeline.
- **Attribution of the 595/burst window:** the automatic correlation is window-based; 595 writes and bursts near an FM
  boundary may belong to a neighboring state (see, e.g., CONT/ACV, DCI->ACI, ACI->CAP, Freq->4WR). Before any use, a
  manual check against `bd_strace.log`/timeline is required.
- **Incomplete HY3131 sets:** where `std < 26`, some of the standard registers (incl. 34-36) did not appear in the
  burst; until the full set of 26 pairs is available, they cannot be considered equivalent to `ADCInitial` without
  completion from a confirmed base.
- **ohm 2WR range changes:** in this capture, separate 595 writes were not observed on an ohm 2WR range change (byte did
  not change/cache).
- **DM858E vs DM858:** DCI/ACI range 5 was observed as 3A (DM858E). **10A / range 6 (current) was not observed and is
  not applied. ohm 2WR `range 6` is also not applied.**

## How to use during preparation (without actuation)
- Treat each row as a **hypothesis of a pair "observed 595, observed/nearest HY3131 config"** for the given
  `FM_UpdateConfig`, requiring verification and a link to a safe state.
- In any future implementation, follow the stock order: **build/write the full HY3131 config (`ADCInitial`, 26x2B) -> on
  a mode change write the 595 byte**; do not mix with probes, do not write the 595 before the Q -> function mapping and
  the safe byte/transition are confirmed.
- For reproducibility of analyses, rely on the raw data: `bd_strace.log`, `analyze_strace3.py`, `build_pairs.py`, the
  timeline in the analysis output.
