# OpenDM858

A free, open Linux and Rust replacement for the software of the **Rigol DM858** 5.5-digit bench multimeter.

OpenDM858 replaces the meter's Android system and its closed `BlueDamsel` app with a mainline Linux kernel and a
small Rust application that runs the meter directly. It boots over USB (FEL) or installs into the stock loader's
recovery slot of the meter's own eMMC - next to the stock system, which keeps booting untouched. Measurements are
real and verified against a calibrated Fluke.

> **Status: working on the unit.** DCV/ACV/DCI/ACI, 2WR/4WR, capacitance, frequency and period all measure, and DC
> and AC power; the big ones are checked against a Fluke reference (see
> [docs/dm858-reference-measurements.md](docs/dm858-reference-measurements.md)).
> It is an experiment, not a calibrated instrument - read the [disclaimer](#disclaimer).

<table>
<tr>
<td><img src="docs/images/measure-dark.png" alt="The meter screen: a DC voltage reading with its specification, the bar graph and the trend with its statistics, in the dark theme"></td>
<td><img src="docs/images/cap-light.png" alt="Capacitance of a 500 µF capacitor in the light theme"></td>
</tr>
<tr>
<td><img src="docs/images/freq-dark.png" alt="Frequency of a 500 Hz generator"></td>
<td><img src="docs/images/settings-display.png" alt="The Display settings: the brightness, dim when idle, the theme, the value's face, and the trend's span and scale"></td>
</tr>
</table>

## Contents

- [What OpenDM858 does](#what-opendm858-does)
- [Supported models](#supported-models)
- [Gallery](#gallery)
- [Status](#status)
- [Getting started](#getting-started)
- [Installing to the meter](#installing-to-the-meter)
- [The meter on the network](#the-meter-on-the-network)
- [Remote UI](#remote-ui)
- [Choosing what boots](#choosing-what-boots)
- [Back to the stock](#back-to-the-stock)
- [Updating](#updating)
- [How OpenDM858 is made](#how-opendm858-is-made)
- [Repository layout](#repository-layout)
- [Development](#development)
- [Disclaimer](#disclaimer)
- [Thanks](#thanks)
- [Licence](#licence)

## What OpenDM858 does

- **The twelve functions of the meter**: DCV, ACV, DCI, ACI, 2WR and 4WR resistance, capacitance, continuity,
  diode, temperature (thermocouples B/E/J/K/N/R/S/T, RTD, thermistor, a 1N4148 diode), frequency and period - with
  autorange, the stock's scan rates, REL/dB/dBm, statistics and a second measurement on screen.
- **DC and AC power**, which the stock meter does not have: the volts and the amps measured at once, the watts with
  them beside the reading (AC with the power factor and the apparent power), DC power's volts at the load through
  the 4-wire Sense LO jack (SENSE), and the energy - watt-hours, amp-hours and the time measured - on a tab of its
  own ([docs/components/DCPower.md](docs/components/DCPower.md)).
- **The screen**: a 1024×600 software-rendered UI with the big value and the specification the data sheet gives
  it, a limit test with PASS/FAIL and a chime once a part passes, a continuous bar graph, and under them on tabs
  the trend, the histogram, the statistics and the limit test (its verdict, the parts passed and failed, the limits);
  fifteen themes (dark, light, high contrast, amber, a red night, ...) and selectable value fonts - including the
  stock meter's own seven-segment face and the fonts you add yourself.
  Multi-touch: two fingers zoom the trend's time span and magnify its fitted values - across, up and down or both,
  in one gesture - and pan its time; a double tap resets the view; long lists and the settings scroll.
- **The curtain**: pulled down from the middle of the top bar, or opened at a tap - the switches one reaches for
  (the beeper, a touch lock, a screenshot and a log of the readings to a USB stick, the theme, remote control),
  the brightness, how things stand (accuracy, the network with a code to scan for the remote page, the stick, the
  software, power) with their details a tap away, and the messages: what needs attention, each with the one
  command that deals with it. The function keys stay in use under it.
- **The real hardware**: the HY3131 front end through its SPI register protocol (recovered from the stock
  daemon), the front panel keyboard and rotary encoder, touch, the display's brightness, the beeper, the
  595-driven input relays and the RTC.
- **A per-unit calibration**: the meter's own `cali_*.cal` files are copied from its stock partition at boot -
  each meter measures with its own factory calibration, nothing is baked into the image.
- **The usual bench meter behaviour**: a reading that stands between its updates,
  fast autorange (a wrong range is named in half a second), overrange indication, and the counter-window
  restarts of the HY3131 handled the way the stock firmware does.
- **Network**: SSH without a password; remote control by programs - SCPI in Keysight's Truevolt language (or the
  34401A's) over VXI-11 and the raw socket, found by VISA tools and mDNS ([docs/scpi.md](docs/scpi.md)); and the
  meter's screen in a web browser on the network (`http://<meter>/`), where *Remote control* (on the curtain, or in
  the settings' *Network → Remote access*) makes the mouse the touch screen.
- **Settings like a tablet's**: a column of sections and the open one's rows in cards - switches, choices, lists
  under their button, a keyboard for each kind of value (a number with its units, an address, a date, a time, the
  letters) that refuses what the field cannot hold and says why; the network's changes wait for APPLY, and what
  cannot be undone waits for a second tap.
- **The USB stick's files**: Settings → USB stick → Files (or FILES in the curtain's USB pane) walks the whole
  stick, a folder at a time - renames, deletes (a second tap), installs an update from it - and the web page
  downloads them. Display → *Bar graph* off gives the bar's room to the trend.
- **Safe installation**: the stock system, its calibration and licence live in partitions that are never
  written; OpenDM858 boots from USB or from the recovery slot, and one choice in the settings brings the stock back.

## Supported models

| Model | Hardware | Current |
|---|---|---|
| Rigol DM858 (10 A) | A40i-H (R40) + HY3131 | runs OpenDM858 |
| Rigol DM858E (3 A) | the same, the 10 A circuit absent | runs, the 3 A limit follows the stock's model file |

The model is read from the meter's own `productconfig.ini` (`MODEL = 8458` / `8459`), like the stock app does;
the serial number in About comes from the same file.

## Gallery

<table>
<tr>
<td><img src="docs/images/measure-dark.png" alt="Dark theme, DCV"></td>
<td><img src="docs/images/measure-light.png" alt="Light theme, DCV"></td>
<td><img src="docs/images/measure-candy.png" alt="Candy Club theme, DCV"></td>
</tr>
<tr>
<td><img src="docs/images/cap-dark.png" alt="Capacitance, dark theme"></td>
<td><img src="docs/images/freq-dark.png" alt="Frequency, dark theme"></td>
<td><img src="docs/images/settings-display.png" alt="The Display settings"></td>
</tr>
<tr>
<td><img src="docs/images/curtain.png" alt="The curtain: its switches, the brightness, the status tiles, and the messages with a log that runs"></td>
<td><img src="docs/images/curtain-network.png" alt="The curtain with the network's details: the addresses and a code to scan for the remote page"></td>
<td><img src="docs/images/curtain-pulled.png" alt="The curtain pulled half way down, the trend going on under it"></td>
</tr>
<tr>
<td><img src="docs/images/power-dark.png" alt="DC power: the watts, with the volts and the amps they came from beside them"></td>
<td><img src="docs/images/energy-light.png" alt="AC power's energy: watt-hours, amp-hours, the time measured and the averages, in the light theme"></td>
</tr>
</table>

## Status

Verified on the unit against a calibrated Fluke (details and the numbers: the
[reference measurements](docs/dm858-reference-measurements.md)):

- **DCV and DCI** - on the stock calibration, in agreement with the Fluke.
- **ACI** - matches the Fluke completely.
- **2WR resistance** - a 39 Ω resistor reads 38.73 ±0.002 against the Fluke's 38.8-38.9.
- **Capacitance** - 214 µF, 500 µF and 2078 µF capacitors land on their Fluke values within the ±1 % the RC
  circuit of the meter wanders, and the 92.5 µF point on the ~100 µF range; readings hold between updates and
  the ranges move in about a second.
- **Frequency and period** - a generator at 1 kHz and 10 kHz reads within one count of the measurement window.
- **Boot** - power switch to the working UI in about **6 seconds** (measured): a falcon-mode mainline U-Boot
  replaces the stock loader and jumps to Linux straight from SPL - no boot logo, no key windows. The stock
  loader is backed up and one command away (`emmc-install.sh loader restore`); details in
  [the boot notes](docs/dm858-boot.md).

Still open: the Sensor function (thermocouples, RTD, thermistor) against a reference. The checklist lives in the
[reference measurements](docs/dm858-reference-measurements.md).

The system runs from RAM (FEL boot) or from the stock loader's recovery slot; it mounts the meter's own rigol
and data partitions - each meter measures with its own factory calibration, copied from `/rigol/data` to
`/data/opendm858/cal` at first boot - and keeps its settings in `/data/opendm858/` across boots.

## Getting started

Everything builds on a PC: Rust for `armv7-unknown-linux-musleabihf`, and the kernel and U-Boot in Docker. The
toolchain release is pinned in `rust-toolchain.toml`.

```sh
sudo kernel/sunxi/setup-host.sh          # toolchain, adb, docker, sunxi-fel (once)

cargo test                                           # the Rust crates
kernel/sunxi/build.sh                                # Linux 6.12 for the R40
kernel/sunxi/uboot/build.sh                          # U-Boot
(cd src/meter && cargo build --release --target armv7-unknown-linux-musleabihf)
kernel/sunxi/initramfs.sh                            # the initramfs: opendm858 and its tools
python3 kernel/sunxi/mkbootimg.py                    # the boot image: out/opendm858-boot.img
python3 kernel/sunxi/build-gel.py                    # the update: out/OpenDM858Update.GEL (image + loader)
```

To run it on the meter without writing anything to it:

```sh
adb connect 192.168.50.147:55555        # the stock system, network or USB
adb -s 192.168.50.147:55555 shell "reboot efex"      # into FEL
kernel/sunxi/fel-boot.sh                             # boot the build over USB
```

The display shows the meter screen; `ssh -p ... root@192.168.50.147` (or the serial console) gives a shell, and
`echo 'key cap' > /tmp/opendm858-cmd` drives the UI. Full detail: [docs/dm858-build.md](docs/dm858-build.md).

## Installing to the meter

The stock loader knows two boot paths - the stock `boot` partition and its `recovery` slot - so OpenDM858
installs the way OOS does on the DHO scopes: into the recovery slot, with the stock system untouched. Normal
boot gives the stock meter, the recovery slot gives OpenDM858. The install also puts the OpenDM858 loader
(the fast boot) into the boot area of the eMMC, after keeping a copy of the stock loader in the meter - that
part is one press back (*Starts with: Stock*, see [Back to the stock](#back-to-the-stock)). Every method below
ends with the same on-device state.

### 1. From the stock firmware, with a USB stick (no PC needed)

The end-user way. Get `OpenDM858Update.GEL` from the release, put it in the **root of a USB stick**, plug the
stick into the meter and run the stock updater (System/Utility → Update). The stock updater unpacks the
GEL and runs its `shell/do_extract.sh` as root. The screen shows the progress to 100% and the meter reboots
itself into OpenDM858.

The install backs up first: the stock recovery slot to the stick (`opendm858-p10-stock-recovery.img`), and this
meter's stock loader into the meter (`/data/opendm858/opendm858-stock-loader.img`, where *Starts with: Stock* finds it)
and onto the stick (`opendm858-stock-loader.img`; a stick that already holds one - another meter's, or from an
earlier install - keeps it, and this one goes next to it with the date in its name). Keep the stick's files. Files next
to the GEL change what happens:

| File on the stick | Effect |
|---|---|
| `opendm858-stock-default.txt` | install, but keep the stock as the default boot (and the stock loader) |
| `opendm858-no-flag.txt` | install only: leave the default-boot flag alone |
| `opendm858-no-loader.txt` | keep the stock loader (no fast boot) |

### 2. From OpenDM858 itself (the Updates settings)

Over the network the meter finds a newer release by itself (see [Updating](#updating)). From a USB stick: put
`OpenDM858Update.GEL` on it, plug it in and press *Install from the USB stick* in the settings' Updates section:
the app opens the stick's Files. Open the file, press *INSTALL* and confirm *Install this update?*. When the meter
boots with our loader and
the update brings another, that goes in first (the one it replaces is kept until the new one reads back right);
then the recovery slot is rewritten - the system runs from RAM, so
this is safe - and the meter restarts into the new version. A stock loader stays. The slot's previous content is kept
in the meter (`/data/opendm858/opendm858-p10-backup.img`). Only the USB stick is listed, not the UDISK volume;
without a stick, use method 3.

### 3. From a PC over adb or ssh (`emmc-install.sh`)

The installer script covers everything, run on the meter (stock: `adb push` + `adb shell`; OpenDM858: `scp` +
`ssh`, root):

```
emmc-install.sh install opendm858-boot.img --yes    # the recovery slot (backed up first), after the loader beside it
emmc-install.sh loader install u-boot-sunxi-with-spl.bin --yes   # the fast loader at sector 16
emmc-install.sh default us --yes                    # OpenDM858 on every power-on (flag + loader)
emmc-install.sh default stock --yes                 # the stock on every power-on (restores both)
emmc-install.sh loader restore --yes                # the stock loader back, nothing else touched
emmc-install.sh show                                # what is installed right now
```

Everything is a dry run until `--yes`. Release assets: `OpenDM858Update.GEL`, `opendm858-boot.img`,
`u-boot-sunxi-with-spl.bin`, `emmc-install.sh`.

### 4. Without installing: boot over USB (FEL/RAM)

For trying things out - nothing is written to the eMMC and a power cycle returns everything:

```
adb reboot efex                       # or /sbin/reboot-efex, or `efex` in the U-Boot shell
kernel/sunxi/fel-boot.sh              # SPL + kernel + initramfs straight into RAM
IMG=opendm858-boot.img kernel/sunxi/fel-boot.sh   # a release image, booted as an installed meter boots it
```

The `u-boot-sunxi-with-spl.bin` from the release boots the same way (`sunxi-fel uboot ...`); pressing `c` at
the SPL prompt gives a full U-Boot shell (env, `efex`, mmc).

### Starting OpenDM858 after it is installed

| Situation | Do this |
|---|---|
| right after the GEL install | nothing - the meter reboots into OpenDM858 itself |
| the meter boots the stock | `adb connect <ip>:55555` then `adb reboot recovery` |
| OpenDM858 on every power-on | *System → Starts with: OpenDM858* in the settings - it also puts the fast loader back |
| the stock on every power-on | *Starts with: Stock* - the stock loader comes back from its backup ([Back to the stock](#back-to-the-stock)) |
| recovery key at power-on | hold the recovery key while powering on (the stock loader's own path) |

The whole story, including the boot chain and what to verify on a new unit, is in
[docs/dm858-boot.md](docs/dm858-boot.md).

## Getting back into OpenDM858 from the stock (adb)

With *Starts with: Stock* the meter boots the stock firmware - OpenDM858 is still there in the recovery slot,
one command away:

```
adb connect <the meter's ip>:55555
adb reboot recovery
```

To make OpenDM858 the boot of every power-on: *System → Starts with: OpenDM858* in its settings. That choice is
complete - it also puts the OpenDM858 loader back into the boot area of the eMMC (the fast ~6 s boot), and *Stock*
hands that area back to the stock loader.

## The meter on the network

The meter is a little Linux box on the LAN - the settings' *Network* section shows its address (DHCP by default;
a fixed address under *Wired → Addressing: Static*, e.g. `192.168.50.147`), and a glyph on the rail says it is
connected. It is the same device to the router as under the stock firmware - the wired MAC comes from Rigol's
`/rigol/data/mac.conf`, so it gets the same entry and the same DHCP address - and it is named after its model and serial
number, e.g. `DM858-<serial>` or `DM858E-<serial>`.

- **A shell** - logs, scripts, the restore kit ([Restoring the stock firmware](#restoring-the-stock-firmware)):

  ```sh
  ssh root@192.168.50.147        # no password - a trusted network is assumed
  ```

- **WiFi** (a USB dongle): in the settings' *Network* section, *Wi-Fi → Network* picks one of the networks in
  range (or types its name) and *Password* takes its password; *APPLY* joins it, and the meter **rejoins the saved
  network at every start**. Plug the stick in at any time - its driver comes up with it. The rail shows a Wi-Fi glyph
  with the signal's strength while it has joined a network; its address is in the *Network* section. Supported sticks
  (the Realtek `rtw88`/`rtw89` ones with the OOS project's drivers, built from a newer kernel beside ours; the others
  with the kernel's own):

  | Stick | Driver | Real throughput |
  |---|---|---|
  | MT7921AU (Wi-Fi 6, 2.4/5 GHz) | `mt7921u` | ~250 Mbit/s on 5 GHz, ~90 Mbit/s on 2.4 GHz (USB 2.0 port) |
  | RTL8851BU (Wi-Fi 6, 2.4/5 GHz) | `rtw89` | up to ~80 Mbit/s (USB 2.0 port) |
  | RTL8821AU / RTL8811AU (2.4/5 GHz) | `rtw88` | ~20-30 Mbit/s |
  | RTL8188EU (2.4 GHz, N150; also TP-Link's `2357:010c`) | `rtl8xxxu` | ~20 Mbit/s; against some Wi-Fi 6 mesh APs it associates but passes almost no data - use one of the sticks above there |
  | RTL8188CUS / RTL8192CU (2.4 GHz; the Edimax EW-7811Un `7392:7811` and the like) | `rtl8xxxu` | not tried on the meter yet |

  One stick at a time: the meter joins with the first it finds. Several on one hub without a supply of its own can
  also be more than the port feeds: the MT7921AU starting its radio took the whole hub off the bus every time with
  two other sticks powered beside it, some of the times with one, and never alone. A stick that drops off like
  that three times in a minute stops Wi-Fi, so the hub stays up, and the curtain says so; *Apply* starts it again.

- **A USB Ethernet adapter**, for a wire where the meter's own socket is not the one in reach, or a faster one (the
  socket is 100 Mbit/s): plug it into the USB port and the cable into it. The meter **follows the cable**: the
  wired settings (DHCP, or the fixed address) go to whichever of the two has a cable in - the meter's own socket
  if both have - within a few seconds of plugging, and the curtain's messages say which it is now. The adapter
  keeps its own MAC, so to the router it is another device than the meter's socket and DHCP gives it another
  address: the rail's glyph, the curtain's *Network* tile and the settings show the one in use. Drivers:

  | Adapter chip | Driver | |
  |---|---|---|
  | Realtek RTL8152 / RTL8153 / RTL8156 (10/100, 1G, 2.5G) | `r8152` | tried with an RTL8156: a 1G link, ~300 Mbit/s (USB 2.0 port) |
  | ASIX AX88772 / AX88178, AX88179 | `asix`, `ax88179_178a` | built, not tried |
  | Davicom DM9601, CoreChips SR9700 (the cheapest 10/100 ones) | `dm9601`, `sr9700` | built, not tried |
  | anything that speaks the USB classes (CDC Ethernet, CDC NCM) | `cdc_ether`, `cdc_ncm` | built, not tried |

- **The screen in a browser (Remote UI)**: open `http://192.168.50.147/`; *Remote control* lets the
  browser use the meter - see [Remote UI](#remote-ui).

- **SCPI for logging and automation**: open `TCPIP::<meter>::INSTR` (VXI-11) or `TCPIP::<meter>::5025::SOCKET` in
  any VISA library - Keysight's Truevolt commands, readings, triggers, statistics, the chip's temperature
  (`SYST:TEMP?`) for tempco work. See [docs/scpi.md](docs/scpi.md); `opendm858 --serve` answers the same on a PC,
  against the simulator.

## Remote UI

The meter's screen in a browser on your PC or phone - the same picture as the panel. Anyone on the network can
watch it; to use the meter from the browser (the mouse as its touch screen, commands, updates), turn on
*Remote control* on the meter (the curtain's tile, or *Network → Remote access* in the settings). Panel and
browser then work side by side; what one does, the other shows.

**How to connect:** open the meter's page in any browser:

```
http://192.168.50.147/
```

Use your meter's IP in place of `192.168.50.147` - it is in the *Network* section of the meter's settings and on the
curtain's *Network* tile. `OPEN_DM_REMOTE_ADDR` on the meter's command line moves the page to another address or port.

**What the page gives:**

- the screen live, frame by frame as the meter draws it (20 a second): only the parts that changed travel,
  so a watching browser costs the meter little and the page keeps up even with a busy trend; a status line
  under it shows the page's frames a second (and frames merged when it fell behind), the data per frame and on
  the wire, and the decode time;
- *Trend as CSV*: the readings the trend holds, one row each - the reading's number, its time since the first,
  a time stamp in the meter's own time with its offset from UTC, the value, unit, function, range and the
  reading's flags - for a spreadsheet or a script (`http://<meter>/trend.csv`; columns in
  `src/dmm/src/core/csv.rs`);

and with *Remote control* **On** (off by default; the setting is remembered):

- the mouse or fingers as the touch screen: click the buttons, change the settings, pinch the trend on a phone -
  everything works like on the panel;
- a command box and quick buttons that run script lines (`input 1.2`, `press FREQ`, `theme candy`,
  `expect function DCV`, ...) - handy for testing and automation;
- *Upload & install* for updates without a USB stick - see [Updating](#updating);
- the USB stick's files, a folder at a time, to download.

There is no password, like the SSH above - a trusted network is assumed. With *Remote control* off the page
only shows the screen, and the meter refuses the browser's touches, commands, uploads and downloads of the stick's
files.

<p align="center">
  <img src="docs/images/update-web.png" alt="The Remote UI page in a browser: the meter's screen live, the command box, and the Upload & install row with the meter asking Install this update?">
</p>

## Choosing what boots

Two things decide it. The **loader** at sector 16 of the eMMC, which the boot ROM starts: the stock loader, or
the OpenDM858 loader the install puts there. And the **flags** the stock loader reads: the `boot-recovery`
command in the `misc` partition (p9) and the magic of the stock `boot` partition (p6), which send it to the
recovery slot - where OpenDM858 lives - instead of the stock system. The OpenDM858 loader boots the recovery
slot whatever the flags say, so with it in place only putting the stock loader back brings the stock back.
*Starts with* in the settings' System section sets both:

| Goal | Do this |
|---|---|
| OpenDM858 right now | `adb reboot recovery` from the stock, or *System → Restart* in OpenDM858 |
| OpenDM858 on every power-on | *Starts with: OpenDM858*, or `kernel/sunxi/emmc-install.sh default us` |
| The stock on every power-on | *Starts with: Stock*, or `emmc-install.sh default stock` ([Back to the stock](#back-to-the-stock)) |
| The stock right now | with the stock loader in place: `emmc-install.sh switch normal`; with the OpenDM858 loader: *Starts with: Stock* |
| FEL (boot over USB, no install) | `adb reboot efex` from the stock, `/sbin/reboot-efex` from OpenDM858, or `efex` in the U-Boot serial shell |

Nothing clears itself, so with *Starts with: Stock* the meter is exactly the stock again, and the recovery slot
sits unused next to it. In OpenDM858, *Starts with* shows what the meter boots at power-on, read from
the loader and the flags; `emmc-install.sh show` and `emmc-install.sh loader show` print both.

## Restoring the stock firmware

If the meter keeps booting OpenDM858 and *Starts with: Stock* does not bring the stock
firmware back (and you have no stock-loader backup on the device), use the self-contained
recovery kit in [`utilities/restore-stock/`](utilities/restore-stock/) (`dm858-stock-loader.img` + script + guide).
It restores the stock loader over SSH from a running OpenDM858 and is a dry run by default.

## Back to the stock

*System → Starts with: Stock* in the settings makes the stock boot again. With the OpenDM858 loader at sector 16 (the
GEL install puts it there) the stock loader has to come back from its backup: the copy the install keeps in the meter,
or `opendm858-stock-loader.img` from the install stick - plug the stick in before pressing. Nothing is written
until a good backup is found: 4 MiB with the stock loader in it, not one taken after the install (that holds
the OpenDM858 loader). Only the loader area goes back, from sector 16 on; the partition table in sectors 0 and 1
stays as it is.

Then restart it (*System → Restart*): OpenDM858 restarts through the front-panel microcontroller, which
power-cycles the whole meter, so the stock comes up as from power-on.

## Updating

**Over the network, by itself.** Once after each start - when the network has an address and the clock is set - the
meter asks GitHub for the project's releases. A newer one pops up - the release on its first tab, its notes on *What's
new* - with *Later* and *Download*, which fetches `OpenDM858Update.GEL`, checks it against the SHA-256 GitHub gives for
it, and asks "Install this update?" as below. The settings' Updates section shows the version installed and holds the
rest:

- *Channel* - **Stable** (the releases, `v0.0.6`), **RC** (the release candidates too, `v0.0.6-RC`) or **Beta**
  (those and `v0.0.6-beta`). A newer version only, never back to an older one.
- *Check at start* - on by default; off, the meter only asks when you press *Check now*.
- *Download* and *What's new* while a newer release is on offer; *Install from the USB stick* opens the stick's
  Files.

The request names the program and its version, nothing about the meter.

**From a USB stick.** Put `OpenDM858Update.GEL` on a stick, press *Updates → Install from the USB stick*, open the
file, press *INSTALL* and confirm. The update's loader goes in first when the meter boots with ours and it differs;
then the recovery slot is rewritten - the system runs from RAM, so this is safe - and the meter restarts into the
new version. The stock-side GEL installer updates the same way, and so does `emmc-install.sh install
opendm858-boot.img --yes` over ssh (method 3), with `u-boot-sunxi-with-spl.bin` in the same folder. A power cut
while an update writes leaves the previous system, the new one or the stock; only a cut in the few milliseconds
the loader's first sectors take leaves the meter waiting on USB for a PC (FEL). See
[docs/dm858-boot.md](docs/dm858-boot.md#updating-opendm858).

Over the network, no stick needed - **update through Remote UI** ([what it is](#remote-ui)):

1. On the meter: *Remote control* → **On** (the curtain's tile, or *Network* in the settings; off by default).
2. On your PC, open the meter's page in a browser: **`http://192.168.50.147/`**
   (your meter's IP is in the *Network* section of its settings).
3. In the *Upload & install* row at the bottom of the page press *Choose file*, pick `OpenDM858Update.GEL`,
   then *Upload & install*.
4. The meter asks "Install this update?" on its screen (panel and browser) - confirm with *Install*. The meter
   installs it and restarts into the new version.

Or push a file over SSH and let the meter ask (its dropbear has no scp/sftp - the file goes through the shell):

```sh
ssh root@192.168.50.147 "cat > /tmp/OpenDM858Update.GEL" < OpenDM858Update.GEL
ssh root@192.168.50.147 'echo install /tmp/OpenDM858Update.GEL > /tmp/opendm858-cmd'
```

<p align="center">
  <img src="docs/images/update-web.png" alt="Installing an update over the network: the Remote UI page's Upload & install row sends the file to the meter, and the meter asks Install this update? on its screen">
</p>

## How OpenDM858 is made

The DM858 is an Allwinner A40i-H (mainline R40) meter with an HY3131 analog front end. It shipped with Android
7.1.1, a stock meter app and a native daemon; this project recovered from those:

- the HY3131 SPI protocol and its 52-byte configuration rows, including the counter windows the capacitance,
  frequency and period measurements live on ([docs/dm858-hy3131.md](docs/dm858-hy3131.md); the chip's datasheet is
  [docs/datasheet/HYCON_HY3131_Datasheet_V10_EN.pdf](docs/datasheet/HYCON_HY3131_Datasheet_V10_EN.pdf));
- the calibration file format (`cali_{func}_{range}.cal`) and the per-unit data of the rigol partition
  ([docs/dm858-storage.md](docs/dm858-storage.md));
- the measurement core that makes, keeps and judges every reading - the rate as an averaging window, settling,
  autorange, the statistics and the reading memory the trend draws
  ([docs/dm858-measurement.md](docs/dm858-measurement.md));
- the stock loader's environment and boot paths, and the update package format
  ([docs/dm858-boot.md](docs/dm858-boot.md));
- the front panel keyboard protocol over UART3 (`FA .. AF` frames, CRC-7/MMC).

The kernel is a mainline Linux 6.12 port with a board device tree, the JD9365 display pipeline and the R40
DSI/TCON support ([docs/dm858-kernel.md](docs/dm858-kernel.md)); U-Boot is built from mainline sources and is
loaded over FEL or by the stock loader. The meter's screen is drawn with Slint; how it is built, and how to add a
screen, is in [docs/ui.md](docs/ui.md). How fast it runs - boot, screen drawing, CPU load, temperature, memory and
size - is measured in [docs/performance.md](docs/performance.md). How many digits each range shows, and what more
would take, is in [docs/resolution.md](docs/resolution.md). What the SoC's parts are used for and what not, with
the measurements behind it, is in [docs/components/](docs/components/) - e.g. why neither the Ethernet nor the SPI uses
DMA ([docs/components/DMA.md](docs/components/DMA.md)), why the CPU runs at one speed
([docs/components/CPUFreq.md](docs/components/CPUFreq.md)), how the screen was measured and corrected
([docs/components/LCD.md](docs/components/LCD.md)), and how the meter keeps the time - two RTCs and NTP
([docs/components/RTC.md](docs/components/RTC.md)).

## Repository layout

| Directory | What it is |
|---|---|
| `src/hal/` | `opendm858-hal`, the hardware layer: the HY3131 front end and its configuration tables, the stock calibration decode, the 595 relays, the front panel |
| `src/dmm/` | `opendm858-dmm`, the measurement domain: functions, ranges, autorange, REL/dB/dBm/statistics, and SCPI - the language a program drives the meter with (Keysight Truevolt, HP 34401A) |
| `src/remote/` | `opendm858-remote`, remote control over the network: the raw SCPI socket, VXI-11 with its portmapper, mDNS |
| `src/meter/` | `opendm858`, the meter screen and application (`--live`, `--repl`, `--shot`, `--script`), including `tools/ui-server.py`, a browser viewer of the screen |
| `src/render/` | `opendm858-render`: a pixel canvas and the PNG encoder of the screenshots |
| `kernel/sunxi/` | Linux 6.12 and U-Boot for the R40, the boot scripts (FEL, the initramfs), and the installation tools (`emmc-install.sh`, `mkbootimg.py`, `build-gel.py`) |
| `docs/` | the reverse-engineering notes, the build instructions and the verification records |

## Development

- `cargo test` runs the crate tests; the meter screen has a headless mode (`--repl`, `--script`, `--shot`) that
  the tests and the viewer use.
- `src/meter/build.sh test` runs every UI script in `src/meter/tests/` (screenshots in `src/meter/target/test-shots/`);
  CI runs them too and keeps the screenshots as an artifact. A script starts from the default settings, saves none
  (unless `OPEN_DM_STATE_PATH` names a settings file) and runs on a simulated clock, so every run gives the same
  pictures.
- `python3 src/meter/tools/ui-server.py` serves the screen of a running build in a browser at
  `http://localhost:8123` and drives it over the script commands - the way the screenshots above were made.
- `echo dbg > /tmp/opendm858-cmd` on the unit dumps the front end's last decode trace to `/tmp/opendm858.log`;
  `reg rr [vv]` reads and writes HY3131 registers live (`rawcfg` writes a whole configuration row).

## Disclaimer

This is experimental software for a piece of test equipment. It can and will be wrong; it is not calibrated to
any standard; the measurements it shows are as good as the reverse engineering and the meter's own calibration
files, and nothing here is a claim about the accuracy of the instrument. Installing it replaces the meter's
software: the stock system and the meter's data are backed up first and the loader keeps booting the stock, but
the risk is yours. Do not use it for anything that matters.

## Thanks

- **[OOS](https://github.com/dekajoule/oos)** (dekajoule), the open replacement for the Rigol DHO800/DHO900
  oscilloscopes: its architecture, its installer model (the recovery slot of the stock medium, the update
  package, the switch back to stock) and its README are the template this project follows - and its
  `rtw88`/`rtw89` WLAN drivers and stick-testing are what the meter's WiFi runs on.
- **[opendm40](https://github.com/opendm40/opendm40)**, the open firmware for Alientek's DM40 (a multimeter,
  oscilloscope and generator in one), for
  gathering HYCON's notes on the HY3131 - its SPI note explains the chip's lost last bit
  ([docs/datasheet](docs/datasheet)).
- **[NovaOS](https://github.com/Bradyok/novaos-kernel-source)** by Olympian LED, Inc., for publishing the GPL
  source of its Linux port to closely related hardware.
- **Linux** and **Allwinner/Rockchip** for the kernel support, **U-Boot** for the loader, **BusyBox** for the
  userland, **Rust** for everything else.
- **[Slint](https://slint.dev)** for the UI, **[Roboto](https://github.com/googlefonts/roboto-classic)** (Apache
  License 2.0) for its text, and **[DSEG](https://github.com/keshikan/DSEG)** by keshikan (SIL Open Font License
  1.1) for its seven-segment value.
- Rigol, for the DM858 and the DM858 Series manuals - and to the calibrated Fluke and the DM40 on the bench
  that everything here was checked against.

## Licence

[GPL-2.0-or-later](LICENSE).

The meter program links [Slint](https://slint.dev), which an embedded device may use under the GPLv3, so the
`opendm858` binary as built is distributed under the GPLv3 (which GPL-2.0-or-later allows). It embeds three fonts,
all in `src/meter/ui/fonts/` with their licences: Roboto (Apache License 2.0), and DSEG7 Classic and OpenDM858 Segments,
DSEG7's segments cut from its 8 (both SIL Open Font License 1.1). No font of the stock firmware is in the repository
or the binary; other faces for the value are loaded on the meter from `/data/opendm858/fonts`, from files the user
owns (`src/meter/README.md`).
