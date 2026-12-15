# DM858 protocols, recovered from the stock app

Source: the decompiled `BlueDamsel` APK in `/home/alex/Projects/DM858E/BlueDamsel` (smali). Everything below is what
the smali actually does; guesses and open questions are marked. The Rust implementation lives in
`hal/src/dm858/` and `dmm/`.

## 1. App ↔ hardware daemon (Android-local TCP)

The app does not touch the front end. It sends protobuf requests to a daemon on the same Android system:

| Socket | Port | Direction |
|---|---|---|
| request | `127.0.0.1:9999` (`0x270f`) | app → daemon |
| notification | `127.0.0.1:9998` (`0x270e`) | daemon → app |

- Each message is `ProtoData.DataPack` serialized to protobuf, preceded by a 4-byte **little-endian** length.
- Notification codes have bit `0x8000_0000` set; the app strips it before dispatch.
- `DataPack` fields seen in the smali: `code`, `stat`, `data` (map `int -> ProtoData.Value`).
- `ProtoData.Value` carries string, int, double, float, bool and byte-buffer variants.
- Classes: `com.rigol.bluedamsel.cil.Messager`, `MessageID`, `com.rigol.protodata.ProtoData`.

The `ServiceID` table covers function/range/rate setters, measurement updates
(`UPDATE_MEASURE_DATA = 0x100`, `UPDATE_MEASURE2_DATA = 0x101`), trigger configuration (`0x105`), sensor
configuration (`0x106`), storage, LAN, calibration, and notifications `0x900..0x918`.

**Open:** the complete `.proto` has not been reconstructed. `ProtoData.smali` and its nested message classes are the
source. For the OOS rewrite the cleanest path is to skip this protocol and let the new UI talk to the engine in-process;
a compatibility layer is only needed to run the stock app against OOS.

## 2. Front panel UART (`/dev/ttyS3`)

Recovered from `com.rigol.keyboard.KeyboardManage`, `UartHandle`, `KeyCodeHandle` and `PanelKeyCodeParam`.

- Device: `/dev/ttyS3`, 1 500 000 baud (`0x16e360`), 8 data bits, 1 stop bit, no parity.
- SoC UART: `uart3` at `0x01c28c00` (`1c28c00.serial` on mainline), **PH0/PH1** mux function `uart3` (confirmed by stock debugfs pinmux and live FEL capture; an earlier PG6/PG7 assumption was wrong).
- Frame: **6 bytes**, both directions:

```
 0    1       2      3       4      5
 FA | group | code | event | CRC7 | AF
      \______________________/
        CRC over these 3 bytes
```

- CRC: CRC-7/MMC, polynomial `0x09`, init 0, final right shift by one (`crc7_mmc` in `KeyboardManage`).
- Receive parser: scans for `FA`, requires `AF` at index 5, compares the CRC over bytes 1..=3, then dispatches on
  `group`. The Rust parser (`panel::FrameParser`) does the same and resynchronises one byte at a time.

### Receive groups (`UartGetCodeGroupEnum`)

| group | value | meaning |
|---|---|---|
| `GROUP_KEYCODE` | 1 | key scan code |
| `GROUP_PDPOWER` | 3 | power-delivery status |
| `GROUP_SYSTEM` | 4 | system answer |

There is no group 2.

For group 1 the stock app forms a 16-bit scan code, `getPanelKey(code)` adds `0x4000_0000` and `KEY_STATUS` masks
`0xff00`. The low byte is the key id below; the high byte/`event` is a key status.

**Confirmed on hardware (DM858, stock capture and OpenDM858 FEL):** short press emits two frames with same `group/code`, `event=0x0a` then `event=0x0b` (press, release). Hold/repeat not yet confirmed. OpenDM858 dispatches on `0x0a` only.

### Send groups (`UartSendCodeGroupEnum`)

| group | value | code | event |
|---|---|---|---|
| `GROUP_LED_MODE1` | 1 | LED bit mask byte? | ? |
| `GROUP_LED_MODE2` | 2 | LED id | on/off |
| `GROUP_POWER_CMD` | 3 | `PowerManageEnum` | 0 |
| `GROUP_SYSTEM_CMD` | 4 | `SystemManageEnum` | argument/0 |

`SetLEDEnableByMode1(byte, byte)` sends group 1 with the two bytes as code/event; `SetLEDEnableByMode2(led, on)` sends
group 2 with the LED id and value. Which LEDs the mode-1 mask addresses is open. See "Panel LEDs" below for the confirmed DM858 LED_MODE2 map.

### Keys (`KEY_*`)

| key | value | key | value |
|---|---|---|---|
| DCV | 0x01 | DCI | 0x02 |
| 2WR | 0x03 | CONT | 0x04 |
| 2ND | 0x05 | ACV | 0x06 |
| ACI | 0x07 | CAP | 0x08 |
| FREQ | 0x09 | SHIFT | 0x0a |
| BACK/DOWN | 0x0b | OK | 0x0c |
| TRIG | 0x0d | UTILITY | 0x0e |
| MATH | 0x0f | SAVE | 0x10 |
| MEAS | 0x11 | HELP | 0x12 |
| RUN/HOLD | 0x13 | SINGLE | 0x14 |
| UP | 0x15 | LEFT | 0x16 |
| RIGHT | 0x17 | DOWN | 0x18 |
| AUTO | 0x19 | POWER | 0xff |

Invalid/no key: `0xfe`. Scan code length: 6.

### Panel LEDs (`PanelLedEnum` / `LED_MODE2`)

Stock enum names: `DCV=0, DCI=1, 2WR=2, CONT=3, 2ND=4, ACV=5, ACI=6, CAP=7, FREQ=8, RUN/HOLD=9, SINGLE=10, SHIFT=11, 4WR=12, DIODE=13, PERIOD=14, SENSOR=15`.

**OpenDM858 DM858 hardware map (current panel mode, 1-based IDs):** `0=none, 1=DCV, 2=DCI, 3=2WR, 4=CONT, 5=2ND, 6=ACV, 7=ACI, 8=CAP, 9=FREQ, 10=RUN/HOLD, 11=SINGLE, 12=SHIFT, 13=4WR, 14=DIODE, 15=PERIOD, 16=SENSOR (17 also lights SENSOR)`. `PRESET` LED not observed.

**OpenDM858 behavior:** press dispatch on `event=0x0a` only; release `0x0b` ignored. SHIFT is a toggle (1st press on, 2nd press or function change off). Combos: `Shift+2WR=4WR`, `Shift+CAP=Sensor`, `Shift+CONT=Diode`, `Shift+Freq=Period`, `Shift+2ND=Preset` (action unsupported, no LED). RUN/HOLD LED inverted: on when running, off when hold. SINGLE LED latched while single-armed/held until RUN/HOLD resume or function change.

### System commands (`SystemManageEnum`)

`SET_UPGRADE=1, GET_UPGRADE=2, GET_VERSION=3, SET_POWERMODE_OFF=4, SET_POWERMODE_ON=5, GET_PDSTATUS=6,
SET_POWERNORMAL=7`.

### Power commands (`PowerManageEnum`)

`INFORM=0, DOWN=1, CANCEL=2, RESTART=3`.

The power key, pressed briefly while the meter runs, sends one key frame (`FA 01 FF 0A 69 AF`: the press; no release
was seen) and the MCU switches the meter off 14-20 s later by itself. Answered within that time with `CANCEL`
(`FA 03 02 00 67 AF`), the meter stays on (both seen on the unit). OpenDM858's power menu opens on the frame and
sends `CANCEL` only when the menu is cancelled (its CANCEL, a tap outside it, Back): left alone, or with the app not
running, the MCU's own switch-off stands.

Confirmed on the unit: `RESTART` (`FA 03 03 00 6C AF`) power-cycles the whole meter at once - the power is gone
0.3 s after the frame - and it starts again; `DOWN` (`FA 03 01 00 7A AF`) switches it off into standby (power key
red), and one press starts it. OpenDM858's shutdown sends them (`kernel/sunxi/meter-power.sh`) last: after the app
has stopped, the network is released (Wi-Fi leaves its access point, every link goes down) and everything is on the
eMMC and the USB sticks, which are unmounted.

## 3. Measurement model

### Functions (`ProtoData`, `TYPE_*`)

| function | value | function | value |
|---|---|---|---|
| DCV | 0 | ACV | 1 |
| DCI | 2 | ACI | 3 |
| 2-wire Ω | 4 | 4-wire Ω | 5 |
| CAP | 6 | CONT | 7 |
| DIODE | 8 | PERIOD | 9 |
| FREQ | 10 | SENSOR | 11 |

### Ranges (range index in the request; `-1` = auto)

| function | indices |
|---|---|
| voltage | 0: 100 mV, 1: 1 V, 2: 10 V, 3: 100 V, 4: 750 V, 5: 1000 V |
| current | 0: 100 µA, 1: 1 mA, 2: 10 mA, 3: 100 mA, 4: 1 A, 5: 10 A |
| resistance | 0: 100 Ω, 1: 1 kΩ, 2: 10 kΩ, 3: 100 kΩ, 4: 1 MΩ, 5: 10 MΩ, 6: 100 MΩ |

Capacitance, continuity, diode, period, frequency and sensor also have range indices in the protocol, but their tables
were **not** recovered. `hal/src/dm858/range.rs` returns “unknown” for them instead of inventing values.

### Rate

`S = 0` (slow), `M = 1` (medium), `F = 2` (fast). Readings per second are not in the app; the UI only shows the letter.

### Calculations

`NONE, REL, DB, DBM, MIN, MAX, AVERAGE, TOTAL, PF`, inherited from the DM3058's command set. The DM858 defines its own
math in its User Guide (5.6) and Programming Guide (`CALCulate:SCALe`, `CALCulate:AVERage`), and the engine follows it:

- **REL** (the DM858's Relative): the reading less the relative value, taken from the reading on show when REL goes
  on. A switch of its own beside the calculations, as on the DM858: MIN, MAX, AVERAGE and the limits then take the
  relative readings. It does not combine with dB and dBm (it is in volts; they have their own reference): either turns
  the other off.
- **dBm:** 10 log10(reading^2 / R / 1 mW), R the reference resistance, 2 to 8000 Ω, 600 Ω as the DM858 starts
  (`CALCulate:SCALe:DBM:REFerence`).
- **dB:** the reading's dBm less a dB reference in dBm, -120 to 120, 0 dBm as the DM858 starts
  (`CALCulate:SCALe:DB:REFerence`); with the default it reads as dBm. The DM858 takes it typed; here SET 0 dB in the
  reading card also takes it from the reading on show.
- **MIN, MAX, AVERAGE:** the statistics since the last clear (the DM858's Statistics: maximum, minimum, average, standard
  deviation, count).
- **TOTAL** is not the DM858's (the DM3058's word for all the statistics at once): not offered. **PF** is pass/fail,
  the limit operation: the limit test here (`CALCulate:LIMit`), beside any calculation, not a read-out of its own.

Over SCPI, `CALC:FUNC` keeps the stock's one or the other: `CALC:FUNC REL` is REL with no calculation beside it, any
other turns REL off, and `CALC:FUNC?` answers `REL` for REL alone. `CALC:REL:STAT ON|OFF` puts REL on or off beside the
calculation (`CALC:REL:STAT?` answers 1 or 0); `CALC:REL:REF <value>` gives the relative value, used at once with REL
on, else when it next goes on. `CALC:SCAL:DB:REF` and `CALC:SCAL:DBM:REF` take a value or `MIN`, `MAX` or `DEF`, as the
DM858 does; a value outside the range is refused (-222). The statistics' queries (`CALC:AVER:...?`) answer through REL,
as the readings do.

## 4. SCPI

The stock app has a setting for the SCPI language (`ScpiCmdEnum`):

| language | value |
|---|---|
| Rigol | 0 |
| Agilent 34401A | 1 |
| Fluke 45 | 2 |

`dmm/src/scpi.rs` parses a useful subset of all three: `*IDN?`, `*RST`, `*CLS`, `*OPC?`, `*TRG`, function and range
selection (`FUNC`, `:FUNC`, `MEAS...?`, `CONF...`, `RANG`, `VOLT:DC:RANG`, Fluke `VDC`…), autorange, rate, digits,
trigger source/count, sample count, `READ?`, `FETCh?`, calculations, REL and its reference, the DM858's statistics
(`CALC:AVER`) and dB and dBm references (`CALC:SCAL:DB:REF`, `CALC:SCAL:DBM:REF`), display and beeper.

**Open:** the exact command tables of the DM858 firmware were not extracted from the app (the app only stores the
language choice; the text commands travel over the protobuf service). The parser's aliases are therefore based on the
three standard languages and must be checked against the DM858 programming manual and the real instrument.

## 5. What is still missing for real hardware

- HY3131 register map, ADC scaling and calibration file format.
- Relay/range topology and safe-state rules.
- Which SoC pins drive the front-end bus and the relays (device tree).
- Display panel and touch controller (the app is a normal Android UI, so the Linux side needs DRM/evdev work).
- Boot card layout and the stock loader's image format.
- Front-panel power/LED semantics beyond what the smali shows.
