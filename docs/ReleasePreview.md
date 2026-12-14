# OpenDM858 0.0.6

Release notes. The version lives in `meter/Cargo.toml` (CI checks the tag); *About* shows the version and
the build commit. 28 commits since `v0.0.5` - **and every one of them is FireDeveloper's work** (PRs
#46-#74): the measurement core, the clock and the crystal, the trend, the screens, the panel, the power
control, the network and SCPI. This release is his.

## What's new since 0.0.5

**The measurement core** (FireDeveloper, #48, #49, #54, #57, #66)
- The core rebuilt and the HY3131 read by its own flags; a range change no longer stalls the core.
- The **noise of every range measured**, and the three bugs the session found, fixed.
- Slow averages DCI and the ohms the way the stock does (the Auto filter), measured against it.
- A voltage on the V jack no longer gets into the DC current reading.

**The clock and the crystal** (FireDeveloper, #55, #56, #57)
- **chrony** sets the clock from NTP, the RX8010 keeps it, the Hardware page shows it.
- The counter's **crystal timed against NTP**: frequency, period and pulse width from the meter's own
  crystal, with 0.1 ppm steps.

**The trend** (FireDeveloper, #52, #53, #58, #59, #70, #71)
- **Hours of readings** in a frame: 200 000 samples, a smooth pinch zoom, a fitted value axis, and a
  look-back that keeps every point when dragged (the column cache).
- The trend's **histogram** with the statistics of the readings since the last clear, and **CSV** straight
  from the remote page (`GET /trend.csv`).
- **Multi-touch**: pinch, two-finger pan, a double tap; lists scroll. The gestures cost a copy of the
  chart at most.

**The screens redesigned** (FireDeveloper, #62, #63, #69)
- The **main screen**: the reading with its **uncertainty**, a tabbed section and the function keys.
- The **curtain**: switches, status and messages on a sheet that follows the finger.
- The **settings** as a column of sections with their rows in cards, and a keyboard for each kind of value.

**The panel** (FireDeveloper, #50, #74)
- Colour enhancement off, and the **gamma table at boot** (measured - `docs/components/LCD.md`).
- The panel's watch: a panel that a static screen put to sleep **gets its setup again**.

**Power and updates** (FireDeveloper, #73, #60)
- The power key opens a menu like Android's - **SHUT DOWN, RESTART, CANCEL** - and the key again shuts
  down; a power-off saves the settings and goes cleanly.
- **OTA**: the meter finds the new releases on GitHub and installs one on request.

**Network and SCPI** (FireDeveloper, #51, #64, #65)
- SCPI answers the way the stock does: eight decimals, `CONF?`, the rate as NPLC.
- The MediaTek **MT7921AU** sticks (`mt7921u`) join the supported WLAN dongles.
- **USB Ethernet adapters** work, and the wire follows the cable.

**Engineering** (FireDeveloper, #46, #47, #61, #67, #68)
- Test images with a way back over FEL; a new reading redraws only what changed; statistics that say why
  the CPU goes where it goes. The CPU runs at one speed - its highest - with cpufreq kept and documented.
- Docs: what is open in the front end, the front end as traced on a board, and AC power as far as it is
  known.

## Installing

### 1. From a stock meter
1. Put `OpenDM858Update.GEL` from this release in the root of a USB stick (FAT32).
2. On the meter: *System/Utility -> Update*, pick the GEL - the stock updater flashes it itself.

### 2. From a meter with 0.0.4 / 0.0.5
- **OTA**: *Install Update* finds this release on GitHub and installs it on request (0.0.6 has it; from
  0.0.5 it is one press);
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
