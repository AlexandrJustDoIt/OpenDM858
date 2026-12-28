<h1 align="center">OpenDM858</h1>

<p align="center">Free, open software for the Rigol DM858 and DM858E bench multimeters</p>

<p align="center">
  <a href="https://github.com/AlexandrJustDoIt/OpenDM858/releases/latest"><img src="https://img.shields.io/github/v/release/AlexandrJustDoIt/OpenDM858?color=blue" alt="The newest release"></a>
  <a href="https://github.com/AlexandrJustDoIt/OpenDM858/actions/workflows/ci.yml"><img src="https://github.com/AlexandrJustDoIt/OpenDM858/actions/workflows/ci.yml/badge.svg?branch=develop" alt="The state of the tests"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--2.0--or--later-blue" alt="Licence: GPL-2.0-or-later"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/measure-dark.png">
  <img src="docs/images/measure-light.png" alt="The meter's screen: a DC voltage in large digits with its error limit, a bar graph, and a minute of readings as a curve">
</picture>

<p align="center">
  <a href="https://github.com/AlexandrJustDoIt/OpenDM858/wiki"><b>Manual</b></a>&emsp;&emsp;
  <a href="#install"><b>Install</b></a>&emsp;&emsp;
  <a href="https://github.com/AlexandrJustDoIt/OpenDM858/releases"><b>Releases</b></a>&emsp;&emsp;
  <a href="https://www.eevblog.com/forum/testgear/opendm858-an-open-firmware-for-the-rigol-dm858dm858e-bench-multimeter/"><b>Forum</b></a>
</p>

OpenDM858 replaces the meter's Android system and its measurement app with Linux and one small program, written in Rust.
It installs next to the stock software, which stays on the meter, and a setting chooses which of the two starts. It
measures with the meter's own factory calibration.

## What it does

- **Every function of the meter**, with the error limit from Rigol's data sheet beside the reading.
- **DC and AC power**, which the stock software does not have: the watts, the volts and amps behind them, and the
  energy over time.
- **Sensors of your own.** Anything that gives a voltage, a current, a resistance or a frequency can read in its own
  unit, such as bar or %RH.
- **A trend, a histogram, statistics and a limit test** under the reading.
- **The meter on your network.** Its screen opens in a web browser, programs control it over SCPI, and it offers you
  its own updates.
- **Files on a USB stick:** every reading in a log, and pictures of the screen.

## Screenshots

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/energy.png" alt="DC power: 0.314 W from 3.71 V and 84.59 mA, and under it the energy, the charge, the averages and the time"><br><b>Power and energy.</b> A battery through a load, in watts, watt-hours and amp-hours.</td>
<td width="50%" valign="top"><img src="docs/images/limits.png" alt="The limit test: a large green PASS, seven parts passed and one failed, and the two limits"><br><b>Limit test.</b> PASS or FAIL for part after part, and a count of each.</td>
</tr>
<tr>
<td valign="top"><img src="docs/images/sensor.png" alt="A pressure sensor reads 4.981 bar from a current of 12 mA"><br><b>Sensors of your own.</b> A pressure sensor that gives a current reads in bar.</td>
<td valign="top"><img src="docs/images/histogram.png" alt="A minute of readings of 5 V as a histogram"><br><b>Histogram.</b> How the readings of a minute spread.</td>
</tr>
<tr>
<td valign="top"><img src="docs/images/curtain.png" alt="The curtain: switches, the brightness and the meter's state on the left, messages on the right"><br><b>The curtain.</b> Pull it down for switches, the meter's state and its messages.</td>
<td valign="top"><img src="docs/images/measure-candy.png" alt="The main screen in purple, pink and green"><br><b>Themes.</b> Dark, light, or something louder.</td>
</tr>
</table>

## Install

> [!WARNING]
> Installing replaces the software your meter starts. The stock software stays on the meter, and backups are made
> first, but the risk is yours. Read the [disclaimer](#disclaimer) before you begin.

1. Download [OpenDM858Update.GEL][download] and copy it to a USB stick formatted as FAT32. Leave 40 MB free on it for
   the backups.
2. Plug the stick into the meter, and start an update in the stock software's system settings, as you would for one
   from Rigol.
3. Wait until the meter restarts into OpenDM858. Keep the files that the installer leaves on the stick. They are your
   backups.

To go back, open *System* in the settings and set *Starts with* to *Stock*. The manual shows
[the other ways to install][installing] and [how the two share the meter][boots].

## Supported models

The **Rigol DM858**, up to 10 A, and the **Rigol DM858E**, up to 3 A, or 10 A with [other fuses][fuses]. OpenDM858 finds
out by itself which of the two it runs on.

## Status

OpenDM858 is experimental. It runs on real meters, and what is still open is in the [to-do list](docs/todo.md).

This page describes the newest code. What your meter lacks comes with the next release.

## Documentation

- **[The manual][manual]** is for everybody who uses the meter: the [first steps][first-steps], every
  [function][functions], [remote control][scpi], and [what to do when something is wrong][troubleshooting].
- **[The engineering notes](docs/)** say how the meter works inside, and what was measured to find out. The manual has
  [an index][notes] of them.

## For developers

You can try OpenDM858 without a meter. With [Rust](https://rustup.rs) and a C compiler on your computer:

```sh
git clone https://github.com/AlexandrJustDoIt/OpenDM858.git
cd OpenDM858
cargo run -p opendm858 -- --serve
```

Open the address it prints in a browser, and you have the meter's screen with a simulated input. The manual goes on from
there: [building everything][building], [testing and sending a change][workflow], and [how the parts fit][architecture].

Problems and ideas are welcome as [issues][issues]. Pull requests go to the `develop` branch.

## Disclaimer

This is experimental software for a piece of test equipment, and it is neither made nor supported by Rigol. It can and
will be wrong. It is not calibrated to any standard: its readings are as good as the meter's own calibration files and
our understanding of the hardware, and nothing here is a claim about the accuracy of your instrument. Installing it is
at your own risk. **Do not use it for anything that matters.**

The manual has the [limits of the instrument, and how to measure safely][safety].

## Thanks

- **[OOS](https://github.com/dekajoule/oos)** by dekajoule, the open software for Rigol's DHO800 and DHO900
  oscilloscopes. OpenDM858 follows its architecture and its way of installing, and uses its Wi-Fi drivers.
- **[opendm40](https://github.com/opendm40/opendm40)**, the open firmware for Alientek's DM40, for gathering HYCON's
  notes on the measuring chip.
- **[NovaOS](https://github.com/Bradyok/novaos-kernel-source)** by Olympian LED, Inc., for the source of its Linux port
  to closely related hardware.
- **Linux**, with **Allwinner** and **Rockchip** for the support of the hardware, **U-Boot**, **BusyBox** and **Rust**.
- **[Slint](https://slint.dev)**, which draws the screen, and its fonts
  **[Roboto](https://github.com/googlefonts/roboto-classic)** and **[DSEG](https://github.com/keshikan/DSEG)** by
  keshikan.
- **Rigol**, for the DM858 and its manuals.

## Licence

[GPL-2.0-or-later](LICENSE).

The meter's program links [Slint](https://slint.dev), which an embedded device may use under the GPLv3. The `opendm858`
binary as built is therefore distributed under the GPLv3, which GPL-2.0-or-later allows. The fonts in it are Roboto
(Apache License 2.0), DSEG7 Classic and OpenDM858 Segments (both SIL Open Font License 1.1). Their licences are in
[src/app/meter/ui/fonts](src/app/meter/ui/fonts/).

[architecture]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Architecture
[boots]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Choosing-what-boots
[building]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Building-from-source
[download]: https://github.com/AlexandrJustDoIt/OpenDM858/releases/latest/download/OpenDM858Update.GEL
[first-steps]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/First-steps
[functions]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Measurement-functions
[fuses]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Measuring-current#3-a-or-10-a
[installing]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Installing
[issues]: https://github.com/AlexandrJustDoIt/OpenDM858/issues
[manual]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki
[notes]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Engineering-notes
[safety]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Safety-and-disclaimer
[scpi]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Remote-control-with-SCPI
[troubleshooting]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Troubleshooting
[workflow]: https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Development-workflow
