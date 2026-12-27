# The LCD panel on the DM858

**The DM858's 7-inch 1024x600 panel is driven by a Jadard JD9365DA-H3. Its colour enhancement - switched on by the
panel's factory OTP, and left on by the stock firmware - bent the grey scale: the near-blacks lifted to 7 times black,
the greys from 128 to 188 getting darker as they get lighter, the top five levels dimmer than level 250, and a fine
dither on the greys. The panel driver turns it off (page 3 `R01h` = `00h`). What is left is the panel's factory gamma -
which the panel reloads from its OTP at every sleep-out, over whatever the driver writes - and its very blue white
(11,200 K): the display controller's gamma table, loaded at boot from the device tree, puts every grey on gamma 2.2
(within 3 % from grey 16 up) and in the colour of the panel's white, at its full 311 cd/m2. Tables for D65 (white 174
cd/m2) and 7500 K (188 cd/m2) are measured too and kept beside it, one switch away.** Every figure below was measured on
2026-12-11 on one DM858 booted from RAM over FEL (mainline Linux 6.12, the test image of
[`src/kernel/sunxi/test-image.sh`](../../src/kernel/sunxi/test-image.sh)), with the instrument and the method described
first.

## The panel

- **Controller:** Jadard JD9365DA-H3 - [datasheet](../datasheet/Jadard_JD9365DA-H3_Datasheet_V0.01.pdf) (the standard
  DCS commands, the gamma structure in section 8) and [user guide](../datasheet/Jadard_JD9365DA-H3_User_Guide_V0.00.pdf)
  (the register pages 0 to 4). 4 DSI lanes, RGB888, 1024x600 at 79.75 Hz; the link and the timings are in
  [dm858-display.md](../dm858-display.md).
- **Glass:** normally black (page 1 `R37h` REV_Panel = 0), zig-zag inversion (`R37h` = `59h`: ENZ = 01, Z_line = 1;
  `R38h` = `05h`, RGB_JDT = zig-zag).
- **Backlight:** the SoC's PWM0, `/sys/class/backlight/backlight`, level 9 of 10 (90 % duty) in normal use;
  `bl_power` = 4 switches it off.
- **Setup:** the stock loader's register sequence (`src/kernel/sunxi/patches/0002-panel-jd9365.patch`) plus one entry of
  ours, colour enhancement off.

## The instrument and its calibration

- **Colorimeter:** Datacolor SpyderX Elite (USB `085c:0a00`), read with ArgyllCMS 3.3.0 `spotread -e -y e` (`-y e`:
  the SpyderX's "Standard LED" display type). spotread reports CIE XYZ; Y is the luminance in cd/m2.
- **Dark calibration:** the SpyderX takes one when spotread starts and when spotread asks again (it did 26 minutes
  after the last reading). The first was made with the lens cap on. The later ones were made with the sensor on the
  screen and the backlight off (`echo 4 > /sys/class/backlight/backlight/bl_power`, back to 0 after): no light
  reaches the sensor then. Checked against the capped calibration on the same patches:

  | Patch | Capped calibration | Backlight-off calibration |
  | ---: | ---: | ---: |
  | grey 0 | 0.275 | 0.275 |
  | grey 4 | 1.89 | 1.96 |
  | grey 8 | 2.33 | 2.35 |
  | grey 16 | 3.01 | 3.04 |
  | grey 128 | 32.13 | 32.39 |
  | grey 255 | 267.12 | 267.01 |

  One backlight-off calibration made while the app was running read black as 0.000 afterwards (the backlight was
  probably not off yet): stop the app, show black, switch the backlight off, then calibrate.
- **Placement:** the SpyderX hangs on the middle of the screen, the meter upright, room light as it is (the sensor's
  baffle sits on the glass).
- **A calibration in the middle of a run:** spotread may then take the reading it was asked for by itself, right after
  calibrating - of the dark screen. Drop any result that comes without being asked for and read again; otherwise
  every later reading is the previous patch's.

## How a curve is measured

1. The app is stopped; a small DRM program takes the screen (a dumb buffer on the CRTC) and fills it with one colour
   per line it reads from a FIFO, `R G B` (0-255).
2. For each grey level: fill the screen, wait 1.6-2 s, take one spotread reading. The first reading after the program
   starts can show the previous frame: it is repeated.
3. The display controller's gamma table is off (TCON-LCD0 `GCTL` = `0x80000000`) unless a table says otherwise.
4. Panel register changes go in through the panel driver's tuning parameters (below), then the panel is powered down
   and up: with the app stopped, the framebuffer console's blank and unblank do that
   (`echo 4 > /sys/class/graphics/fb0/blank; echo 0 > /sys/class/graphics/fb0/blank`).

The gamma 2.2 column of every table is `black + (white - black) * (grey / 255)^2.2`, with the black and the white of
the same curve.

## The stock panel setup

The grey scale as the stock firmware leaves the panel (and as this driver did before the fix), full screen, cd/m2:

| Grey | Measured | Gamma 2.2 |
| ---: | ---: | ---: |
| 0 | 0.28 | 0.28 |
| 1 | 0.55 | 0.28 |
| 2 | 0.91 | 0.28 |
| 3 | 1.34 | 0.29 |
| 4 | 1.89 | 0.30 |
| 8 | 2.33 | 0.41 |
| 16 | 3.01 | 0.88 |
| 32 | 4.31 | 3.05 |
| 64 | 7.09 | 13.02 |
| 96 | 16.26 | 31.38 |
| 128 | 32.13 | 58.85 |
| 144 | 29.56 | 76.18 |
| 160 | 27.09 | 95.98 |
| 176 | 24.61 | 118.31 |
| 188 | 22.78 | 136.74 |
| 190 | 25.45 | 139.95 |
| 192 | 28.37 | 143.21 |
| 208 | 67.06 | 170.73 |
| 224 | 148.12 | 200.91 |
| 240 | 256.06 | 233.80 |
| 250 | 299.54 | 255.74 |
| 252 | 292.56 | 260.26 |
| 254 | 276.27 | 264.82 |
| 255 | 267.12 | 267.12 |

- **Near-blacks lifted:** grey 4 is 7 times black, grey 16 3.4 times gamma 2.2; the dark UI looks washed out.
- **Not monotonic:** from 128 to 188 the greys get darker as the level rises (32.1 down to 22.8), and 251 to 255 are
  dimmer than 250. A UI grey of 200 (light text) comes out at 43.8 cd/m2, a sixth of white.
- **Dithered:** above 190 a level that is not a multiple of 4 measures the mean of the multiples of 4 around it - the
  panel mixes them in a fine pattern, which shows as dots where neighbouring levels differ by 10-30 %:

  | Grey | Measured | Mean of grey - 2 and grey + 2 |
  | ---: | ---: | ---: |
  | 194 | 31.61 | 31.71 |
  | 198 | 39.32 | 39.45 |
  | 202 | 48.86 | 48.96 |
  | 206 | 60.47 | 60.57 |
  | 210 | 74.95 | 75.02 |
  | 214 | 92.45 | 92.50 |
  | 218 | 112.96 | 112.96 |

- **No content-adaptive dimming:** a 300 px square on a grey-64 screen follows the full-screen curve (the same dip),
  and grey 160 in the square reads 25.83, 26.27 and 26.06 cd/m2 on a black, a white and a grey-64 surround:

  | Grey | Full screen | 300 px square on grey 64 |
  | ---: | ---: | ---: |
  | 0 | 0.28 | 0.25 |
  | 64 | 7.09 | 6.89 |
  | 128 | 32.13 | 30.90 |
  | 176 | 24.61 | 23.46 |
  | 192 | 28.37 | 26.95 |
  | 224 | 148.12 | 142.18 |
  | 255 | 267.12 | 259.74 |

- **Colour:** white x 0.2637, y 0.2937 (about 11,200 K, very blue); red Y 38.0 (x 0.526, y 0.324), green Y 181.2
  (0.334, 0.597), blue Y 46.8 (0.156, 0.096). Contrast 970:1.
- **The display controller is not involved:** TCON-LCD0 has its gamma table and its dither (`FRM_CTL`, `0x10`) off,
  on the stock as on ours (the stock's registers: [dm858-stock-disp.md](../dm858-stock-disp.md)).

## Finding the cause

The chip's image processing sits on page 3: colour enhancement (CE, `R00h`-`R2Ah`), digital gamma (DGC, `R2Bh`-`R77h`)
with its dithering (`R2Dh` bit 4, DTR_EN, on by default). Each switched off in turn, written before sleep-out:

| Setup | Registers | Grey 4 | Grey 128 | Grey 160 | Grey 192 | Grey 255 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| as set up | - | 1.96 | 32.32 | 27.22 | 28.35 | 267.02 |
| dithering off | `3:2D=01` | 1.96 | 32.30 | 27.17 | 28.33 | 266.93 |
| digital gamma off | `3:2B=00` | 1.94 | 32.32 | 27.19 | 28.33 | 267.18 |
| CE off | `3:01=00 3:02=00` | 0.57 | 39.19 | 76.49 | 143.09 | 310.95 |
| all three off | all of the above | 0.57 | 39.21 | 76.56 | 143.23 | 311.13 |
| CE `R02h` only | `3:02=00` | 1.94 | - | - | - | - |
| CE `R01h` only | `3:01=00` | 0.60 | 39.19 | - | 143.13 | 311.78 |

`R01h` (CE_CTRL1: CE_EDG_MODE, CE_SAT_MODE - edge and saturation enhancement) is the switch. Its reset value is
`00h`, but `R00h` resets to `01h`, CE_OTP_ROM_VLD: "reload the CE registers from OTP or internal ROM" - the panel's
factory content turns the enhancement on, and the stock sequence never writes page 3 `R01h`. Dithering and the digital
gamma are off already (written again after sleep-out, below: no change either).

With CE off the dark end follows a smooth curve - greys 1, 2 and 3 read 0.34, 0.39, 0.48, below the straight line
from grey 0 to grey 4 (0.36, 0.44, 0.52) - so the dither came with the enhancement.

**Reading registers back does not work.** The mainline DSI host reads its receive register as soon as the instruction
sequence ends, before the panel's answer is in: every read returns `00h` (the panel's ID too). Read in the video's
blanking and waiting for the receive flag (as the panel's watch does, [dm858-display.md](../dm858-display.md)), the
panel answers every address with a one-byte response (data type `21h`), but whatever page is selected: `00h` reads
`2Dh` and `02h` reads `11h` on pages 0 to 4 alike, a dozen addresses answer `01h`, `04h` or `88h`, and the rest -
the ID, the power mode, the registers the table writes - `00h`. Only the sleep state shows (`11h` answers `01h` awake
and `00h` asleep, `0Ah` the other way round, `00h` and `10h`); locking the pages or display-off change no answer. Every
finding here rests on measured light.

## The analog gamma does not take our values

The JD9365's analog gamma is 19 taps per polarity, one for each of the greys 0, 4, 8, 12, 20, 28, 44, 64, 96, 128,
159, 191, 211, 227, 235, 243, 247, 251 and 255 (page 1 `R5Dh`-`R6Fh` positive and `R70h`-`R82h` negative, tap 255
first), each a 7-bit selector n on a 360-step ladder from VGSP to VGMP: `V = VGSP + (base - 128 + n) / 360 * (VGMP -
VGSP)` (datasheet 8.2.1; base 128 for the greys 0-12, 144 for 20-28, 172 for 44-64, 224 for 96, 244 for 128, 264 for
159, 316 for 191-211, 344 for 227-235, 360 for 243-255). The stock values make a sensible, monotonic ladder from 0 V
(grey 0) to 4.28 V (grey 255), with VGMP 4.325 V (`R17h`/`R18h` = `0B1h`), VGSP 0 V (`R19h` = 0) and VCOM -1.90 V
(`R00h`/`R01h` = `0A0h`). A set of taps computed for gamma 2.2 from the CE-off curve was tried every way the panel
allows, with CE off:

| Taps, written how | Grey 0 | Grey 8 | Grey 128 | Grey 255 |
| --- | ---: | ---: | ---: | ---: |
| stock, in the table (reference) | 0.28 | 0.98 | 39.64 | 311.44 |
| computed, in the table instead of the stock's | 0.28 | 0.98 | 39.49 | 311.35 |
| stock, written again after sleep-out | 0.28 | 0.98 | 39.39 | 311.31 |
| computed, written after sleep-out | 0.28 | 0.96 | 39.26 | 311.19 |
| VGMP 4.325 to 3.91 V (`R18h` = `90h`), after sleep-out | 0.28 | - | 39.42 | 311.21 |
| VCOM -1.90 to -1.42 V (`R01h`, `R04h` = `70h`), after sleep-out | 0.28 | - | 39.40 | 311.32 |
| tap 128 at its maximum (`R66h`, `R79h` = `7Fh`), after sleep-out | 0.28 | - | 39.37 | 311.14 |
| the same tap, then a second sleep-in and sleep-out | 0.28 | - | 39.64 | 311.84 |
| VGMP 3.91 V, then a second sleep-in and sleep-out | - | - | 39.74 | 311.47 |
| stock, written a second time after the table, before sleep-out | 0.55 | 3.99 | 4.77 | 272.36 |

None of the values reaches the light. The user guide says why for the table's writes: at sleep-out the chip reloads
its OTP (RECh bit 2, OTP_LOAD_DISABLE, is 0: "enable auto reload OTP value after SLPOUT"), and the measurements say
the power and gamma circuits take their settings only during the sleep-out sequence. So the curve is the panel maker's
factory gamma, and the stock's page 1 power, VCOM and gamma values never reach the panel. Writing the gamma
registers a second time before sleep-out breaks the curve whatever the values (last row): the table must write them
once, as the stock does.

OTP_LOAD_DISABLE would let the table's values through, but it sits in RECh next to OTP_AUTO_PROG (bit 0), which
programs the OTP - permanently. Nothing here writes RECh or any other OTP register.

## The fix

1. **Colour enhancement off** - page 3 `R01h` = `00h`, in the driver's table after the stock's page 3 write (`R98h`),
   before sleep-out.
2. **The display controller's gamma table, at boot** - TCON-LCD0's table, 256 words at `0x01C71400` (`R << 16 | G << 8
   | B`, the output for each input level), enabled by bit 30 of `GCTL` (`0x01C71000`).
   `src/kernel/sunxi/patches/0020-sun4i-tcon-gamma-table.patch` loads it at probe from the TCON node's
   `allwinner,gamma-table` property in the board DTS, while the gamma is still off, and turns it on; the rest of the
   driver only touches the other bits of `GCTL`, so it stays on through blanking. `src/kernel/sunxi/panel/gamma.py`
   computes the tables from the measurements in `src/kernel/sunxi/panel/measurements.json` and writes them into the DTS
   (`gamma.py --write src/kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts`): the one in use as the property, the D65 and 7500
   K ones in comments beside it. `gamma.py WHITE` prints one table and what it predicts.

### Gamma 2.2

The CE-off curve the table is computed from (the panel as the driver now sets it up, gamma table off), cd/m2:

| Grey | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 8 | 10 | 12 | 14 | 16 | 18 | 20 | 24 | 28 | 32 | 36 | 40 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Y | 0.28 | 0.34 | 0.39 | 0.48 | 0.60 | 0.66 | 0.76 | 0.96 | 1.19 | 1.41 | 1.67 | 1.94 | 2.24 | 2.56 | 3.22 | 3.95 | 4.70 | 5.52 | 6.34 |

| Grey | 44 | 48 | 56 | 64 | 72 | 80 | 88 | 96 | 104 | 112 | 120 | 128 | 136 | 144 | 152 | 159 | 168 | 176 | 184 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Y | 7.21 | 8.08 | 9.88 | 11.77 | 13.92 | 16.20 | 18.82 | 21.85 | 25.27 | 29.17 | 33.60 | 39.07 | 45.94 | 55.00 | 65.15 | 74.96 | 90.45 | 105.53 | 123.44 |

| Grey | 191 | 196 | 201 | 206 | 211 | 215 | 219 | 223 | 227 | 231 | 235 | 239 | 243 | 245 | 247 | 249 | 251 | 253 | 255 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Y | 140.35 | 153.50 | 167.78 | 182.15 | 197.79 | 210.80 | 223.91 | 236.97 | 249.86 | 262.36 | 274.87 | 286.58 | 294.58 | 299.34 | 301.61 | 305.68 | 308.17 | 309.90 | 311.29 |

A first table, greys only, at the panel's own white, against the stock setup and CE off alone (the driver's CE-off
setup booted on its own, then the table loaded):

| Grey | Stock setup | CE off | CE off + gamma table | Gamma 2.2 | Error |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 0.28 | 0.28 | 0.28 | 0.28 | +0.0 % |
| 2 | 0.91 | 0.41 | 0.28 | 0.28 | -2.6 % |
| 4 | 1.89 | 0.60 | 0.28 | 0.31 | -10.8 % |
| 8 | 2.33 | 0.98 | 0.39 | 0.43 | -9.5 % |
| 12 | 2.67 | 1.44 | 0.69 | 0.65 | +5.9 % |
| 16 | 3.01 | 1.99 | 0.98 | 0.98 | +0.5 % |
| 24 | 3.67 | 3.29 | 1.96 | 1.99 | -1.4 % |
| 32 | 4.31 | 4.82 | 3.63 | 3.51 | +3.5 % |
| 64 | 7.09 | 12.00 | 15.22 | 15.13 | +0.5 % |
| 80 | 10.81 | 16.49 | 24.68 | 24.55 | +0.5 % |
| 96 | 16.26 | 22.22 | 36.38 | 36.53 | -0.4 % |
| 112 | 24.36 | 29.63 | 51.98 | 51.17 | +1.6 % |
| 128 | 32.13 | 39.64 | 68.46 | 68.55 | -0.1 % |
| 144 | 29.56 | 55.63 | 89.24 | 88.75 | +0.6 % |
| 160 | 27.09 | 77.17 | 112.74 | 111.83 | +0.8 % |
| 176 | 24.61 | 106.37 | 138.43 | 137.85 | +0.4 % |
| 192 | 28.37 | 143.91 | 168.30 | 166.88 | +0.9 % |
| 200 | 43.84 | 165.70 | 182.72 | 182.53 | +0.1 % |
| 208 | 67.06 | 188.97 | 198.24 | 198.96 | -0.4 % |
| 224 | 148.12 | 240.77 | 234.25 | 234.14 | +0.0 % |
| 240 | 256.06 | 289.49 | 272.18 | 272.47 | -0.1 % |
| 248 | 291.23 | 304.04 | 292.19 | 292.83 | -0.2 % |
| 255 | 267.12 | 311.44 | 311.31 | 311.31 | +0.0 % |

The darkest errors are hundredths of a cd/m2 (grey 4: 0.28 for 0.31). Contrast rises from 970:1 to 1130:1. Colour
with CE off and this table: white Y 311.2 (x 0.2641, y 0.2956), red 44.1 (0.5264, 0.3246), green 214.6 (0.3343,
0.5978), blue 54.2 (0.1560, 0.0960) - the primaries keep their chromaticity and gain about 16 %, like white. Grey 128
is x 0.2598, y 0.2829: the mid greys are bluer than white.

### The white point

The panel's white, x 0.2641, y 0.2956, is about 11,200 K and below the daylight line. Its red is weak (Y 44 of 311,
x 0.526), so a neutral white is made by turning green and blue down, and that costs light. Each channel was measured on
its own (red, green and blue ramps, 16 levels each, XYZ) with CE off and the gamma table off:

- **Each channel keeps its colour:** red x 0.532, y 0.330 at level 32 and 0.529, 0.325 at 255; green 0.334, 0.598 and
  0.335, 0.599; blue 0.155, 0.095 and 0.156, 0.096.
- **The channels add:** the greys predicted from the three ramps against the greys measured, Y and x, y:

  | Grey | Measured | From the channels |
  | ---: | --- | --- |
  | 64 | 11.77 (0.2588, 0.2811) | 11.73 (0.2595, 0.2824) |
  | 128 | 39.07 (0.2593, 0.2812) | 38.51 (0.2596, 0.2823) |
  | 192 | 142.96 (0.2608, 0.2864) | 142.17 (0.2611, 0.2869) |
  | 255 | 311.25 (0.2639, 0.2954) | 311.95 (0.2638, 0.2951) |

- **The cost:** the brightest white the channels make at each white point:

  | White point | White, cd/m2 |
  | --- | ---: |
  | panel's own (11,200 K) | 311 |
  | 9300 K (x 0.2848, y 0.2932) | 196 |
  | 7500 K (x 0.2990, y 0.3149) | 190 |
  | D65 (x 0.3127, y 0.3290) | 175 |

**Three tables, all measured.** For a white point the channel scales are solved for the highest luminance at that
chromaticity; for each grey and channel the table takes the panel level where that channel's amount is its scale times
(grey / 255)^2.2 (the amount is the projection of the channel's XYZ on its full-drive XYZ, between the measured levels
shaped like the fine grey curve). For the panel's own white every scale is 1: the white stays as it is and the greys
take its colour - with one table for all three channels, grey 128 was x 0.2598, y 0.2829, bluer than the white. The
first table aimed at D65 measured 0.0013 and 0.0010 low in x and y, so the D65 and 7500 K aims are that much higher.
Each table was loaded and measured:

| Table | Channel scales r, g, b | Levels used r, g, b | White Y | White x, y | Contrast |
| --- | --- | --- | ---: | --- | ---: |
| the panel's own white (in use) | 1, 1, 1 | 213, 210, 213 | 310.8 | 0.2638, 0.2950 | 1130:1 |
| 7500 K (D75: x 0.2990, y 0.3149) | 1, 0.554, 0.461 | 213, 187, 182 | 188.0 | 0.2996, 0.3154 | 680:1 |
| D65 (x 0.3127, y 0.3290) | 1, 0.511, 0.366 | 213, 185, 176 | 173.8 | 0.3126, 0.3282 | 630:1 |

The panel's own white (in use):

| Grey | Y | Gamma 2.2 | x | y |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0.28 | 0.28 | 0.2391 | 0.2435 |
| 16 | 0.96 | 0.98 | 0.2547 | 0.2724 |
| 32 | 3.47 | 3.50 | 0.2623 | 0.2913 |
| 64 | 15.31 | 15.11 | 0.2637 | 0.2950 |
| 96 | 37.06 | 36.48 | 0.2627 | 0.2932 |
| 128 | 69.74 | 68.45 | 0.2640 | 0.2949 |
| 160 | 113.31 | 111.66 | 0.2634 | 0.2948 |
| 192 | 167.34 | 166.63 | 0.2633 | 0.2943 |
| 224 | 234.28 | 233.79 | 0.2636 | 0.2948 |
| 255 | 310.84 | 310.84 | 0.2638 | 0.2950 |

Primaries: red Y 44.0 (x 0.5263, y 0.3244), green 214.2 (0.3342, 0.5976), blue 54.2 (0.1559, 0.0958).

7500 K:

| Grey | Y | Gamma 2.2 | x | y |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0.28 | 0.28 | 0.2391 | 0.2435 |
| 16 | 0.70 | 0.70 | 0.2688 | 0.2822 |
| 32 | 2.21 | 2.23 | 0.2899 | 0.3040 |
| 64 | 9.19 | 9.24 | 0.2976 | 0.3128 |
| 96 | 22.41 | 22.15 | 0.2988 | 0.3153 |
| 128 | 42.08 | 41.47 | 0.2986 | 0.3133 |
| 160 | 68.43 | 67.59 | 0.2986 | 0.3147 |
| 192 | 101.39 | 100.81 | 0.2986 | 0.3143 |
| 224 | 141.21 | 141.39 | 0.2989 | 0.3137 |
| 255 | 187.96 | 187.96 | 0.2996 | 0.3154 |

Primaries: red Y 44.0 (x 0.5262, y 0.3245), green 118.4 (0.3337, 0.5965), blue 24.7 (0.1560, 0.0954).

D65, loaded at boot:

| Grey | Y | Gamma 2.2 | x | y |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0.28 | 0.28 | 0.2391 | 0.2435 |
| 16 | 0.68 | 0.67 | 0.2781 | 0.2918 |
| 32 | 2.06 | 2.08 | 0.2996 | 0.3102 |
| 64 | 8.58 | 8.57 | 0.3100 | 0.3255 |
| 96 | 20.67 | 20.51 | 0.3114 | 0.3275 |
| 128 | 38.92 | 38.38 | 0.3126 | 0.3280 |
| 160 | 63.29 | 62.53 | 0.3120 | 0.3285 |
| 192 | 93.98 | 93.25 | 0.3118 | 0.3279 |
| 224 | 131.66 | 130.78 | 0.3116 | 0.3274 |
| 255 | 173.85 | 173.85 | 0.3126 | 0.3282 |

Primaries: red Y 44.1 (x 0.5263, y 0.3245), green 108.8 (0.3337, 0.5965), blue 19.8 (0.1561, 0.0955).

The darkest greys lean blue in every table because the panel's black does (x 0.239, y 0.244): no table makes black
itself neutral. Repeat readings of the D65 white agree within 0.0002 in x and y and 0.2 cd/m2.

**In use: the panel's own white.** It keeps all of the panel's light and contrast; D65 and 7500 K give a neutral white
at 56 % and 60 % of it. Booted from the device tree, the table in use measured grey 64 at 15.47 cd/m2 (x 0.2639,
y 0.2956), grey 128 at 70.31 (0.2643, 0.2957) and white at 311.5 (0.2641, 0.2957).

**Switching** to another table: set `IN_USE` in `src/kernel/sunxi/panel/gamma.py` (`native`, `7500k` or `d65`), run
`gamma.py --write src/kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts` and rebuild the DTB - or move the comment markers in
the DTS by hand: all three tables are there.

## The driver's tuning parameters

For measurements like these the panel driver takes two module parameters; they apply at the next power-up of the panel
and live in the panel's registers only, until its next reset:

- `skip` - table writes not sent: `echo "3:01" > /sys/module/panel_rigol_jd9365/parameters/skip` brings back the stock
  setup (CE on); ranges work: `1:5d-82`.
- `regs` - register values written after sleep-out, once the OTP reload is done: `echo "3:2b=01" >
  /sys/module/panel_rigol_jd9365/parameters/regs`; a list of values sets consecutive registers (`3:30=3f,00,...`).
  Page 3 takes them; page 1 does not (above).

Both are `page:register` in hex. `regs` accepts only the VCOM (page 1 `R00h`, `R01h`, `R03h`, `R04h`), gamma reference
(`R17h`-`R1Ch`), analog gamma (`R5Dh`-`R82h`), colour enhancement and digital gamma registers (page 3 `R00h`-`R77h`):
the OTP programming registers (`E9h`-`EFh` on every page) and the OTP blocks cannot be reached.

## Open

- **The analog gamma** stays the panel maker's: OTP_LOAD_DISABLE is not set (above), and it is not needed. The table
  already puts every grey on gamma 2.2; a tuned analog gamma would only give finer steps in the darkest greys (the
  panel's first step, 0.28 to 0.34 cd/m2, is coarser than gamma 2.2 wants there), and it cannot move the white point,
  which takes a scale per channel.
- **Other units.** The table comes from this unit's measurements; panels of the same type should be close. To check
  one: measure it the same way, put the readings into `measurements.json`, run `gamma.py --write`.
