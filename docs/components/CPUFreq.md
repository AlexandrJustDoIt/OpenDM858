# CPU speed (cpufreq) on the DM858

**The CPU runs at one speed, its highest: 1200 MHz. cpufreq is in the kernel and works - the speeds, their voltages,
the throttling - but the init script fixes the speed with the `performance` governor, because every change of speed
holds the measurement up for milliseconds.** This page records what is there and what was measured, so that scaling
can be switched on again with the facts at hand. Every figure is from a DM858 booted from RAM over FEL, mainline
Linux 6.12.

## What is in the kernel

- **cpufreq-dt, one policy for the four cores.** The speeds are mainline's R40 table (`sun8i-r40-cpu-opp.dtsi`):
  720, 912, 1008, 1104 and 1200 MHz. The voltages are the stock firmware's for this chip - 1.04, 1.14, 1.18, 1.26 and
  1.32 V on the PMIC's DCDC2, 20-40 mV above mainline's: the board DTS says why.
- **The rail's settling:** `regulator-settling-time-up-us = <175>` on DCDC2. `regulator-ramp-delay` breaks DCDC2's
  registration on the AXP22x, so it is not used.
- **Throttling:** the SoC's thermal zone has a passive trip at 80 degrees whose cooling device is `cpufreq-cpu0`, and
  the critical trip (115) shuts down. With one busy loop pinned to each core at up to 1200 MHz the SoC reached 80
  degrees after 167 s and then held 78.4-80.3, the speed stepping down to 1104 and 1008 MHz
  ([performance.md](../performance.md), CPU speed). The cooling device caps the policy's highest speed whatever the
  governor; with `performance` the CPU runs at the cap.
- **schedutil's rate limit:** with its default (3.3 ms, 1.5 times the transition latency) schedutil changed the speed
  in 76 of 100 samples 0.1 s apart; a 20 ms limit kept what scaling saves at about a third of the PMIC writes
  ([performance.md](../performance.md)).

## Why the speed is fixed

A change of speed writes the PMIC over I2C (some five interrupts of the I2C bus a write) and relocks the CPU's PLL,
and while the PLL locks every core runs from the 24 MHz oscillator. Whatever runs then crawls - among it the reads
of the HY3131, which the measurement makes on a schedule (a result every 6.25 ms on DCV) and which must not run into
the next result. Measured 2026-12-10, the app running, single SPI reads of the HY3131's `INTF` register 1 ms apart
for 10 s:

| Governor | Median read | 99th percentile | Worst | Reads over 2 ms | PMIC bus interrupts |
| --- | --- | --- | --- | --- | --- |
| schedutil, 20 ms rate limit | 74 us | 5.9 ms | 8.5 ms | 415 of 6422 | 186 a second |
| performance (1200 MHz) | 60 us | 0.23 ms | 2.2 ms | 1 of 8551 | none |

Moving the SPI controller's interrupt from CPU0 to CPU3 made it worse, not better: the holdups are the speed changes,
not interrupts sharing a core.

What the fixed speed costs, the same day, the app running: the SoC at 51-52 degrees over five minutes, where it ran
at 49-52 with schedutil; the app's whole process at 24 % of a core.

## Switching scaling back on

At run time:

```sh
echo schedutil > /sys/devices/system/cpu/cpufreq/policy0/scaling_governor
echo 20000 > /sys/devices/system/cpu/cpufreq/schedutil/rate_limit_us
```

To make it the default, the same in place of the `performance` line in `src/initramfs/files/etc/init.d/rcS`. Before that
pays, the measurement must ride out the holdups: a change of speed that does not detour through the 24 MHz oscillator,
or changes only while nothing is measured.

## Measuring it again

- **The holdups:** single SPI reads some 1 ms apart, each timed on its own; the tail tells - median, 99th and 99.9th
  percentiles, the worst, how many over 2 ms. An average hides them.
- **The speed changes:** the I2C bus's interrupts in `/proc/interrupts` (`mv64xxx_i2c`) count the PMIC's writes.
- **One setting at a time,** at run time on one boot: the governor in `scaling_governor`, an interrupt's core in
  `/proc/irq/N/smp_affinity`.
- **The temperature:** `/sys/class/thermal/thermal_zone0/temp` every 30 s for five minutes, after the app has run a
  while.
