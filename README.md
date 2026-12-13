# OpenDM858

A free, open Linux and Rust replacement for the software of the **Rigol DM858** 5.5-digit bench multimeter.

OpenDM858 replaces the meter's Android system and its closed `BlueDamsel` app with a mainline Linux kernel and a
small Rust application that runs the meter directly. It boots over USB (FEL) or installs into the stock loader's
recovery slot of the meter's own eMMC - next to the stock system, which keeps booting untouched. Measurements are
real and verified against a calibrated Fluke.

> **Status: working on the unit.** DCV/ACV/DCI/ACI, 2WR/4WR, capacitance, frequency and period all measure; the
> big ones are checked against a Fluke reference (see [docs/dm858-reference-measurements.md](docs/dm858-reference-measurements.md)).
> It is an experiment, not a calibrated instrument - read the [disclaimer](#disclaimer).

<table>
<tr>
<td><img src="docs/images/measure-dark.png" alt="The meter screen: a DC voltage reading, the bar graph and the trend chart in the dark theme"></td>
<td><img src="docs/images/cap-light.png" alt="Capacitance of a 500 µF capacitor in the light theme"></td>
</tr>
<tr>
<td><img src="docs/images/freq-dark.png" alt="Frequency of a 500 Hz generator"></td>
<td><img src="docs/images/menu-display.png" alt="The Display settings: value size, value font and theme"></td>
</tr>
</table>

## Contents

- [What OpenDM858 does](#what-opendm858-does)
- [Supported models](#supported-models)
- [Gallery](#gallery)
- [Status](#status)
- [Using the meter](#using-the-meter)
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
  diode, temperature (thermocouples B/E/J/K/N/R/S/T, RTD, thermistor), frequency and period - with autorange,
  the stock's scan rates, REL/dB/dBm, statistics and a second measurement on screen.
- **The screen**: a 1024×600 software-rendered UI with the big value, the stock-style bar graph, a trend chart
  with MAX/MIN/REL, three themes (dark, light, candy) and selectable value fonts - including the stock meter's
  own seven-segment face and the fonts you add yourself. The chart keeps about 11 hours of history; you can
  scroll and pinch through it, and a double tap blows the chart or the reading up to full screen.
- **Temperature with cheap sensors**: besides thermocouples and RTDs, the Sensor function reads common NTC
  thermistors (or your own R25/B) and a plain 1N4148 diode.
- **Gamma correction**: the panel is heavily non-linear, and without correction the anti-aliased edges of the
  digits and text look ragged. OpenDM858 corrects it out of the box, and you can tune it yourself on a
  calibration screen with a test pattern.
- **The real hardware**: the HY3131 front end through its SPI register protocol (recovered from the stock
  daemon), the front panel keyboard and rotary encoder, touch, the display's brightness, the beeper, the
  595-driven input relays and the RTC.
- **A per-unit calibration**: the meter's own `cali_*.cal` files are copied from its stock partition at boot -
  each meter measures with its own factory calibration, nothing is baked into the image.
- **The usual bench meter behaviour**: a stable DM40-style output rhythm (the reading stands between updates),
  fast autorange (a wrong range is named in half a second), overrange indication, and the counter-window
  restarts of the HY3131 handled the way the stock firmware does.
- **Network**: SSH without a password, SCPI over VXI-11 and a raw socket (port 5025) with a full command
  reference on the meter's web page, and the meter's screen in a web browser (`http://<meter>/`), where
  *System → Remote control* makes the mouse the touch screen. Wired and WiFi can share one subnet.
- **Two small games** for a quiet bench, hidden behind RUN held for two seconds.
- **Safe installation**: the stock system, its calibration and licence live in partitions that are never
  written; OpenDM858 boots from USB or from the recovery slot, and one switch in the menu brings the stock back.

## Supported models

| Model | Hardware | Current |
|---|---|---|
| Rigol DM858 (10 A) | A40i-H (R40) + HY3131 | runs OpenDM858 |
| Rigol DM858E (3 A) | the same, the 10 A circuit absent | runs, the 3 A limit follows the stock's model file |

The model is read from the meter's own `productconfig.ini` (`MODEL = 8458` / `8459`), like the stock app does;
the serial number of the About screen comes from the same file.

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
<td><img src="docs/images/menu-display.png" alt="The Display menu"></td>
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

After a function or range change the meter now waits for fresh conversions that agree before it shows a value
(AC waits at least a second for three in a row), so a stale reading from the old range or a value ten times
off no longer flashes up.

The system runs from RAM (FEL boot) or from the stock loader's recovery slot; it mounts the meter's own rigol
and data partitions - each meter measures with its own factory calibration, copied from `/rigol/data` to
`/data/opendm858/cal` at first boot - and keeps its settings in `/data/opendm858/` across boots.

## Using the meter

Most of this is also on the meter: press HELP for the keys and gestures.

### The trend chart

The chart remembers the last 200 000 readings, roughly 11 hours at the fast rate. Drag along it to scroll back
in time, use the `-`/`+` chips or a two-finger pinch to zoom, and press LIVE to jump back to the newest samples.
When a window holds more samples than the chart has pixels, each column shows the full span of its samples, so
a short spike doesn't vanish. The small chart in the left column shows the same window as a histogram (bins,
mean, standard deviation, count); tap it to swap the two.

The Y axis uses a 1-2-5 step and 4 to 6 grid lines, so the labels read 120, 125, 130 and so on.

Double tap the chart and it takes the whole display, with every grid line labelled and the
current reading in yellow next to the title. Double tap the big reading and you get the value (and the bar
graph, if it is on) at full size. Double tap again, press BACK or the BACK button in the title row to return.

For a fixed Y scale, tap the *Y AUTO* chip on the chart, which opens *Trend Y scale*. Switch it to *Manual* and type the
top and bottom in the unit on screen (for example 4.9 and 5.1 V). The chip then reads *Y MAN*. Each function
keeps its own limits, and switching back to *Auto* restores the automatic scale.

### The value, its size and the rate

Drag the grip between the value and the chart to trade room between them. Pull it down and the value grows;
past its largest size the digits stretch vertically. The rate sets how calm the digits are: they show the mean
of the raw samples over 1 s (Slow), 500 ms (Medium) or 200 ms (Fast), and only a jump of more than a tenth of
the range shows at once. The bar graph and the chart always get every reading. In FREQ and PERIOD the meter also
shows the duty cycle and the pulse width.

*Menu → Limit* sets pass/fail limits, typed on the keyboard. A reading outside them changes colour and beeps.

### SAVE, HELP and PRESET

SAVE writes the history (or just what the chart shows) as CSV with a timestamp for every sample, or the screen
as a PNG. Files go to the USB stick if one is plugged in, otherwise to `/data/opendm858/saves`. SHIFT+2ND is
PRESET. *Display → Bar graph* turns the bar graph off and gives its room to the chart. If the app ever crashes,
the backtrace lands in `/data/opendm858/crash.log`.

### Temperature with NTCs and a diode

The Sensor function reads an NTC thermistor as a 2-wire resistance and works out the temperature with the beta
model. The range button lists popular parts: generic 10k and 100k 3950, Semitec 103AT-2, 104GT-2 and 562CT-4,
Murata NCP18XH103, Vishay NTCLE100E3103, and TDK B57861S and B57560G104. If yours isn't there, pick *NTC
custom...* and enter R25 and B. A 1N4148 works too: the meter measures its forward voltage, and you can set Vf,
the slope and a one-point calibration at a known temperature. The settings page also shows the raw ohms or
volts, and SCPI reads the result in °C.

### Display gamma

The DM858's panel is heavily non-linear. Dark greys come out far too bright, a band of mid codes (roughly 124
to 200) is actually darker than code 124, and everything above about 244 looks the same. Solid colours hide
this, but text doesn't: the fonts are drawn anti-aliased, so every glyph edge is made of in-between shades. On
the raw panel those shades land at the wrong brightness, and strokes look uneven, too thick or oddly shaped.
The "5" of a reading was the first place it showed.

OpenDM858 corrects this in the display controller's gamma table, so it costs no CPU. The table maps each
requested shade onto the panel code that really gives that brightness. It was measured with a webcam pointed
at the screen, and it is switched on by default on every meter. With it, the edge pixels of the digits sit
where the font renderer meant them to, and the type looks the way it does in the web page's copy of the
screen.

*Menu → Display → Gamma* opens a calibration screen with a test pattern (16 grey steps, smooth
ramps in grey, red, green and blue, and line fields whose middle square vanishes when the curve is right) and
nine sliders. Changes show up on the panel as you drag. The numbers on the sliders are the panel codes actually
sent; a small mark shows the factory default (0, 15, 66, 101, 202, 212, 222, 232, 244). You can also turn the
curve off there or reset it. Whatever you set is saved and wins over the default.

If your panel looks different from ours, you can calibrate it with a webcam:
`python tools/dm858/gamma-cal.py --ip <meter> --camera <n> all` shows patterns on the meter, measures them,
and writes and installs `gamma-cal.txt`. That file replaces the built-in table on that meter.

### Small things

- The 1000 V range reads in volts instead of kV.
- One press of the power key saves the settings and shuts the meter down cleanly.
- Continuity beeps on the raw samples with an adjustable hold (0-500 ms), so even a quick touch of the probes is
  audible. The range button lists the thresholds 1, 10, 100 and 1000 Ω, plus your own.

### Games

Hold RUN for two seconds and a picker comes up. Both games are originals with a meter theme. The meter keeps
measuring underneath, and BACK or any key takes you straight back.

- PROBE RUSH: steer a test probe with your finger, catch the symbols of the function asked for and dodge the
  high-voltage spikes. Each spike blows a fuse; three and you read OL. Every eight right catches move you up a
  range, from 100 mV to 1000 V. The beeper plays the sound effects.
- FULL SCALE: a falling-block puzzle on a 10 × 20 register. Clear four rows at once for a FULL SCALE, empty
  the board for an AUTO-ZERO bonus. Every ten counts it moves up a range and falls faster.

The meter saves the best score of each game.

## Getting started

Everything builds on a PC: Rust for `armv7-unknown-linux-musleabihf`, and the kernel and U-Boot in Docker. The
toolchain release is pinned in `rust-toolchain.toml`.

```sh
sudo kernel/sunxi/setup-host.sh          # toolchain, adb, docker, sunxi-fel (once)

cargo test                                           # the Rust crates
kernel/sunxi/build.sh                                # Linux 6.12 for the R40
kernel/sunxi/uboot/build.sh                          # U-Boot
(cd meter && cargo build --release --target armv7-unknown-linux-musleabihf)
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
part is one press back (`Boot Default` off, see [Back to the stock](#back-to-the-stock)). Every method below
ends with the same on-device state.

### 1. From the stock firmware, with a USB stick (no PC needed)

The end-user way. Get `OpenDM858Update.GEL` from the release, put it in the **root of a USB stick**, plug the
stick into the meter and run the stock updater (System/Utility → Update). The stock updater unpacks the
GEL and runs its `shell/do_extract.sh` as root. The screen shows the progress to 100% and the meter reboots
itself into OpenDM858.

The install backs up first: the stock recovery slot to the stick (`opendm858-p10-stock-recovery.img`), and this
meter's stock loader into the meter (`/data/opendm858/opendm858-stock-loader.img`, where *Boot Default* finds it)
and onto the stick (`opendm858-stock-loader.img`; a stick that already holds one - another meter's, or from an
earlier install - keeps it, and this one goes next to it with the date in its name). Keep the stick's files. Files next to the GEL change what
happens:

| File on the stick | Effect |
|---|---|
| `opendm858-stock-default.txt` | install, but keep the stock as the default boot (and the stock loader) |
| `opendm858-no-flag.txt` | install only: leave the default-boot flag alone |
| `opendm858-no-loader.txt` | keep the stock loader (no fast boot) |

### 2. From OpenDM858 itself (System → Install Update)

Put `OpenDM858Update.GEL` on a USB stick, plug it in and press *System → Install Update*: the app opens the
stick in a file browser. Pick the file and confirm *Install this update?*. When the meter boots with our loader and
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

Everything is a dry run until `--yes`. Release assets: `OpenDM858Update.GEL`, `opendm858-boot.img`, `u-boot-sunxi-with-spl.bin`,
`emmc-install.sh`.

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
| OpenDM858 on every power-on | *System → Boot Default* on - it also puts the fast loader back |
| the stock on every power-on | *Boot Default* off - the stock loader comes back from its backup ([Back to the stock](#back-to-the-stock)) |
| recovery key at power-on | hold the recovery key while powering on (the stock loader's own path) |

The whole story, including the boot chain and what to verify on a new unit, is in
[docs/dm858-boot.md](docs/dm858-boot.md).

## Getting back into OpenDM858 from the stock (adb)

With *Boot Default* off the meter boots the stock firmware - OpenDM858 is still there in the recovery slot,
one command away:

```
adb connect <the meter's ip>:55555
adb reboot recovery
```

To make OpenDM858 the boot of every power-on: *System → Boot Default* on. That switch is complete - it also
puts the OpenDM858 loader back into the boot area of the eMMC (the fast ~6 s boot), and switching it off hands
that area back to the stock loader.

## The meter on the network

The meter is a little Linux box on the LAN - the *LAN* chip in the top bar shows its address (DHCP by default; a
fixed address under *System → Network*, e.g. `192.168.50.147`). It is the same device to the router as under the
stock firmware - the wired MAC comes from Rigol's `/rigol/data/mac.conf`, so it gets the same entry and the same DHCP
address - and it is named after its model and serial number, e.g. `DM858-<serial>` or `DM858E-<serial>`.

- **A shell** - logs, scripts, the restore kit ([Restoring the stock firmware](#restoring-the-stock-firmware)):

  ```sh
  ssh root@192.168.50.147        # no password - a trusted network is assumed
  ```

- **WiFi** (a USB dongle): *System → Network → WiFi Config* sets the network and password; *Apply* joins
  it, and the meter **rejoins the saved network at every start**. Plug the stick in at any time - its
  driver comes up with it. The top bar shows the WLAN address as a
  second line under LAN while the dongle is in. Supported sticks (tested with the OOS project's drivers,
  built from a newer kernel beside ours):

  | Stick | Driver | Real throughput |
  |---|---|---|
  | RTL8851BU (Wi-Fi 6, 2.4/5 GHz) | `rtw89` | up to ~80 Mbit/s (USB 2.0 port) |
  | RTL8821AU / RTL8811AU (2.4/5 GHz) | `rtw88` | ~20-30 Mbit/s |
  | RTL8188CUS / RTL8192CU (2.4 GHz, N150; Edimax EW-7811Un and similar) | `rtl8xxxu` | not measured |
  | RTL8188EU (2.4 GHz, N150) | `rtl8xxxu` | ~20 Mbit/s; against some Wi-Fi 6 mesh APs it associates but passes almost no data - use one of the sticks above there |

- **The screen in a browser (Remote UI)**: open `http://192.168.50.147/`; *System → Remote control* lets the
  browser use the meter - see [Remote UI](#remote-ui).

- **SCPI for logging and automation**: the meter app answers the HP 34401A command set with DM858 extensions
  over VXI-11 (`TCPIP::<address>::inst0::INSTR`, found by VISA discovery) and over a raw socket on port 5025.
  While a client is connected the meter goes REMOTE and locks the panel; the REMOTE box in the top bar gives
  the controls back. `*IDN?` can answer as an HP 34401A for software that looks for one (*Menu → Network → SCPI
  ID*). The full reference, with every function, range, resolution and error code, is on the web page under
  *SCPI commands* (`http://<meter>/scpi.html`).

- **Wired and WiFi together**: both can sit in the same subnet. Unplug the cable and the meter stays reachable
  over WiFi, because a link that is down no longer holds on to the route.

## Remote UI

The meter's screen in a browser on your PC or phone - the same picture as the panel. Anyone on the network can
watch it; to use the meter from the browser (the mouse as its touch screen, commands, updates), turn on
*System → Remote control* on the meter. Panel and browser then work side by side; what one does, the other shows.

**How to connect:** open the meter's page in any browser:

```
http://192.168.50.147/
```

Use your meter's IP in place of `192.168.50.147` - it is the *LAN* chip in the top bar of the screen (or
*System → Network*). `OPEN_DM_REMOTE_ADDR` on the meter's command line moves the page to another address or port.

**What the page gives:**

- the screen live, frame by frame as the meter draws it (20 a second), as lossless tiles over a WebSocket.
  Only the parts that changed travel,
  so a watching browser costs the meter little and the page keeps up even with a busy trend; a status line
  under it shows the page's frames a second (and frames merged when it fell behind), the data per frame and on
  the wire, and the decode time;

and with *System → Remote control* **On** (off by default; the setting is remembered):

- the mouse or finger as the touch screen: click the buttons, run the menus, everything works like on the panel;
- the front panel with its LEDs under the screen;
- a screenshot, the history or the chart's window as CSV, and a copy of the reading;
- *Upload & install* for updates without a USB stick (see [Updating](#updating)), and a reboot button.

Scripts and tools can still send script lines (`press FREQ`, `theme candy`, ...) with `POST /cmd`; the page
itself no longer has a command box.

There is no password, like the SSH above - a trusted network is assumed. With *Remote control* off the page
only shows the screen, and the meter refuses the browser's touches, commands and uploads. Watching, the
screenshot, the CSV files and the SCPI reference work either way.

<p align="center">
  <img src="docs/images/update-web.png" alt="The Remote UI page in a browser: the meter's screen live, the command box, and the Upload & install row with the meter asking Install this update?">
</p>

## Choosing what boots

Two things decide it. The **loader** at sector 16 of the eMMC, which the boot ROM starts: the stock loader, or
the OpenDM858 loader the install puts there. And the **flags** the stock loader reads: the `boot-recovery`
command in the `misc` partition (p9) and the magic of the stock `boot` partition (p6), which send it to the
recovery slot - where OpenDM858 lives - instead of the stock system. The OpenDM858 loader boots the recovery
slot whatever the flags say, so with it in place only putting the stock loader back brings the stock back.
*Boot Default* sets both:

| Goal | Do this |
|---|---|
| OpenDM858 right now | `adb reboot recovery` from the stock, or *System → Reboot* in OpenDM858 |
| OpenDM858 on every power-on | *System → Boot Default* on, or `kernel/sunxi/emmc-install.sh default us` |
| The stock on every power-on | *System → Boot Default* off, or `emmc-install.sh default stock` ([Back to the stock](#back-to-the-stock)) |
| The stock right now | with the stock loader in place: `emmc-install.sh switch normal`; with the OpenDM858 loader: *Boot Default* off |
| FEL (boot over USB, no install) | `adb reboot efex` from the stock, `/sbin/reboot-efex` from OpenDM858, or `efex` in the U-Boot serial shell |

Nothing clears itself, so with *Boot Default* off the meter is exactly the stock again, and the recovery slot
sits unused next to it. In OpenDM858, *System → Boot Default* shows what the meter boots at power-on, read from
the loader and the flags; `emmc-install.sh show` and `emmc-install.sh loader show` print both.

## Restoring the stock firmware

If the meter keeps booting OpenDM858 and *Boot Default -> Stock* does not bring the stock
firmware back (and you have no stock-loader backup on the device), use the self-contained
recovery kit in [`restore-stock/`](restore-stock/) (`dm858-stock-loader.img` + script + guide).
It restores the stock loader over SSH from a running OpenDM858 and is a dry run by default.

## Back to the stock

*System → Boot Default* off makes the stock boot again. With the OpenDM858 loader at sector 16 (the GEL install
puts it there) the stock loader has to come back from its backup: the copy the install keeps in the meter, or
`opendm858-stock-loader.img` from the install stick - plug the stick in before pressing. Nothing is written
until a good backup is found: 4 MiB with the stock loader in it, not one taken after the install (that holds
the OpenDM858 loader). Only the loader area goes back, from sector 16 on; the partition table in sectors 0 and 1
stays as it is.

Then restart it (*System → Reboot*): OpenDM858 restarts through the front-panel microcontroller, which
power-cycles the whole meter, so the stock comes up as from power-on.

## Updating

The app updates itself: put `OpenDM858Update.GEL` on a USB stick, press *System → Install Update*, pick the
file in the browser and confirm. The update's loader goes in first when the meter boots with ours and it differs;
then the recovery slot is rewritten - the system runs from RAM, so this is safe - and the meter restarts into the
new version. The stock-side GEL installer updates the same way, and so does `emmc-install.sh install
opendm858-boot.img --yes` over ssh (method 3), with `u-boot-sunxi-with-spl.bin` in the same folder. A power cut
while an update writes leaves the previous system, the new one or the stock; only a cut in the few milliseconds
the loader's first sectors take leaves the meter waiting on USB for a PC (FEL). See
[docs/dm858-boot.md](docs/dm858-boot.md#updating-opendm858).

Over the network, no stick needed - **update through Remote UI** ([what it is](#remote-ui)):

1. On the meter: *System → Remote control* → **On** (it is off by default).
2. On your PC, open the meter's page in a browser: **`http://192.168.50.147/`**
   (your meter's IP is the *LAN* chip in the top bar).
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
  frequency and period measurements live on ([docs/dm858-hy3131.md](docs/dm858-hy3131.md));
- the calibration file format (`cali_{func}_{range}.cal`) and the per-unit data of the rigol partition
  ([docs/dm858-storage.md](docs/dm858-storage.md));
- the stock loader's environment and boot paths, and the update package format
  ([docs/dm858-boot.md](docs/dm858-boot.md));
- the front panel keyboard protocol over UART3 (`FA .. AF` frames, CRC-7/MMC).

The kernel is a mainline Linux 6.12 port with a board device tree, the JD9365 display pipeline and the R40
DSI/TCON support ([docs/dm858-kernel.md](docs/dm858-kernel.md)); U-Boot is built from mainline sources and is
loaded over FEL or by the stock loader. The meter's screen is drawn with Slint; how it is built, and how to add a
screen, is in [docs/ui.md](docs/ui.md). How fast it runs - boot, screen drawing, CPU load, temperature, memory and
size - is measured in [docs/performance.md](docs/performance.md). What the SoC's parts are used for and what not, with
the measurements behind it, is in [docs/components/](docs/components/) - e.g. why neither the Ethernet nor the SPI uses
DMA ([docs/components/DMA.md](docs/components/DMA.md)).

## Repository layout

| Directory | What it is |
|---|---|
| `hal/` | `opendm858-hal`, the hardware layer: the HY3131 front end and its configuration tables, the stock calibration decode, the 595 relays, the front panel |
| `dmm/` | `opendm858-dmm`, the measurement domain: functions, ranges, autorange, REL/dB/dBm/statistics, SCPI (Rigol, Agilent 34401A, Fluke 45) |
| `dmmd/` | `opendm858-dmmd`, a standalone SCPI daemon (the meter app has its own SCPI server built in) |
| `meter/` | `opendm858`, the meter screen and application (`--live`, `--repl`, `--shot`, `--script`), including `tools/ui-server.py`, a browser viewer of the screen |
| `render/` | `opendm858-render`: a pixel canvas and the PNG encoder of the screenshots |
| `tools/dm858/` | PC tools: `dm858.ps1` (back up, install, update, restore over the network) and `gamma-cal.py` (webcam calibration of the panel) |
| `kernel/sunxi/` | Linux 6.12 and U-Boot for the R40, the boot scripts (FEL, the initramfs), and the installation tools (`emmc-install.sh`, `mkbootimg.py`, `build-gel.py`) |
| `docs/` | the reverse-engineering notes, the build instructions and the verification records |

## Development

On Windows, a handful of batch files in the repository root cover the daily work:

| File | What it does |
|---|---|
| `build.bat`, `test.bat` | build the PC preview; run the tests of every crate and every UI script |
| `run.bat` | a preview window on the PC with the front panel drawn under the screen and a simulated input that drifts, gets noisy, goes open or touches |
| `build-firmware.bat` | builds the firmware in WSL |
| `dm858-backup.bat` | a complete, checksum-verified backup of the meter (read only) |
| `dm858-install.bat`, `dm858-update.bat` | install into the recovery slot only (the Rigol software stays); update from whichever system the meter runs |
| `dm858-boot.bat opendm858` / `stock` | switch which system the meter boots |
| `dm858-status.bat`, `dm858-restore.bat` | which system runs and what the recovery slot holds; write partitions back from the newest backup, verified |

They all call `tools/dm858/dm858.ps1` and take `-Ip <meter>`. `opendm858 --serve [PORT]` runs the app headless on
a PC, with the web page and SCPI, so you can try clients without a meter.

- `cargo test` runs the crate tests; the meter screen has a headless mode (`--repl`, `--script`, `--shot`) that
  the tests and the viewer use.
- `meter/build.sh test` runs every UI script in `meter/tests/` (screenshots in `meter/target/test-shots/`); CI runs
  them too and keeps the screenshots as an artifact. A script starts from the default settings, saves none (unless
  `OPEN_DM_STATE_PATH` names a settings file) and runs on a simulated clock, so every run gives the same pictures.
- `python3 meter/tools/ui-server.py` serves the screen of a running build in a browser at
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
- **[opendm40](https://github.com/opendm40/opendm40)**, the open firmware for the Rigol DM40 bench multimeter: the DM40 on the bench defined the
  measurement rhythm of the readings (the capacitance output stands and updates the way the DM40's does) and
  the numbers everything here was checked against.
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
`opendm858` binary as built is distributed under the GPLv3 (which GPL-2.0-or-later allows). It embeds two fonts,
both in `meter/ui/fonts/` with their licences: Roboto (Apache License 2.0) and DSEG7 Classic (SIL Open Font License
1.1). No font of the stock firmware is in the repository or the binary; other faces for the value are loaded on
the meter from `/data/opendm858/fonts`, from files the user owns (`meter/README.md`).
