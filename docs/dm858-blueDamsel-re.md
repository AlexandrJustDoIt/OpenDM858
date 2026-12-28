# DM858: how the stock's `blueDamsel` picks the HY3131's row and the relay byte

A static analysis of the stock's measurement daemon: how it chooses and patches the HY3131's configuration and the 595's
byte for a function and a range. It is the record behind `src/app/hal/src/dm858/stock_config.rs`, which computes the
same rows from the same tables. What OpenDM858 writes in the end: the bytes in [dm858-595-map.md](dm858-595-map.md), the
functions in [dm858-hy3131.md](dm858-hy3131.md#how-each-function-is-measured); what each relay switches, followed on an
opened board: [components/FrontEnd.md](components/FrontEnd.md). What the analysis leaves open is in
[section 9](#9-open).

## Sources
- Binary: the stock's `/rigol/tools/blueDamsel`
  - ELF 32-bit LSB PIE, ARM EABI5, Android 24, NDK r23b (BuildID bef2eebb…), dynamically linked, **with debug_info, not
    stripped**.
- Key symbols: `CRIGOL_ADC::RIGOL_ADC_UpdateConfig(MeasureTypeEnum, structFuncConfig const&, bool)` @ `0x9adf4` (0x5bc),
  `RIGOL_ADC_ADCInitial(u8 (*)[2])` @ `0x9a7f0` (0x200), `RIGOL_ADC_Connect` @ `0x9a70c`, `RIGOL_ADC_AcqData` @
  `0x9abc0`, `RIGOL_ADC_ReadData` @ `0x9ac70`, `FunctionManage::FM_UpdateConfig(bool)` @ `0xd0c70`.
- `.rodata` data: HY3131 config tables @ `0x52710..0x53140` (7 blocks x 7 x 52B, stride 52), 595 selectors @ `0x53144,
  0x53149, 0x5314e, 0x53154, 0x5315b`, patch tables @ `0x528e4, 0x528e6, 0x528e9` (and adjacent).
- Comparison with what the stock was seen to write (strace and log, 2026-11-20):
  [dm858-captured-schemes.md](dm858-captured-schemes.md),
  [dm858-595-hy3131-pairs-observed.md](dm858-595-hy3131-pairs-observed.md), [dm858-hy3131.md](dm858-hy3131.md).

## 1. Hardware/protocol layer (confirmed)

- **HY3131** (SPI, stock `/dev/spidev3.0`, 6.12 `/dev/spidev0.0`): mode 0, 8 bits, 1 MHz.
  - `ADCInitial(buf52)`: 26 iterations, for each pair `tx[0]=(reg<<1)`, `tx[1]=val`, `SPI_Write(fd_spi, tx, 2)` - 26
    separate 2-byte writes in the order of the buffer pairs.
  - The 52B buffer = 26 pairs `{reg,val}` (bytes `buf[2*i]=reg`, `buf[2*i+1]=val`).
- **595** (stock `/dev/sn74ahc_ctl`, `sn74ahc.ko`, PE8=RCLK/GPIO136, PE9=SER/GPIO137, PE10=SRCLK/GPIO138): 1 byte,
  **MSB-first** (`b7..b0` on SER), latch after 8 bits, **`Qn = bn`**.
  - Write (inline `Switch595`): if `this->m_595Mode(+12) != mode` -> `write(fd_sn74, &mode, 1)`, `m_595Mode = mode`. The
    latch is unreadable.
- **Order in `UpdateConfig`:** build the 52B -> if `lr = changed || bmaincfg`, call `ADCInitial` (write HY3131) -> then,
  if `m_595Mode != computed_595`, write the 595. If `lr==0`, `ADCInitial` is not called, but the 595 check/write is
  still performed (9af52/9b2b4/9b2f6/9b264/9b2fa/9b074/9b106/9b10a/9b176 lead to 9b306 when `lr==0`).

## 2. Objects and fields (from `UpdateConfig`/`ADCInitial`)

### `CRIGOL_ADC` (this, r8)
| Offset | Type (obs.) | Purpose |
|---:|---|---|
| +4  | int | SPI fd |
| +8  | int | 595 fd |
| +12 | u8  | `m_595Mode` (595 byte cache) |
| +16 | i32/enum | `m_eDMMFunc` (arg 1) |
| +20..+31 | — | copy of the start of `structFuncConfig` (vld/st 48B block from cfg at +20) |
| +32 | i32 | saved `range` (cfg+12) |
| +40 | i32 | saved cfg+20 |
| +44 | i32 | saved `cfg_type` (cfg+24) |
| +48 | vec | copy of cfg+28 |
| +60 | vec | copy of cfg+40 |
| +72 | i32 | the DCV input impedance, `RIGOL_ADC_SetDcvImpe` (1 = "10G"; type0, range<=1: 595 `0x43`, R22 = `(R22 & 0xE0) \| 0x06`). Ours sets the relay only: that R22 stops AD1 converting on our rows |
| +92 | u8  | flag (type2,3: selects index/write variant) |
| +96 | i32 | the board's configuration version (type0, range<2: 0 selects base T528ec, else 52954+range*52): `RIGOL_ADC_SetCfgVer`, from `SystemSetup::API_GetCfgVer` at `FunctionManage()` start, which holds `CFG_VER` of `/rigol/data/productconfig.ini` (`SYSTem:CFGVER` sets it). The two rows differ in R20 (comparator input) and R23 bit 2 (AD1RLBUF) |
| +100 | i32 | hardware version: `RIGOL_ADC_SetHwVer`, 1 when `HW_VER` of productconfig.ini equals the string the stock compares it with, else 0 |

### `structFuncConfig` (r5, input)
| Offset | Purpose (obs.) |
|---:|---|
| +4  | compared with `range` in the type2,3 paths (index correction) |
| +12 | `range` (i32; `-1` -> early exit 9b348) |
| +16 | index into the patch tables (type2,4,5) |
| +20 | index into the patch tables (type1,3,9,10 and the type0 branch 9b228) |
| +24 | `cfg_type` - branch classifier TBH1/TBH2 (0..10) |
| +28,+40 | vectors (copied) |

`cfg_type` is the function's number from 0 to 10 in every case that could be compared ([section
6](#6-against-what-the-stock-was-seen-to-write)). Who sets the other fields, and to what, was not traced
([section 9](#9-open)).

## 3. Change detection and `lr`

- `changed = (this[+16]!=arg_func) || (this[+32]!=cfg[+12]) || (this[+44]!=cfg[+24]) || ((arg_func==4||arg_func==5) &&
  (this[+40]!=cfg[+20]))` (9ae18..9ae4e; for func 4,5 cfg+20 is additionally compared with this+40).
- `lr = changed | bmaincfg(arg3)` (9ae8c). When `lr!=0`, the selected path calls `ADCInitial`; when `lr==0` it does not,
  but the 595 may still be updated.

## 4. 595 byte selection (TBH1, `cfg_type = cfg[+24]`, `range = r4 = cfg[+12]`)

TBH1 @ 9ae9c (PC-base 9aea0), indices 0..10, default (`cfg_type>10`) -> `sl=0` @ 9aed4.

| cfg_type | target (595) | `sl` | next |
|---:|---|---|---|
| 0 | 9afd0 | special: if `range<=1 && this[+72]==1` -> `0x43`, config 9b1a8; otherwise `sel53144[range]`, config 9b1a0->9b1a8 | type0 |
| 1 | 9aeb6 | `sel53149[range]` @0x53149 | TBH2 |
| 2 | 9afe6 | `sel5314e[range]` @0x5314e | 9afee (type2) |
| 3 | 9aec0 | `sel53154[range]` @0x53154 | 9af5c (type3/TBH2) |
| 4 | 9b07a | `sel53154[range]` @0x53154 | 9b082 (type4/TBH2) |
| 5 | 9aeca | `sel53154[range]` @0x53154 | 9afca (type5/TBH2) |
| 6 | 9b110 | `sel5315b[range]` @0x5315b | 9b118 (type6/TBH2) |
| 7 | 9aed8 | `0` (after 9aed4 by default) | TBH2 |
| 8 | 9aed8 | `0` | TBH2 |
| 9 | 9aeb6 | `sel53149[range]` | TBH2 |
| 10| 9aeb6 | `sel53149[range]` | TBH2 |

The running stock writes another byte than this in three of them: AC current (type 3) has DC current's `1e`, `2e`, `06`,
continuity (7) and the diode (8) have `02`. OpenDM858 writes what the stock was seen to write.

**Selectors (by `range` index):**
- `0x53144` (16B): `[0x03,0x03,0x07,0x07,0x07,0x00,0x04,0x04,0x04,0x04,0x1e,0x1e,0x2e,0x2e,0x06,0x06]`
- `0x53149` (12B): `[0x00,0x04,0x04,0x04,0x04,0x1e,0x1e,0x2e,0x2e,0x06,0x06,0x02]`
- `0x5314e` (12B): `[0x1e,0x1e,0x2e,0x2e,0x06,0x06,0x02,0x02,0x02,0x02,0x02,0x02]`
- `0x53154` (12B): `[0x02]*12`
- `0x5315b` (8B+):  `[0x02]*8` (followed by string data)

**Patch tables (bytes):**
- `0x528e4` (12B): `[0x00,0x10,0x02,0x02,0x02,0x30,0x20,0x20,0x14,0x00,0x1e,0x00]`
- `0x528e6` (12B): `[0x02,0x02,0x02,0x30,0x20,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00]`
- `0x528e9` (12B): `[0x30,0x20,0x20,0x14,0x00,0x1e,0x00,0x1f,0x00,0x20,0x00,0x21]`

## 5. HY3131 config selection/patching (TBH2 and paths)

TBH2 @ 9aee0 (PC-base 9aee4) by `cfg_type-1`, indices 0..9 (types 1..10). Default (`cfg_type-1 > 9`, i.e. type 0 or >10
after TBH1 paths that do not reach TBH2) -> 9b26c (log/exit without writing the config).

| idx (type) | target | path |
|---:|---|---|
| 0 (1)  | 9aef8 | type1: T52a58[range], patch reg0x29 by 528e9[cfg+20] |
| 1 (2)  | 9afee | type2: special block 52b5c, index = (range==cfg+4 ? range+1:range), if this[+92]!=0 index=range; patch by 528e4[cfg+16] |
| 2 (3)  | 9af5c | type3: special block 52cc8, index as in type2 (by this[+92], range,cfg+4); patch reg0x29 by 528e9[cfg+20] |
| 3 (4)  | 9b082 | type4: T52e34 area (base 52e34 = 52d30+5*52), copy `52e34 + range*52` (`T52d30[r?]`), patch by 528e4[cfg+16] in reg0x22 |
| 4 (5)  | 9afca | type5: special block 52fa0, copy `52fa0 + range*52`, patch by 528e4[cfg+16] in reg0x22 |
| 5 (6)  | 9b118 | type6: if range<=5 -> `T52744-block(52744)+range*52` else -> `T52710 base`; patch - no explicit byte patches (copy as is) |
| 6 (7)  | 9b278 | type7: fixed assembly from `52e34+52` (T52d30 r6) with buf[11]=0 set |
| 7 (8)  | 9b2bc | type8: fixed assembly from `53110` with buf[11]=0x14 set |
| 8 (9)  | 9aef8 | as type1 |
| 9 (10) | 9aef8 | as type1 |

> `52e34` = `0x52d30 + 5*52` (entry r5 of table 0x52d30), `52fa0` = `0x52e9c + 5*52`, `52b5c` = `0x52a58 + 5*52`,
> `52cc8` = `0x52bc4 + 5*52`, `52744` = `0x52710 + 1*52`, `52954` = `0x528ec + 2*52`. The copy `base + range*52` of 52B
> (NEON 16+16+16+4) takes a sequential block from `.rodata` starting at `base+range*52`.

### 5.1 Buffer format and patch addressing
- `buf` @ sp+24, 52B: `(reg,val)` pairs for registers `[0x14,0x1e,0x1f,0x20..0x36]` (26 of them). The `val` of the
  register with index i = `buf[2*i+1]`.
- Observed patches (offsets in `buf`):
  - `buf[11]` (sp+35) = val of pair #5, **reg 0x22**.
  - `buf[25]` (sp+49) = val of pair #12, **reg 0x29**.
  - `buf[45]` (sp+69) = val of pair #22, **reg 0x33**.

### 5.2 Paths in detail

#### type0 - 9afd0 / 9b1a0 / 9b1a8
- 595: `range<=1 && this[+72]==1` -> `0x43`; otherwise `sel53144[range]`.
- Config:
  - `R = 52954 + range*52` (block from 0x52954/T528ec r2, offset by range).
  - If `range < 2`: `base = (this[+96]==0 ? T528ec[range] : R)`; otherwise `base = R`.
  - Copy 52B from `base`.
  - If `range < 2 && this[+72]==1`: `buf[11] = (buf[11] & 0xE0) | 0x06`; `buf[45] &= 0xF3`; -> ADCInitial/595.
  - Otherwise (branch 9b228): `p = patch528e6[cfg[+20]]`; `buf[45] &= 0xF3`; `buf[11] = (buf[11] & 0xE0) | (p&1) | 0x02
    | (p&4)` (bit1=1; bits 0,2 from p). -> ADCInitial/595.

#### type1,9,10 - 9aeb6 (595 `sel53149[range]`) -> TBH2 9aef8
- Config: copy `T52a58[range]` (0x52a58 + range*52).
- Patch: `p = patch528e9[cfg[+20]]`; `buf[25] = (buf[25] & 0xC7) | 0x20 | (p & 0x18)` (reg 0x29: bit5=1, bits 3,4 from
  p).

#### type2 - 9afe6 (595 `sel5314e[range]`) -> 9afee
- Config: block 52b5c (T52a58 r5) with index `idx = range`; if `this[+92]==0 && range==cfg[+4]` then `idx = range+1`.
  Copy `52b5c + idx*52`.
- Patch (9b048..9b068): `p = patch528e4[cfg[+16]]`; `buf[11]` (reg 0x22) becomes `0x03`, or `0x0B` if `p & 0x08`, with
  bit 4 set if `p & 0x10`: the stock was seen to write `13`. `buf[45] &= 0xF3` (reg 0x33, bits 3,2 cleared). `sp+72`
  (the word after the 48B copy) is taken from the source block as is.

#### type3 - 9aec0 (595 `sel53154[range]`) -> 9af5c
- Index: `idx = range`; if `this[+92]==0 && range==cfg[+4]` then `idx = range+1`. Config: `T52cc8-block(52cc8) +
  idx*52`.
- Patch: `p = patch528e9[cfg[+20]]`; `buf[25] = (buf[25] & 0xC7) | 0x20 | (p & 0x18)` (reg 0x29), same as type1.

#### type4 - 9b07a (595 `sel53154[range]`) -> 9b082
- Config: copy `0x52e34 + range*52` (T52d30 area, starting from r5).
- Patch: `p = patch528e4[cfg[+16]]`; `buf[11]` (reg 0x22) keeps bits 5-7; bits 0-2 are `6`, or `3` if `p & 0x08`; bit 3
  is `p & 0x08`, bit 4 is set if `cfg[+16] != 0`. That gives `06`, `16` or `1b` in the low bits. The stock was seen to
  write `16` at Slow and `13` at Medium and Fast ([dm858-hy3131.md](dm858-hy3131.md#the-rate)), so this path is not read
  completely; OpenDM858 takes the two values as seen (`rate_r22`).
  - The `sp+72` word is preserved from the block.

#### type5 - 9aeca (595 `sel53154[range]`) -> 9afca
- Config: copy `0x52fa0 + range*52` (T52e9c area, starting from r5).
- Patch: as type4.

#### type6 - 9b110 (595 `sel5315b[range]`) -> 9b118
- Config: if `range <= 5` -> copy `0x52744 + range*52` (T52710, starting from r1); if `range > 5` -> copy from `0x52710`
  (T52710 r0) as a fixed block (vld1.64). No additional byte patches.

#### type7 - 9b278
- Config (fixed, independent of range): assembled from `0x52e34 + 52` (T52d30 r6, @0x52e68) - d18-d19<-[+52],
  d16-d17<-[+68], d20-d21<-[+84], word sp+72<-[+100]; `buf[11]=0`.

#### type8 - 9b2bc
- Config (fixed, independent of range): from `0x53110` (d16-d17<-[53110], d18-d19<-[53120], d20-d21<-[53130],
  word<-[53140]); `buf[11]=0x14`.

#### default TBH2 - 9b26c
- Logs an error/unknown type, `ADCInitial` is not called, exit (the 595 is not updated from this path).

### 5.3 Write
- When `lr!=0`, the selected path -> 9b2fc: `ADCInitial(this, &buf)` (26x`[reg<<1,val]`).
- 9b306: if `m_595Mode(this+12) != sl` -> `write(fd_595,&sl,1)`, save `m_595Mode=sl`; otherwise nothing. Return.

### 5.4 The rate on AC volts and AC current
`cfg+20` is the rate there, 0 Slow, 1 Medium, 2 Fast (types 1 and 3), so by `0x528e9` R29 is `F0h` at Slow and `E0h` at
Medium and Fast: `E0h` is what both functions were caught with, at Fast (6). What that does to a slow signal is in
[dm858-hy3131.md](dm858-hy3131.md#the-filters-of-the-rms-converter).

The program then shows the mean of the last 50, 20 or 2 results (Slow, Medium, Fast), every 400 ms at Slow and every
50 ms at Medium. It drops the first 20 results after a change, and starts the mean over when a result lies more than
0.3 % off it.

## 6. Against what the stock was seen to write

From [dm858-captured-schemes.md](dm858-captured-schemes.md) and
[dm858-595-hy3131-pairs-observed.md](dm858-595-hy3131-pairs-observed.md) (a DM858E, strace of 2026-11-20); the tables'
rows are the nearest ones, and a burst may belong to a neighbouring event or to a step between two. Type0's path at
index 5 or 6 is such a step: it runs past DC volts' rows into AC volts', with DC volts' patches (R22 `02`).

| FM (m_eDMMFunc,range,rate,realfunc,bmaincfg,autorange) | 595 settled | Nearest row (HY3131) | The analysis |
|---|---:|---|---|
| 0,0,2,0,1,1 DCV Auto | 0x03 | @0x528ec r2 (obs. diff 1/23) | type0, `sel53144[0]` = 0x03 ✓ |
| 0,3,2,0,1,0 DCV r3 | 0x07 | @0x528ec r5 | type0, `sel53144[3]` = 0x07 ✓ |
| 1,0,2,1,1,1 ACV Auto | 0x00 | @0x52a58 r0 | type1, `sel53149[0]` = 0x00 ✓ |
| 1,4,2,1,1,0 ACV r4 | 0x04 | @0x52a58 r4 | type1, `sel53149[4]` = 0x04 ✓ |
| 2,0,2,2,1,1 DCI Auto | 0x1e | @0x52a58 r0 (diff 2/23) | type2, `sel5314e[0]` = 0x1e ✓; the burst is type0's at index 5 |
| 2,5,2,2,1,0 DCI r5 (3A DM858E) | 0x06 | @0x52bc4 r3 | type2, `sel5314e[5]` = 0x06 ✓; the row is 52b5c's index 5 |
| 3,0,2,3,1,1 ACI Auto | 0x1e | @0x52bc4 r5 | the row is type3's (52cc8's index 0), the byte type2's `sel5314e[0]`, not type3's 0x02 |
| 3,5,2,3,1,0 ACI r5 | 0x06 | @0x52d30 r3 | the row is type3's (52cc8's index 5), the byte type2's `sel5314e[5]`, not type3's 0x02 |
| 4,2..5,0,4,1,0 Ω 2WR r2-r5 | 0x02 | @0x52e9c r1 / incomplete | type4, `sel53154` = 0x02 ✓ |
| 4,3,0,4,1,1 Ω 2WR Auto | 0x02 | @0x52d30 r5 | type4 ✓ |
| 4,6,0,4,1,0 Ω 2WR r6 | 0x02 | @0x528ec r5 / @0x52e9c r4 | type4 ✓: 0x52e9c r4 is its row for index 6; the other burst is DC volts' |
| 5,3,2,5,1,1 Ω 4WR Auto | 0x02 | @0x52e9c r6 | type5 ✓ |
| 5,6,2,5,1,0 Ω 4WR r6 | 0x02 | @0x52a58 r1 | the byte is type5's ✓; the burst is type0's at index 6 |
| 6,3,0,6,1,1 CAP Auto | 0x02 | @0x52a58 r4 | type6, `sel5315b` = 0x02 ✓; the burst is type10's, the next event |
| 6,7,0,6,1,0 CAP r7 | 0x02 | @0x52710 r0 | type6, past range 5: the 0x52710 row ✓ |
| 7,0,2,7,1,0 CONT | 0x02 | @0x52d30 r6 | the row is type7's (0x52e68) ✓; the byte is 0x02, not the 0 of section 4 |
| 8,0,2,8,1,0 DIODE | 0x02 | @0x52e9c r4 | the byte is 0x02, not the 0 of section 4; the burst is 2-wire's row for index 6 |
| 10,0/2,0,1,1,1 Freq Auto | 0x00 | @0x52a58 r0/r1 | type10, `sel53149[0]` = 0x00 ✓; the burst is type0's at index 6 |
| 10,4,0,1,1,0 Freq r4 | 0x04 | @0x52a58 r4 | type10, `sel53149[4]` = 0x04 ✓ |

## 7. Table format peculiarities (important for reproduction)

Most entries in tables 0x52710..0x53008 (52B, stride 52) have an **irregular tail**: the last 3 slots (6B) contain the
pairs `(0x14,0x00),(0x1e,0x00),(0x1f,0x00)` instead of `(0x34,v),(0x35,v),(0x36,v)`. That is, when written through
`ADCInitial`, registers 0x34-0x36 are **not set** by these writes, and registers 0x14,0x1e,0x1f are written again at the
end. Entries with a correct 34/35/36 tail (OK): `0x52710 r0-r3`, `0x52744`, `0x52a58 r1,r4`. The area
`0x53008 r5-r6`/`0x53140+` contains mixed data (selectors/strings), not standard configs. OpenDM858's tables are the
blocks' actual bytes, tails included.

## 8. How frequency and period find their range

Read in the program (`DM_RawData` @ `0xdbe68`, `DM_FreqData` @ `0xdc3f0`, `DM_AutoRange` @ `0x103f38`, `DM_Run` @
`0x10369c`) and seen on the meter, in a trace of its register writes while the signal changed:

- The rows are AC volts' (5.2), with the comparator's thresholds 20 mV either side of 0 V on every range, and the RMS
  result is read beside the counter.
- A count is taken when its gate of 0.853 s is over, or 1201 ms after the last one.
- The range follows the RMS by AC volts' limits (`0x581bc`): up over 110 % of a range, down under a tenth of it.
- A gate without a count takes the range down one and ends this search: from then on the range goes down with every gate
  without a count and never up, until the function or the range is set again.

So it finds pulses whose smaller peak does not reach 20 mV on the range their RMS asks for. The price is a stronger
signal after them, which stays on the lower range: 12 V pulses, 8 us at 25 kHz, counted twice there. A signal that
changes in the middle of a gate is shown once as the mix of both.

## 9. Open

- **Who sets the fields.** `structFuncConfig`'s `+4`, `+16` and `+20` (but for AC, 5.4) and the flag at `+92` of
  `CRIGOL_ADC` come from the callers (`FunctionManage`, `FM_UpdateConfig`), which were not traced. They matter in the
  index shift of types 2 and 3 (`range == cfg[+4]`: the next row) and in the patches of R22, R29 and R33. `stock_input`
  in `stock_config.rs` says what OpenDM858 sets for each.
- **The bytes of types 3, 7 and 8** differ from what the stock was seen to write ([section
  4](#4-595-byte-selection-tbh1-cfg_type--cfg24-range--r4--cfg12)): either TBH1 is misread there, or something else
  writes them.
- **R22 of types 4 and 5** at Medium and Fast (`13`), which the patch as read here does not give.
- **Not caught in a capture:** Sensor's registers (function 11), and full rows with registers 34h to 36h for most
  ranges. AC current's byte on 1 A and 3 A is worth a second look with a current flowing
  ([dm858-595-map.md](dm858-595-map.md)).
