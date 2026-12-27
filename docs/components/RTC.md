# The clock: two RTCs and NTP

The meter keeps the time in two real-time clocks and sets it from NTP when it is on a network; one that is never on
one has it set by hand. The time stamps the readings' CSV rows (`GET /trend.csv`, a log on a USB stick), names the
files the meter saves and shows on the curtain and in *Settings > Date & time*. This page is what the hardware is,
how the stock firmware uses it, how ours does, and what was measured.

## The two clocks

| | RX8010 | The SoC's RTC |
|---|---|---|
| Chip | Epson RX8010SJ, an I2C real-time clock module with its 32.768 kHz crystal inside ([application manual](../datasheet/Epson_RX8010SJ_Application_Manual_ETM37E-08.pdf)) | the Allwinner R40's RTC block at `0x01C20400` ([R40 User Manual](../datasheet/Allwinner_R40_User_Manual_V1.0.pdf), RTC) |
| Where | TWI2 (PB20/PB21), address `0x32` | in the SoC |
| Oscillator | its own crystal | an external 32.768 kHz crystal: `LOSC_CTRL` (`0x01C20400`) bit 0 and `LOSC_AUTO_SWT_STA` (`0x01C20404`) bit 0 read 1 |
| Through a power cut | keeps the time (below) | not known: the AXP221s's backup-cell charger is off (register `0x35` bit 7 is 0), so no rechargeable cell feeds it; a primary cell is not ruled out |
| Linux (ours) | `rtc-rx8010` (`epson,rx8010`), `rtc0` | `rtc-sun6i`, `rtc1` |

Both run on a crystal, so either keeps good time while it has power. The RX8010's voltage-low flag (`VLF`, flag
register `0x1E` bit 1) was clear and its oscillator running (control register `0x1F` bit 6 clear): it has not lost
power since its time was last set, through whatever power cuts the meter has seen since.

## How the stock firmware uses them

Read from the stock files on the eMMC (`/rigol`, mounted read-only) and the stock app's package:

- **Its kernel** drives the RX8010 with its own driver (`rigol,rtc-rx8010`, built in: not among `/rigol/driver`'s
  modules) as `rtc1`; the SoC's RTC is `rtc0`.
- **At boot** `/rigol/shell/start_rigol_app.sh` sets the system time from the RX8010: `chmod 777 /dev/rtc1`, then
  `hwclock -s -f /dev/rtc1`. Android's time from the network stays on (the line that would turn it off,
  `settings put global auto_time 0`, is commented out), and so does its time zone (`setprop persist.sys.timezone
  Asia/Shanghai` is commented out too).
- **When the time is set** in the stock's menu (its date-time picker, `auto_time`, the `TIME_SET` broadcast), the
  backend (`/rigol/tools/blueDamsel`) runs `date ...` and `hwclock --systohc`. With no `-f`, toybox's `hwclock`
  writes `/dev/rtc0`, the SoC's RTC, in UTC (`-l` would make it local time).
- **So the stock reads one clock and writes the other.** Nothing writes the RX8010: on this meter it was 9 h 57 min
  33 s behind, the same at two readings half an hour apart (it runs right; it was set wrong once), while the SoC's
  RTC held the right time. After a power cut the stock boots with the RX8010's time until the network or the menu
  corrects it.

Both clocks hold UTC on the stock: `hwclock` without `-l` reads and writes UTC.

## How ours uses them

**The RX8010 is the system clock's RTC.** The DTS aliases it `rtc0` and the SoC's RTC `rtc1`
(`src/kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts`), so the kernel sets the time from it at boot
(`CONFIG_RTC_HCTOSYS_DEVICE="rtc0"`) and writes it back every 11 minutes while the time is synced
(`CONFIG_RTC_SYSTOHC_DEVICE="rtc0"`, chrony's `rtcsync`), in UTC - what the stock reads, so a stock boot after ours
starts at the right time. The reboot into FEL (`patches/0012-sunxi-reboot-efex.patch`) writes its magic to the SoC
RTC's register by address, whatever the numbering.

**chronyd sets the time from NTP** (`src/kernel/sunxi/build-chrony.sh` builds it, static for ARMv7). `rcS` starts it
once the network is configured, with `/etc/chrony.conf`:

| Line | What for |
|---|---|
| `pool pool.ntp.org iburst maxsources 4` | four servers of the NTP pool, the first answers within seconds |
| `sourcedir /run/chrony-dhcp` | the NTP servers a DHCP lease names (option 42; `udhcpc -O ntpsrv`, written there by `/etc/udhcpc.script`): a lab network may answer only its own |
| `makestep 1 3` | a clock more than a second off is stepped in the first three updates (an RX8010 hours off), slewed after |
| `rtcsync` | the kernel writes the RTC every 11 minutes while chronyd keeps the time synced |
| `driftfile ...` | the clock's learnt rate: `/data/opendm858/chrony.drift` where `/data` takes writes (an installed meter), `/var/lib/chrony/drift` otherwise (a test image mounts `/data` read-only) |
| `port 0`, `cmdport 0` | no NTP server and no remote `chronyc`: only the local socket the app asks |

chronyd opens that socket only in a directory others cannot enter, so `rcS` makes `/run/chrony` mode 0770.

**Why chrony and not BusyBox's ntpd:** it learns the clock's rate and keeps it (the drift file), steps a clock that
booted far off once and slews after, copes with a network that comes and goes, and says how it stands
(`chronyc tracking`). Its rate discipline is also what a frequency timebase calibrated against NTP needs: the
HY3131's crystal measured against a clock whose rate chronyd holds to well under a ppm.

**Settings > Date & time** shows the *Date* and the *Time* in the meter's own time (below) and its *Offset from UTC*,
and under *Network time* the *State* (`Synced` with how far off, `Not synced (RTC)`, `Waiting for chronyd`, `No NTP
client`) and the *Server*, from `chronyc -c -n tracking` every 10 s on a thread of its own
(`src/app/meter/src/timesync.rs`).

## The meter's own time

The system clock and both RTCs hold UTC, as chronyd and the stock need them. What a person reads is the meter's own
time: UTC and one setting, the **offset from UTC** (*Offset from UTC* in Date & time, typed as `+02:00`, `-5` or
`5:30`; `utc_offset=` in the settings, in minutes). The meter holds no table of time zones, so summer time is a
change of the offset by hand.

- **Everywhere:** the curtain's head, Date & time, the times of the curtain's messages, the names of the files saved
  to a USB stick (`2026-12-12_140502.png`).
- **In a CSV** a time stamp carries the offset, so it means the same wherever it is read:
  `2026-12-12T14:05:02.000+02:00`, and `Z` while the offset is none (`src/app/dmm/src/core/csv.rs`).

**Set by hand** (a meter that is never on a network): the *Date* and *Time* rows each open a picker, a month's calendar
and a clock's dial, whose TYPE opens the keyboard instead (`2026-12-12`, `14:05`). What is set is the meter's own time:
the app sets the system clock (`clock_settime`) and writes the RX8010 at once (`RTC_SET_TIME` on `rtc0`), so the time is
there after a power cut (`src/app/meter/src/app/clock.rs`). chronyd corrects it again once it follows a source. With the
simulated front end - a PC - the clock is not the meter's to set, and a try says so.

**A clock that lost its time:** an RX8010 that lost power starts the system long before this firmware was made, so
a system time earlier than the firmware's own build date is no time at all. The curtain then shows `--:--` and a
message, *The clock is not set*, whose SET opens Date & time; the rows read `not set`; and a time set there
without a date is taken for the first day on which that time is not before the build.

## The counter's timebase

The counter's readings scale by the HY3131's crystal: a frequency is the input's periods (CTB) over the crystal's
ticks (CTA) times the crystal's frequency, so a crystal some ppm off puts every frequency, period and pulse width as
far off. The stock reads a frequency through the factory's calibration of it: its count is the counter's whole cycles
over the gate's ticks times 9 x 10^9 (`CDataManage::DM_FreqData`: CTB x 9 000 000 000 / (CTA + 4 194 304), the gate
from preset C00000h), turned into hertz along `cali_10_0.cal`, points the factory took against reference frequencies
from 20 Hz to 100 kHz - so the file holds each meter's crystal as the factory measured it. Ours starts from that figure
and times its own crystal against NTP:

- **The factory's figure** (`calibration::factory_crystal_ppb`). Each point gives the crystal as 9 x 10^9 x reference
  / count; their line through zero, least squares, weighs the high frequencies, whose counts resolve to a hundredth of
  a ppm, over the 20 Hz point's 27 ppm a count. A meter without the file counts on the nominal 4.9152 MHz.

- **The measurement.** The converter brackets conversion ends on the core's clock (`CLOCK_MONOTONIC`, whose rate
  chronyd holds to NTP's). On a row the crystal alone times - an unchopped AD1 row, DCV's 1024 x 30 ticks a
  conversion (`timing::exact_period_ticks`; the chopped rows' settling and the RMS converter's rate are measured, not
  the formula's) - the span from the phase's first bracket to its latest gives the crystal's frequency: to some
  0.6 ppm over ten minutes, 0.1 ppm over an hour (`Debug::Timebase`, from the pacer in
  `src/app/hal/src/dm858/native.rs`).
- **When it counts.** The app (`src/app/meter/src/timebase.rs`) asks every 10 s while chronyd holds the clock - synced,
  within a millisecond of NTP time, its rate known to a ppm (chronyc's skew) - and measures from the latest bracket of
  the first sample in that hold, so every span lies in it; a lapse, or a new phase (another function and back), starts
  the span again. A measurement its brackets bound to half a ppm is used when it differs from the one in use by 0.1 ppm
  (the newest bracket wobbles it by some 0.05) - the latest, as the crystal follows its temperature - and kept beside
  the settings (`/data/opendm858/timebase.txt`, written again only when it moved 0.3 ppm), so the next boot starts from
  it. Until a meter has measured its crystal, the factory's figure stands.
- **What follows it.** The counter takes the value at once (`timing::counter_clock_hz`): frequency, period and pulse
  width. The duty cycle is a ratio, and the capacitance ranges are calibrated with the crystal in them (their cal
  files): neither changes.
- **Settings > Calibration > Frequency** shows it: *In use* is the crystal's error in ppm and where it comes from,
  *Timed against NTP* this run's measurement or an earlier run's, *The factory's* the calibration file's. *Your figure*
  there, typed in ppm, goes before the meter's own until RESET takes it away.

What else the clock can calibrate:

- **The SoC's 24 MHz crystal** - chronyd does it: every time stamp (the trend's time axis, the CSV's seconds and
  timestamps, the rates a second) runs at NTP's rate, whatever the crystal's own error.
- **What the HY3131's crystal times:** the counter, as above. The integration windows are counted in its conversions,
  so they run as many ppm long or short as the crystal; at tens of ppm the line rejection does not notice.
- **Not volts, amperes or ohms:** time calibrates time. The reference and the gains need a voltage or a resistance
  standard.

## Measured

2026-12-11, our image booted over FEL (`/data` read-only), the meter on a LAN whose DHCP lease names its router as an
NTP server:

- **The first boot with the alias:** the kernel set the time from the RX8010, 2026-12-10T22:10:01, almost ten hours
  behind. chronyd stepped it once it followed a source, and the kernel wrote the RX8010 at once: it then read the
  system time to the second.
- **The next boot** started at the right time from the RX8010, 97 ms off (the RTC counts whole seconds); chronyd
  slewed that out (below the step threshold). Within seconds it followed the router from the lease, at stratum 4,
  within a few milliseconds and soon under one.
- **The SoC's crystal** runs some 66-67 ppm fast (chronyd's frequency estimate); chronyd corrects the clock's rate.
- **The HY3131's crystal** runs some 35 ppm fast: +35.2 and +34.9 ppm, two measurements on DCV ten minutes apart,
  each within seven minutes of its start (chronyd's skew 0.1-0.3 ppm). Its frequency calibration puts it at
  +37.1 ppm at the factory, so the stock's frequencies read some 2 ppm high on this meter.
- **The static build resolves names:** `chronyd -Q 'pool pool.ntp.org iburst'` (measure, do not set) reached the
  pool from the meter; glibc keeps its dns and files lookups inside libc. The clock had been 1.43 s fast.

## Still open

- **Setting by hand, and a clock that lost its time, on the unit:** both are covered by the tests on a PC (a
  simulated clock) and by reading the kernel's driver; neither has been done on a meter yet - the first writes the
  RX8010, the second needs it to lose power.
- **The SoC's RTC through a power cut:** whether it keeps the time without mains (a primary cell on the PMIC's
  backup pin) or the RX8010 alone carries it. A power cut and a look at both before anything syncs answers it.
