# DM858: stock action scheme for the modes caught in the capture (strace 2026-11-20)

What the stock's `blueDamsel` wrote for each function and range caught in the capture, step by step: the HY3131's
registers, then the relay byte. A record, reconstructed from the strace as well as it goes: a burst may belong to the
neighbouring event, some sets are incomplete, and values filled in from the nearest row of the stock's tables are marked
`*`. The names of the 2-wire ranges are as called out during the capture, one range behind the index (2 is 10 kΩ, 6 is
50 MΩ). The same events in one table: [dm858-595-hy3131-pairs-observed.md](dm858-595-hy3131-pairs-observed.md); the full
rows as the binary has them: [dm858-blueDamsel-re.md](dm858-blueDamsel-re.md); what OpenDM858 writes:
[dm858-595-map.md](dm858-595-map.md).

## General order (stock, RE `CRIGOL_ADC_UpdateConfig`/`ADCInitial`/`Switch595`)
For each configuration change:
1. **HY3131** - write the 52-byte config (26 `{reg,value}` pairs) through `ADCInitial`: **26 separate 2-byte SPI
   writes** `[reg<<1, value]` in register order `14 1e 1f 20 21 22 23 24 25 26 27 28 29 2a 2b 2c 2d 2e 2f 30 31 32 33 34
   35 36` (SPI mode 0, 8 bits, 1 MHz; stock `/dev/spidev3.0`, 6.12 `/dev/spidev0.0`).
2. **595** - if the computed mode byte differs from the cached `m_595Mode`, latch the byte into the 595 (`write(fd,
   &byte, 1)` / equivalent bit-bang). If the byte is unchanged, there is no write.
   - Bit-bang: **MSB-first** over bits `b7..b0` on SER, one SRCLK clock per bit, then an RCLK pulse. Mapping
     **`Qn=bn`**. Pins: PE8=RCLK(GPIO136), PE9=SER(GPIO137), PE10=SRCLK(GPIO138).
   - In stock, the decision to write or not was made from the `m_595Mode` cache; the hardware latch is unreadable.

## Ω 2WR, range 2 (1 kΩ reported)
- **FM_UpdateConfig:** `4,2,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (byte did not change in the capture; settled per Ω 2WR mode)
- **HY3131 source:** observed std 20, diff 1/20; match @0x52e9c r1
- **Filled in from @0x52e9c r1:** regs ['2a', '2d', '31'] (marked `*` because they were missing from the burst)
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2020 21cf 2216 2390 2485 2510 2600 2755 2800 2900 2a00* 2b00 2c00 2d60* 2e00 2f94 3080 31d2* 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR, range 3 (10 kΩ)
- **FM_UpdateConfig:** `4,3,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed
- **HY3131 source:** observed; same nearest burst as for r2 (window attribution); std 20; match @0x52e9c r1
- **Filled in from @0x52e9c r1:** regs ['2a', '2d', '31'] (marked `*` because they were missing from the burst)
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2020 21cf 2216 2390 2485 2510 2600 2755 2800 2900 2a00* 2b00 2c00 2d60* 2e00 2f94 3080 31d2* 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR, range 4 (100 kΩ)
- **FM_UpdateConfig:** `4,4,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed
- **HY3131 source:** observed std 17, incomplete; no match with base found (comp<20); match none
- **Missing (absent from burst and base):** ['20', '23', '28', '2a', '2b', '2e', '34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20?? 21cf 2216 23?? 2485 2520 2600 2755 28?? 2900 2a?? 2b?? 2c00 2d00 2e?? 2f94 3080 31d2 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR, range 5 (1 MΩ)
- **FM_UpdateConfig:** `4,5,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed
- **HY3131 source:** observed std 18, incomplete; no match with base found; match none
- **Missing (absent from burst and base):** ['24', '26', '27', '2f', '33', '34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2216 2393 24?? 2500 26?? 27?? 2855 2900 2a00 2b08 2c00 2d00 2e80 2f?? 3080 31d0 323c 33??
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR, range 6 (10 MΩ, observed)
- **FM_UpdateConfig:** `4,6,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (0x07@36142 belongs to the next transition, DCV r3)
- **HY3131 source:** observed std 23, diff 1/23; match @0x528ec r5
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2060 2100 2202 2388 2401 2501 2600 2755 2831 2900 2a22 2b00 2c00 2d09 2e28 2fa0 3080 31c7 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## DCV manual, range 3 (100 V)
- **FM_UpdateConfig:** `0,3,2,0,1,0`
- **595 settled:** `0x07` (b7..b0=`00000111`, Q=1: Q2, Q1, Q0, SER MSB-first: `0,0,0,0,0,1,1,1`)
- **595 note:** settled 0x07
- **HY3131 source:** observed; nearest burst before FM (window attribution), std 23, diff 1/23; match @0x528ec r5
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2060 2100 2202 2388 2401 2501 2600 2755 2831 2900 2a22 2b00 2c00 2d09 2e28 2fa0 3080 31c7 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x07` -> `Qn=bn`: Q2, Q1, Q0; SER sequence `0,0,0,0,0,1,1,1`.

## DCV Auto (entry via r0)
- **FM_UpdateConfig:** `0,0,2,0,1,1`
- **595 settled:** `0x03` (b7..b0=`00000011`, Q=1: Q1, Q0, SER MSB-first: `0,0,0,0,0,0,1,1`)
- **595 note:** settled 0x03
- **HY3131 source:** observed std 23, diff 1/23; match @0x528ec r2
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2060 2100 2202 238c 2435 2501 2600 2755 2831 2900 2a00 2b00 2c00 2d00 2e08 2f81 3080 31c7 323c 3360
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x03` -> `Qn=bn`: Q1, Q0; SER sequence `0,0,0,0,0,0,1,1`.

## CONT
- **FM_UpdateConfig:** `7,0,2,7,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** settled 0x02 (0x07 later - transition to ACV)
- **HY3131 source:** observed std 23, diff 1/23; match @0x52d30 r6
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2200 2393 2485 2520 2600 2755 2800 2900 2a00 2b40 2c60 2d00 2e44 2f94 3080 31d3 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## ACV manual, range 4 (750 V)
- **FM_UpdateConfig:** `1,4,2,1,1,0`
- **595 settled:** `0x04` (b7..b0=`00000100`, Q=1: Q2, SER MSB-first: `0,0,0,0,0,1,0,0`)
- **595 note:** transition 0x07->0x04, settled 0x04
- **HY3131 source:** observed std 26, diff 1/26 (reg 29: e0 observed vs f8 base); match @0x52a58 r4
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29e0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c
  3400 3550 360c`
- **Step 2 (595, on mode change):** latch `0x04` -> `Qn=bn`: Q2; SER sequence `0,0,0,0,0,1,0,0`.

## ACV Auto (entry via r0)
- **FM_UpdateConfig:** `1,0,2,1,1,1`
- **595 settled:** `0x00` (b7..b0=`00000000`, Q=1: -, SER MSB-first: `0,0,0,0,0,0,0,0`)
- **595 note:** settled 0x00
- **HY3131 source:** observed std 23, diff 1/23; match @0x52a58 r0
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2207 2303 2452 25d0 26b0 2795 2811 29e0 2a00 2b00 2c00 2d00 2e08 2f91 3080 31c7 323a 3328
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x00` -> `Qn=bn`: -; SER sequence `0,0,0,0,0,0,0,0`.

## DCI manual, range 5 (DM858E 3A)
- **FM_UpdateConfig:** `2,5,2,2,1,0`
- **595 settled:** `0x06` (b7..b0=`00000110`, Q=1: Q2, Q1, SER MSB-first: `0,0,0,0,0,1,1,0`)
- **595 note:** settled 0x06
- **HY3131 source:** observed std 23, diff 1/23 (reg 22: 13 vs 17); match @0x52bc4 r3
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2000 2100 2213 2388 2495 2531 2600 2755 2831 2900 2a00 2b00 2c00 2d00 2e00 2f80 3080 31c7 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x06` -> `Qn=bn`: Q2, Q1; SER sequence `0,0,0,0,0,1,1,0`.

## DCI Auto (entry via r0)
- **FM_UpdateConfig:** `2,0,2,2,1,1`
- **595 settled:** `0x1e` (b7..b0=`00011110`, Q=1: Q4, Q3, Q2, Q1, SER MSB-first: `0,0,0,1,1,1,1,0`)
- **595 note:** settled 0x1e (0x00 later - start of the ACI transition)
- **HY3131 source:** observed std 23, diff 2/23; match @0x52a58 r0
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2811 29f8 2a00 2b00 2c00 2d00 2e08 2f91 3080 31c7 323a 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x1e` -> `Qn=bn`: Q4, Q3, Q2, Q1; SER sequence `0,0,0,1,1,1,1,0`.

## ACI manual, range 5 (observed transition, DM858E)
- **FM_UpdateConfig:** `3,5,2,3,1,0`
- **595 settled:** `0x06` (b7..b0=`00000110`, Q=1: Q2, Q1, SER MSB-first: `0,0,0,0,0,1,1,0`)
- **595 note:** transition 0x00->0x06, settled 0x06
- **HY3131 source:** observed std 23, diff 1/23; match @0x52d30 r3
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2092 21dd 2207 2303 2452 25d0 2690 2725 2811 29e0 2a00 2b00 2c00 2d00 2e00 2f90 3080 31c7 323d 3328
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x06` -> `Qn=bn`: Q2, Q1; SER sequence `0,0,0,0,0,1,1,0`.

## ACI Auto (entry via r0)
- **FM_UpdateConfig:** `3,0,2,3,1,1`
- **595 settled:** `0x1e` (b7..b0=`00011110`, Q=1: Q4, Q3, Q2, Q1, SER MSB-first: `0,0,0,1,1,1,1,0`)
- **595 note:** settled 0x1e (later 0x04->0x02 - transition to CAP)
- **HY3131 source:** observed std 23, diff 1/23; match @0x52bc4 r5
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 2052 21dd 2207 2303 2400 2593 2680 2725 2811 29e0 2a00 2b00 2c00 2d00 2e00 2f90 3080 31c7 323d 3328
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x1e` -> `Qn=bn`: Q4, Q3, Q2, Q1; SER sequence `0,0,0,1,1,1,1,0`.

## CAP manual, range 7 (10 mF)
- **FM_UpdateConfig:** `6,7,0,6,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** transition 0x04->0x02, settled 0x02
- **HY3131 source:** observed std 26, diff 0/26; match @0x52710 r0
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1470 1e00 1f00 2072 21de 22a4 2393 2485 2511 2600 2755 2855 2900 2a80 2b00 2c08 2d00 2e00 2f8e 3080 31c2 323c 332c
  3400 3500 3600`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## CAP Auto (entry via r3)
- **FM_UpdateConfig:** `6,3,0,6,1,1`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (stayed 0x02)
- **HY3131 source:** observed std 26, diff 1/26; match @0x52a58 r4
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29f0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c
  3400 3550 360c`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Freq, range 4 (750 V)
- **FM_UpdateConfig:** `10,4,0,1,1,0`
- **595 settled:** `0x04` (b7..b0=`00000100`, Q=1: Q2, SER MSB-first: `0,0,0,0,0,1,0,0`)
- **595 note:** settled 0x04 (in window)
- **HY3131 source:** observed std 26, diff 1/26 (reg 29: f0 vs f8); match @0x52a58 r4
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2204 2303 2452 2510 26a0 2795 2831 29f0 2a22 2b00 2cd0 2d00 2e28 2fa0 3080 31c7 3238 332c
  3400 3550 360c`
- **Step 2 (595, on mode change):** latch `0x04` -> `Qn=bn`: Q2; SER sequence `0,0,0,0,0,1,0,0`.

## Freq Auto (entry via r2)
- **FM_UpdateConfig:** `10,2,0,1,1,1`
- **595 settled:** `0x00` (b7..b0=`00000000`, Q=1: -, SER MSB-first: `0,0,0,0,0,0,0,0`)
- **595 note:** settled 0x00 (0x04 later - transition to 4WR)
- **HY3131 source:** observed std 26, diff 1/26; match @0x52a58 r1
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2831 29f8 2a22 2b00 2c00 2dd0 2e88 2fa0 309c 31c7 3238 3320
  3400 3550 360c`
- **Step 2 (595, on mode change):** latch `0x00` -> `Qn=bn`: -; SER sequence `0,0,0,0,0,0,0,0`.

## Ω 4WR manual, range 6 (50 MΩ)
- **FM_UpdateConfig:** `5,6,2,5,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** transition 0x04->0x02, settled 0x02
- **HY3131 source:** observed std 26, diff 1/26; match @0x52a58 r1: AC volts', a step of the change. The range's own:
  [dm858-595-hy3131-pairs-observed.md](dm858-595-hy3131-pairs-observed.md#notes-and-ambiguities)
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20f6 21dd 2202 2303 2452 25d0 26b0 2795 2831 29f8 2a22 2b00 2c00 2dd0 2e88 2fa0 309c 31c7 3238 3320
  3400 3550 360c`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 4WR Auto (entry via r3)
- **FM_UpdateConfig:** `5,3,2,5,1,1`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (stayed 0x02)
- **HY3131 source:** observed std 23, diff 1/23; match @0x52e9c r6
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2213 2393 24a7 2520 2600 2755 2800 2900 2a00 2b40 2c60 2d00 2e44 2f94 3080 31d3 3233 3320
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## DIODE
- **FM_UpdateConfig:** `8,0,2,8,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (stayed 0x02)
- **HY3131 source:** observed std 23, diff 0/23; match @0x52e9c r4
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2216 2393 2485 2500 2600 2755 2855 2900 2a00 2b08 2c00 2d00 2e80 2f86 3080 31d0 323c 33a0
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR manual, range 6 (intermediate event 05:24:17, before 2WR Auto)
- **FM_UpdateConfig:** `4,6,0,4,1,0`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (stayed 0x02)
- **HY3131 source:** observed std 23, diff 0/23; event interpretation ambiguous; match @0x52e9c r4
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2216 2393 2485 2500 2600 2755 2855 2900 2a00 2b08 2c00 2d00 2e80 2f86 3080 31d0 323c 33a0
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

## Ω 2WR Auto (entry via r3)
- **FM_UpdateConfig:** `4,3,0,4,1,1`
- **595 settled:** `0x02` (b7..b0=`00000010`, Q=1: Q1, SER MSB-first: `0,0,0,0,0,0,1,0`)
- **595 note:** no 595 write observed (stayed 0x02)
- **HY3131 source:** observed std 23, diff 0/23; match @0x52d30 r5
- **Missing (absent from burst and base):** ['34', '35', '36'] - config incomplete
- **Step 1 (HY3131), 26 writes `[reg<<1, val]` in order:**
  `1400 1e00 1f00 20c0 21cf 2216 2393 2435 2520 2600 2755 2800 2900 2a00 2b40 2c06 2d00 2e44 2f94 3080 31d2 323c 33a0
  34?? 35?? 36??`
- **Step 2 (595, on mode change):** latch `0x02` -> `Qn=bn`: Q1; SER sequence `0,0,0,0,0,0,1,0`.

