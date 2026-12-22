# OpenDM858 0.0.7

Release notes. The version lives in `src/meter/Cargo.toml` (CI checks the tag); *About* shows the version and
the build commit. 34 commits since `v0.0.6` - **every one of them is FireDeveloper's work** (PRs #79-#108):
power and energy measurement, the calibration, the limits and the statistics, the sensors, the counter's
crystal, the files on a stick, the remote control by programs, and the polish of every screen.

## What's new since 0.0.6

**Power and energy** (FireDeveloper, #89, #97, #99, #100, #101, #98)
- **DC power and AC power** in the HAL and the core - with the research report behind them.
- The power's own keys, the volts and the amps beside the watts, an **Energy view**, and every current
  range up to **10 A**.
- From 1 A up: AD2 at its full reference, no zero jumps between starts; the reference's ratio lives in
  the calibration. DC power's volts are read **at the load** (SENSE, AD1 on Sense LO beside the power
  converters).
- The power's calibration in *Settings > Calibration*: the zeros, the volts' scale and AD2's ratio against
  the meter's DC functions. Beyond calibration only past the data sheet's overrange.

**The limits and the statistics** (FireDeveloper, #86, #103, #104)
- A **Limits tab**: the limit test's verdict, the counts and the limits in one section; LIMITS moves off
  the rail. The panel under LIMITS and **one sound once a verdict holds**.
- The statistics and the limits redesigned; the parts are judged by the limit test; the resistance key
  reads **RES**.

**Calibration settings** (FireDeveloper, #105)
- Categories first, then each category's ranges (and the power's steps).

**Measurement** (FireDeveloper, #79, #92, #93, #94, #96, #102)
- DC volts: the divider's ranges **settle before their first reading**, then say *Settling*.
- CAP on the stock's factory points, a busy read-out and 4.5 digits.
- The counter's crystal used **as the factory calibrated it** - not another meter's figure.
- The sensor's cold junction as the stock has it (the TMP275), 100 mV calibration, HYCON's die formula.
- SPI writes no longer lose their last bit: MOSI at 10 mA, a read-back, and a guard on the power's start.
- Touch: a flick's speed is the finger's - each step timed by the panel's own stamp.

**Sensors** (FireDeveloper, #81)
- The thermistor and the RTD measured in ohms, thermistor parts, the 1N4148.

**Files and remote control** (FireDeveloper, #83, #84, #82)
- The **USB stick's folders and files** on the meter and on its web page; the bar graph switch.
- **Remote control by programs**: SCPI over VXI-11 and the socket, with REMOTE on the screen.
- The beeper's tone; the RTL8188CUS/8192CU Wi-Fi sticks.

**Screens and themes** (FireDeveloper, #85, #90, #91, #102)
- The **Night theme**. The trend chart: one unit for the data on show, one format for the marks, and a
  trace that holds across short pauses. The rail's status glyphs spread evenly each side of the curtain's
  handle. Bigger number pads.

**Boot, network, panel** (FireDeveloper, #80, #87, #108)
- Boot waits for the eMMC, takes any netmask, and keeps the wire and the WiFi apart.
- The panel's watch is off by default (`watch_ms`).
- The TCON's line gap as the stock writes it (patch 0022).

**Docs and design** (FireDeveloper, #95, #106, #107)
- HYCON's notes on the HY3131 beside its datasheet; the binding posts' legends and their help pages.

## Installing

### 1. From a stock meter
1. Put `OpenDM858Update.GEL` from this release in the root of a USB stick (FAT32).
2. On the meter: *System/Utility -> Update*, pick the GEL - the stock updater flashes it itself.

### 2. From a meter with 0.0.4 - 0.0.6
- **OTA**: *Install Update* finds this release on GitHub and installs it on request;
- or *Install Update* from a USB stick, or *Upload & install* in the browser, or over SSH:
  `ssh root@<ip> "cat > /tmp/OpenDM858Update.GEL" < OpenDM858Update.GEL` and then
  `echo install /tmp/OpenDM858Update.GEL > /tmp/opendm858-cmd`.

From 0.0.1 / 0.0.2 first bring the stock loader's backup into `/data/opendm858/` - see the 0.0.4 notes.

### 3. If the meter is stuck
`./restore-stock.sh root@<ip> --yes` (Windows: `restore-stock.bat root@<ip> --yes`), cold power cycle,
then install as in scenario 1.

## Artifacts
`OpenDM858Update.GEL`, `opendm858-boot.img`, `u-boot-sunxi-with-spl.bin`, `emmc-install.sh`, and the
restore kit `restore-stock.sh` / `restore-stock.bat` / `dm858-stock-loader.img`.
