# OpenDM858 0.0.8

The first stable version. It keeps every calibration measurement with its date, takes sensors of your own, and shows the wiring of every function. Several readings that were wrong are corrected.

## Before you update

- **DC power with SENSE:** the lead from the load's minus goes to SENSE HI now, and SENSE LO stays empty. Settings > Help shows the wiring. (#138)
- **Your own calibration points on the 50 MΩ range:** delete them and measure them again. The scale of that range was wrong, and they would now read twice the value. (#129)
- **Your own calibration points on DC current's 3 A range:** measure them again on the 1 A range, which the 3 A range now reads by. On a DM858E, measure AC current's 3 A points again too. (#150)

## New

- **Calibration:** every range shows the factory's points and all your own measurements, each with its date and uncertainty. You choose which one counts. Settings > Calibration. (#113)
- **Help:** a page for every function draws where the leads go. The pages on current and on power lead through a measurement step by step. Settings > Help. (#113, #121)
- **Your own sensors:** a curve through your points turns volts, current, resistance or frequency into the sensor's own unit. Settings > Measurement > User sensors. (#121)
- **More temperature sensors:** RTDs on the 385, 391 and 392 curves with an R0 from 49 to 2100 Ω, the YSI 44000 thermistors, four wires, and a cold junction at a temperature you type. (#119, #120)
- **Current fuses, 3 A or 10 A:** a DM858E with 10 A fuses can measure up to 10 A. Settings > Measurement > Advanced tells the meter which fuses it has. (#151)
- **Current with 5.5 digits** at every rate. (#149)
- **DC volts up to 14 V on the 10 V range** when you set it by hand. (#144)
- **Too much current on a range up to 100 mA:** after 2 s the meter takes it off the small shunts and shows how much flows. Over 7 A it counts down the 30 s that Rigol allows. (#145)
- **If the program stops or hangs,** the current is taken off the small shunts and the program starts again. (#143)
- **Two update channels:** Stable, and Early for new versions before they are stable. Settings > Updates > Older versions goes back to an earlier stable version, once there is one. (#152)
- **Files, date and network:** the USB stick as a sortable list, a calendar and a clock dial to set the time, and a name of your own for the meter. (#114, #115)

## Corrected readings

What OpenDM858 0.0.7 and older read wrong, so that you can judge what you measured with them:

- **Resistance on the 50 MΩ range:** half of the value. (#129)
- **Frequency and period:** several hertz off at 50 Hz. On AUTO, mains hum could read more than 10 kHz. On the 100 V and 750 V ranges, weak signals could read half. (#130, #135)
- **Duty cycle of signals over 4 V:** a duty cycle of 40 % could read 65 %. (#133)
- **AC volts below 50 Hz:** 3 % too high at 45 Hz, 22 % too low at 30 Hz. (#131)
- **DC volts and DC current right after AC volts, frequency, capacitance or power:** too high for some seconds, by up to 14 mV on the 10 V range and 16 mA on 3 A. (#134)
- **Current while a voltage is on the V jack:** up to 1.7 A that did not flow. (#137)
- **AC current and power of a load that draws pulses:** as little as half. The meter now takes a larger range or shows OL. (#140)
- **AC power from the 1 A range up:** its current was 1 mA to 8 mA off. (#139)
- **AC current and power on a DM858E's 3 A range:** about a third. (#150)

## Improved

- **Power on AUTO** has its first reading after 2 to 5 s, not up to 16 s. (#141)
- **While the first reading is on its way,** the display shows a moving pattern, not dashes. (#142)
- **Power without its own calibration** says "Uncalibrated" beside the reading. (#147)
- **Remote control:** a command sent right before the connection closes still runs, FREQ:APER and PER:APER take effect, and the address shown is the meter's own. (#116, #130, #132)
- **Remote page:** other web sites can no longer send commands to the meter through your browser. (#116)
- **Dark screen with the backlight on:** the memory is now set up as Rigol's software does it, and the meter that had this fault has not shown it since. If your screen goes dark, please report it. (#123)
- **The kit that brings back Rigol's loader** writes only the loader, not the partition table before it. (#125)

## Installing

- **From OpenDM858 0.0.6 or 0.0.7:** Settings > Updates > Check now, then DOWNLOAD. Older versions update from a USB stick.
- **From Rigol's software:** copy `OpenDM858Update.GEL` to a USB stick and start the update in its system settings. [Installing](https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Installing) shows each step.
- **Leave the meter switched on until it has restarted by itself.** A power cut in between can leave it dark, and the manual says [what to do then](https://github.com/AlexandrJustDoIt/OpenDM858/wiki/Updating#if-the-power-fails-during-an-update).

## Files

- `OpenDM858Update.GEL` is the update. It is the only file most people need.
- `opendm858-boot.img`, `u-boot-sunxi-with-spl.bin` and `emmc-install.sh` install from a computer, over SSH.
- `restore-stock.sh`, `restore-stock.bat` and `dm858-stock-loader.img` bring back Rigol's loader.

On GitHub: [every change since 0.0.7](https://github.com/AlexandrJustDoIt/OpenDM858/compare/42d52c9...v0.0.8), and [what is still open](https://github.com/AlexandrJustDoIt/OpenDM858/blob/develop/docs/todo.md).
