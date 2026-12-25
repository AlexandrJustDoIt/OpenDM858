# DM858: `blueDamsel` reverse engineering - full stock HY3131 + 595 scheme

> **Status: RE document (static analysis of `blueDamsel`).** Reconstructs the logic that selects/patches the HY3131
> config and the 595 byte from the stock firmware. It does **not** establish the electrical semantics of bits Q0-Q7,
> does **not** define a safe state/transition and is **not** an instruction for actuating the 595. The 595 latch is
> unreadable; the current state is unknown. **All ranges are unlocked:** the DM858E is hardware-identical to the DM858,
> its "3 A" limit was a software limit in stock (exact range list - `DM858 Series Data Sheet.pdf`). Requires hardware
> verification (comparison with captures, safe Q -> load mapping). *The 595 map has been reconstructed and works on the
> instrument (DCV, ACV, DIODE, CONT, 2WR verified): see [dm858-595-map.md](dm858-595-map.md); the caveats above apply to
> this RE analysis itself.*

## Sources
- Binary: `/run/media/alex/data/Projects/BuckupMMC_DM858/restored/fs/rigol/tools/blueDamsel`
  - ELF 32-bit LSB PIE, ARM EABI5, Android 24, NDK r23b (BuildID bef2eebb…), dynamically linked, **with debug_info, not
    stripped**.
- Key symbols: `CRIGOL_ADC::RIGOL_ADC_UpdateConfig(MeasureTypeEnum, structFuncConfig const&, bool)` @ `0x9adf4` (0x5bc),
  `RIGOL_ADC_ADCInitial(u8 (*)[2])` @ `0x9a7f0` (0x200), `RIGOL_ADC_Connect` @ `0x9a70c`, `RIGOL_ADC_AcqData` @
  `0x9abc0`, `RIGOL_ADC_ReadData` @ `0x9ac70`, `FunctionManage::FM_UpdateConfig(bool)` @ `0xd0c70`.
- `.rodata` data: HY3131 config tables @ `0x52710..0x53140` (7 blocks x 7 x 52B, stride 52), 595 selectors @ `0x53144,
  0x53149, 0x5314e, 0x53154, 0x5315b`, patch tables @ `0x528e4, 0x528e6, 0x528e9` (and adjacent).
- Comparison with observations: `docs/dm858-captured-schemes.md`, `docs/dm858-595-hy3131-pairs-observed.md`,
  `docs/dm858-hy3131.md`, strace `bd_strace.log` (2026-11-20).
- Disassembly (manual analysis): `/tmp/opencode/updateconfig_full.asm`, `/tmp/opencode/adcinitial.asm`.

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
| +16 | index into the patch tables (type4,5,6) |
| +20 | index into the patch tables (type1,2,3,9,10 and the type0 branch 9b228) |
| +24 | `cfg_type` - branch classifier TBH1/TBH2 (0..10) |
| +28,+40 | vectors (copied) |

> The semantics of the fields and `cfg_type`<->`m_eDMMFunc,realfunc` are not finally mapped; below is the actual
> behavior of the paths.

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
- Patch: `p = patch528e4[cfg[+16]]`; `buf[11] = (buf[11] & 0xF0) | (p & 0x08 ? 0x0B : 0x03)`; then if `(p & 0x10)==0`,
  additionally `buf[11] &= 0xEB` (otherwise leave it with bit4=1 from the OR 0x10 later); more precisely, per the code:
  `r5=(buf[11]&0x0F)->r3=(r3&~0x0F?)` - 9b048..9b068: takes the low 4 bits of buf[11] and clears them (`bic r3,r3,#15`),
  `r5 = r3+11` or, if `(p&0x08)==0`, `r3+3`; then `r3 = r5|0x10` or, if `(p&0x10)==0`, `r5 & 0xEB`; net result for the
  low nibble/bit4: if p&8 -> 0xB (+bit4 if p&10) otherwise 0x3 (+bit4 if p&10). `buf[45] = (buf[45] & 0xF3)` (bits 3,2
  cleared) - 9b05e/9b06c: `and r0,r6,#0xF3`, store. `sp+72` (the word after the 48B copy) is taken from the source block
  as is.

#### type3 - 9aec0 (595 `sel53154[range]`) -> 9af5c
- Index: `idx = range`; if `this[+92]==0 && range==cfg[+4]` then `idx = range+1`. Config: `T52cc8-block(52cc8) +
  idx*52`.
- Patch: `p = patch528e9[cfg[+20]]`; `buf[25] = (buf[25] & 0xC7) | 0x20 | (p & 0x18)` (reg 0x29), same as type1.

#### type4 - 9b07a (595 `sel53154[range]`) -> 9b082
- Config: copy `0x52e34 + range*52` (T52d30 area, starting from r5).
- Patch: `p = patch528e4[cfg[+16]]`, `v = cfg[+20]`:
  - `buf[11]` (reg 0x22): complex modification of bits 0-4 - initial `(buf[11]&~3)` + `(p&8?1:0? see code: r6=(4 or 6)&1
    -> 0; eq gives 6->and 1 =>0; r4 = (p&8)==0?6:3? 9b0d6 it eq moveq r4,#6 when (p&8)==0 after cmp r6,#0 where r6=p&8
    => if zero set moveq 6 else r4 stays 3; r6=r4&1 => 1 when 3 else 0; bic r5,r5,#3; r5+=r6 => sets bit0 if r4 had
    bit0; lsls r4,r4,#29 tests bit2 of r4 (3->bit1 set not bit2; 6->bits1,2) => pl/mi affects bit1/2 via orr #6/and
    #0xe1/add#2; and #0xe7 clears bit3,4; add r0,r6? then add p&8 again as r0 at 9b0f6 was r6(after e7)&? )`. Net
    result: the value of buf[11] depends on `(p&8)` and `cfg[+16]!=0` (bit4 = `(cfg[+16]!=0)?1:0` ORed at the end,
    9b0fe), with the low bits 0..2 formed by the selected template 3/6 - **requires exact bit-level verification during
    validation**.
  - The `sp+72` word is preserved from the block.

#### type5 - 9aeca (595 `sel53154[range]`) -> 9afca
- Config: copy `0x52fa0 + range*52` (T52e9c area, starting from r5).
- Patch: same as type4, `p = patch528e4[cfg[+16]]`, bit4 of buf[11] depends on `cfg[+16]!=0`.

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

## 6. Mapping to observations (comparison)

Observations from `docs/dm858-captured-schemes.md` / `docs/dm858-595-hy3131-pairs-observed.md` (DM858E, strace
2026-11-20), best-effort:

| FM (m_eDMMFunc,range,rate,realfunc,bmaincfg,autorange) | 595 settled | Closest base/match (HY3131) | Comment |
|---|---:|---|---|
| 0,0,2,0,1,1 DCV Auto | 0x03 | @0x528ec r2 (obs. diff 1/23) | type0/sel53144: r0->0x03 ✓ |
| 0,3,2,0,1,0 DCV r3 | 0x07 | @0x528ec r5 | sel53144 r3->0x07 ✓ |
| 1,0,2,1,1,1 ACV Auto | 0x00 | @0x52a58 r0 | sel53144 r5? (ACV group) -> 0x00 ✓ (with an indexing caveat) |
| 1,4,2,1,1,0 ACV r4 | 0x04 | @0x52a58 r4 | sel53144 r9->0x04 ✓ |
| 2,0,2,2,1,1 DCI Auto | 0x1e | @0x52a58 r0 (diff 2/23) | sel53144 r10->0x1e ✓ |
| 2,5,2,2,1,0 DCI r5 (3A DM858E) | 0x06 | @0x52bc4 r3 | sel53144 r15->0x06 ✓ |
| 3,0,2,3,1,1 ACI Auto | 0x1e | @0x52bc4 r5 | sel53144 r10->0x1e ✓ |
| 3,5,2,3,1,0 ACI r5 | 0x06 | @0x52d30 r3 | sel53144 r15->0x06 ✓ |
| 4,2..5,0,4,1,0 Ω 2WR r2-r5 | 0x02 | @0x52e9c r1 / incomplete | the selector gives 0x02 in several paths (53154/5315b/53149 r11) |
| 4,3,0,4,1,1 Ω 2WR Auto | 0x02 | @0x52d30 r5 | ✓ |
| 4,6,0,4,1,0 Ω 2WR r6 (obs.) | 0x02 | @0x528ec r5 / @0x52e9c r4 | **do not apply** (Ω 2WR r6) |
| 5,3,2,5,1,1 Ω 4WR Auto | 0x02 | @0x52e9c r6 | ✓ |
| 5,6,2,5,1,0 Ω 4WR r6 | 0x02 | @0x52a58 r1 | ✓ |
| 6,3,0,6,1,1 CAP Auto | 0x02 | @0x52a58 r4 | ✓ |
| 6,7,0,6,1,0 CAP r7 | 0x02 | @0x52710 r0 | ✓ (range 7 - outside the 0..6 of the 7x52 tables, special path) |
| 7,0,2,7,1,0 CONT | 0x02 | @0x52d30 r6 | TBH1 type7->sl=0; observed settled 0x02 - **discrepancy/context (intermediate/cache), needs verification** |
| 8,0,2,8,1,0 DIODE | 0x02 | @0x52e9c r4 | TBH1 type8->sl=0; observed 0x02 - **discrepancy/context** |
| 10,0/2,0,1,1,1 Freq Auto | 0x00 | @0x52a58 r0/r1 | type10->sel53149 ✓ (r0->0x00) |
| 10,4,0,1,1,0 Freq r4 | 0x04 | @0x52a58 r4 | sel53149 r4->0x04 ✓ |

> **Important:** a direct `cfg_type`<->`m_eDMMFunc` correspondence is ambiguous in the observations (see Freq realfunc=1
> at func=10, Sensors func=11, differences in rate/autorange). The CONT/DIODE rows show the computed `sl=0` for type7/8,
> while settled was observed as `0x02` - probably `m_595Mode` was kept without a write (if the byte did not change), or
> the actual call had a different `cfg_type`; a trace of the caller `FM_UpdateConfig`/the actual `structFuncConfig` is
> required. Ranges `range>6` (e.g. CAP r7) are outside the size of the selectors/table indices 0..6 and are handled by
> special paths/indexing - confirm from a dump/trace.

## 7. Table format peculiarities (important for reproduction)

Most entries in tables 0x52710..0x53008 (52B, stride 52) have an **irregular tail**: the last 3 slots (6B) contain the
pairs `(0x14,0x00),(0x1e,0x00),(0x1f,0x00)` instead of `(0x34,v),(0x35,v),(0x36,v)`. That is, when written through
`ADCInitial`, registers 0x34-0x36 are **not set** by these writes, and registers 0x14,0x1e,0x1f are written again at the
end. Entries with a correct 34/35/36 tail (OK): `0x52710 r0-r3`, `0x52744`, `0x52a58 r1,r4`. The area `0x53008
r5-r6`/`0x53140+` contains mixed data (selectors/strings), not standard configs. When reproducing, use the **actual
bytes** of the corresponding block, not a substitution of a "canonical" 34-36 set without confirmation.

## 8. Missing states/transitions for further capture (item 3, to validate the full scheme)

Excluding **DM858 10A / range 6 (current) / Ω 2WR range 6**. Needed to confirm the disputed branches
(`cfg_type`/`rate`/auto/transitions), the discrepancies (CONT/DIODE), incomplete/windowed correlations and ranges >6.

**A. Modes/ranges without a reliable full pair (HY3131 26 regs + settled 595), observed incomplete/absent:**
- Ω 2WR: r0 (100 Ω), r1 (1 kΩ) - full 26 regs (including 34-36) + settled 595; r4 (100 kΩ), r5 (1 MΩ) - full
  bursts/configs (observed incomplete, base not found). r6 - **do not apply**.
- DCV: r1 (1 V), r2 (10 V), r4 (1000 V) - pairs; r0 manual separately from the auto input.
- ACV: r1 (1 V), r2 (10 V), r3 (100 V) - pairs.
- DCI: r1 (1 mA), r2 (10 mA), r3 (100 mA), r4 (1 A) - pairs (r5 DM858E 3A already exists; r6 10A **do not apply**).
- ACI: r1 (1 mA), r2 (10 mA), r3 (100 mA), r4 (1 A) - pairs (r5 exists; r6 **do not apply**).
- Ω 4WR: r0-r2, r4, r5 - full pairs.
- CAP: r0-r2, r4-r6 - full pairs (r7 exists, but range>6 is a special index, confirm separately).
- Freq: r1 (1 V), r3 (100 V) - pairs.
- Sensors (func 11): confirmed pair/`cfg_type` and 595 (observed only the auto input r2, 0x03).

**B. `rate` states and variants affecting `cfg_type`/branches:**
- DCV/ACV/DCI/ACI/Ω 2WR/Ω 4WR: all `rate` values (slow/medium/fast, 0/1/2 as observed) for representative ranges - check
  whether the 595/HY3131/`cfg_type` changes (previously the 595 did not change when rate changed, but the config/patches
  may depend on cfg+20 and other fields).
- Freq: `rate` variants (observed rate=0).
- Auto vs manual for each mode: entering and leaving auto, holding auto at different signal levels (if applicable) - to
  pin down `autorange`/`realfunc`/the actual `structFuncConfig`.

**C. Transitions (for settled vs intermediate and ordering):**
- Between modes: DCV<->ACV, ACV<->DCI, DCI<->ACI, current<->voltage/resistance, Ω<->CONT/DIODE, CAP<->Freq<->Ω4WR, etc.
  - full 595 and HY3131 burst sequences tied to `FM_UpdateConfig`.
- Within a mode: range change up/down, manual<->auto, especially Ω 2WR (in the capture the 595 did not change with range
  - confirm) and modes with intermediate bytes (ACV 0x07->0x04->0x00, DCI 0x06->0x1e, ACI 0x00->0x06->0x1e, CAP
  0x04->0x02, Ω 4WR 0x04->0x02, DIODE 0x02->0x03->0x02).
- Disputed: CONT/DIODE - the actual `cfg_type` and why settled 595 = 0x02 when TBH1->0 is computed for type7/8.

**Format of a useful capture for each item:** `FM_UpdateConfig(m_eDMMFunc,range,rate,realfunc,bmaincfg,autorange)` + all
writes to `/dev/sn74ahc_ctl` (byte, order) + the full HY3131 burst 26x`[reg<<1,val]` in write order + a settled mark;
the original strace/fd log is preferred.

## 9. Limitations and TODO

- The semantics of `cfg_type`/some fields of `structFuncConfig` and of the flags `this[+72]/[+92]/[+96]` were
  reconstructed from behavior but are not formally tied to the source (`FunctionManage`/JNI) - a trace of the calling
  code is required for a 1:1 map "UI mode -> cfg_type/fields".
- The bit-level detail of the type4/type5 patches (buf[11]) and of the branches with `patch528e4[cfg[+16]]` at
  non-standard indices needs verification against captures.
- `range` indexing in selectors/tables >6 (CAP r7 etc.) and the use of `cfg+4` as an alternative index - confirm.
- The electrical semantics of Q0-Q7 and safe states/transitions are **not established**. Any 595 actuation only after
  hardware confirmation.
