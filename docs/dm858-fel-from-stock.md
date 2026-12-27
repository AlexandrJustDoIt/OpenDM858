# Launching and booting OpenDM858 over FEL from stock (DM858)

A guide for the OpenDM858 repository: building userspace/initramfs and booting Linux 6.12 + `opendm858` in RAM over
Allwinner FEL **from the stock Android** on the Rigol DM858 (A40i/R40).

**Important:** a FEL boot installs nothing; a power cycle boots what the instrument's eMMC holds. It does write the data
partition (`/data/opendm858`), except from a test image (section 8). You act at your own risk: the booted system
switches the relays and the front end like an installed one (section 8).

## 1. What you need on the host
- A Linux host with USB access to the instrument.
- The OpenDM858 repository (branch `develop`).
- Tools:
  - `adb` (Android platform-tools) - to enter FEL from stock (`reboot efex`).
  - `lsusb`, `python3`, `docker` - for `src/kernel/sunxi/fel-boot.sh` / `src/kernel/sunxi/fel-cycle.sh` (on first run
    `sunxi-fel` is prepared/built; the repository may already contain a ready `src/kernel/sunxi/.fel-tool/sunxi-fel`).
  - A UART adapter on the SoC console (usually `/dev/ttyUSB0`, CH340, 115200 8N1) - for logging/debugging
    (`src/kernel/sunxi/uart-capture.sh`).
  - To rebuild userspace/initramfs: Rust target `armv7-unknown-linux-musleabihf`, `arm-linux-gnueabihf-gcc`, `python3`
    (see `src/kernel/sunxi/initramfs.sh`).
  - To rebuild the kernel/modules: `docker` and the scripts `src/kernel/sunxi/build.sh` /
    `src/kernel/sunxi/build-fast.sh`.
- Permissions for USB/UART (udev, or run with the required privileges). FEL uses the USB device `1f3a:efe8`.

## 2. USB device states (how to tell them apart)

Check:
```bash
lsusb | grep -E '1ab1|1f3a'
```

| USB ID | State | What to do |
|---|---|---|
| `1ab1:210a` Rigol Technologies DM858 | Stock Android is running | Connect over ADB and send it to FEL (`reboot efex`) or enter FEL in hardware |
| `1f3a:efe8` Allwinner FEL | FEL mode (SoC USB bootloader) | You can run `fel-boot.sh` right away |
| Neither | No link/powered off/rebooting/cable problem | Check the cable, power, UART, then retry |

A power cycle ends a FEL session or a boot from RAM: the instrument starts what its eMMC holds.

## 3. Build (before booting)

### 3.1 Userspace (`opendm858`) for ARM
From the repository root:
```bash
cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf
```
Artifact: `src/app/target/armv7-unknown-linux-musleabihf/release/opendm858`

### 3.2 Initramfs (required after changing `opendm858`/rcS)
`fel-boot.sh` loads an initramfs that contains `opendm858` and the display modules (from `out/base/modules.tar.gz`). If
the initramfs is older than the built modules, `fel-boot.sh` (by default) refuses to run.
```bash
src/kernel/sunxi/initramfs.sh
# result: src/kernel/sunxi/initramfs.cpio.zst (fel-boot.sh loads it and the install image carries it) and .cpio.gz
```
The `rcS` in the initramfs sets up the environment, sets PE5 (analog_power), waits for the display (`/dev/fb0`, its
console), then starts `/opendm858 --live --display --device /dev/spidev0.0 --actuate-hy3131 --actuate-595`: the meter
with its real front end and relays. Without a spidev it starts the simulated front end instead. Extra arguments:
`OPEN_DM_EXTRA_ARGS`.

### 3.3 Kernel/DTB/modules (if kernel/patches/dts changed)
- First full build (once, fills the docker volume): `src/kernel/sunxi/build.sh`
- Incremental cycle (rebuilds and updates the initramfs): `src/kernel/sunxi/build-fast.sh`

Default artifacts: `src/kernel/sunxi/out/base/zImage`, `src/kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb`,
`src/kernel/sunxi/out/base/System.map`, modules in `src/kernel/sunxi/out/base/modules/`.

## 4. Entering FEL from stock (main method - ADB)

### 4.1 Connecting ADB
1. Connect the DM858 to the host over USB; make sure the instrument is in stock: `lsusb` shows `1ab1:210a`.
2. Connect ADB (the project scripts use network ADB):  
   ```bash
   adb connect 192.168.50.147:55555
   adb devices
   ```  
   Expected: `192.168.50.147:55555    device`.
3. If ADB does not come up: check that the instrument is in stock, that the address/network are reachable, that the ADB
   server is fine (`adb kill-server && adb start-server`), and that network ADB is enabled on the instrument. The
   address may differ from the one given in `src/kernel/sunxi/fel-cycle.sh`.

> Note: `src/kernel/sunxi/fel-cycle.sh` hard-codes `192.168.50.147:55555`. If the IP is different, do the steps by hand
> (see below) or adapt the script temporarily.

### 4.2 Switching stock to FEL
From stock over ADB:
```bash
adb -s 192.168.50.147:55555 shell reboot efex
```
After a few seconds the USB device should change to FEL:
```bash
lsusb | grep -E '1ab1|1f3a'
# expected: 1f3a:efe8 Allwinner ...
```
If needed, make sure `sunxi-fel` sees the device:
```bash
LD_LIBRARY_PATH=src/kernel/sunxi/.fel-tool src/kernel/sunxi/.fel-tool/sunxi-fel version
```

### 4.3 Alternatives (if ADB is unavailable)
- Hardware entry to FEL/bootloader at power-on (if the board has a suitable button/pad) - depends on the revision;
  without ADB this is the main manual path. Once `1f3a:efe8` appears, use `fel-boot.sh`.
- If the SoC is stuck in a "dirty" FEL session after a hung boot, `fel-cycle.sh` can do a USB reset of the FEL device
  (via `lsusb`/`USBDEVFS_RESET`) and wait for the return to Android - but an automatic repeated `reboot efex` still
  needs ADB.

## 5. Loading images over FEL

Required files (default paths, see `fel-boot.sh`):  
- `src/kernel/sunxi/uboot/out/u-boot-sunxi-with-spl.bin`
- `src/kernel/sunxi/out/base/zImage` (without a DTB appended)
- `src/kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb`
- `src/kernel/sunxi/initramfs.cpio.zst`

Load addresses - the standard U-Boot layout for sunxi, from `src/kernel/sunxi/layout.env`: U-Boot `0x4a000000`, kernel
`0x42000000`, DTB `0x43000000`, uEnv `0x43100000`, initrd `0x43400000`. U-Boot copies nothing (`initrd_high`,
`fdt_high`): the kernel unpacks the archive where it was loaded, as on an installed instrument.
`IMG=out/opendm858-boot.img src/kernel/sunxi/fel-boot.sh` loads the install image at the addresses from its header.

### 5.1 Option A - automatic cycle (recommended): `fel-cycle.sh`
It does: wait for the device (Android/FEL), recovery from a stale FEL if needed, `adb connect` + `reboot efex`, wait for
a ready FEL, start UART capture, `fel-boot.sh`, log stream/summary.
```bash
# from the repository root
src/kernel/sunxi/fel-cycle.sh /tmp/uart.log
```
- Requires ADB reachable at `192.168.50.147:55555` when the device is in stock.
- On completion/idle it prints the log tail with markers (`opendm858 init`, `disp_init finish`, panic/trace, etc.).

### 5.2 Option B - FEL boot only (the device is already in `1f3a:efe8`)
```bash
src/kernel/sunxi/fel-boot.sh
```
- Checks that the files exist; refuses if the default initramfs is older than `out/base/modules.tar.gz` (protection
  against loading an old driver). Path overrides: `UBOOT=... ZIMAGE=... DTB=... INITRAMFS=...`.
- The transfer is done in one `sunxi-fel` session: `spl` -> `write` kernel/dtb/initrd -> `exe` U-Boot.
- A test image writes nothing to the eMMC, and with the FEL guard comes back to FEL when the host stops answering:
  `GUARD_NET=1 src/kernel/sunxi/test-image.sh`, then `INITRAMFS=src/kernel/sunxi/out/test/initramfs.cpio.zst
  src/kernel/sunxi/fel-boot.sh` (see section 8).

### 5.3 Connecting over UART

The kernel/userspace console is the SoC's **UART0** (`ttyS0` on the target system), **115200 8N1**, with no
hardware/software flow control.

#### Hardware connection
- Connect a USB-UART adapter (for example CH340/CP2102/FTDI in **3.3V TTL** mode) to the UART0 console pins on the DM858
  board: **GND-GND**, adapter RX -> board TX, adapter TX -> board RX (crossed).
- Levels are **3.3V TTL**. Do not use interfaces with RS-232 levels (+/-12 V) and do not apply 5V to the inputs unless
  the adapter/board are rated for it.
- The exact location of the UART0 pins/test points depends on the board revision; check the
  markings/schematic/measurements. Do not short adjacent pins.

#### Host device and permissions
- After connecting, the adapter usually appears as `/dev/ttyUSB0` (sometimes `/dev/ttyUSB1`, `/dev/ttyACM0`, etc.).
  Check: `dmesg | tail`, `ls /dev/ttyUSB* /dev/ttyACM* 2>/dev/null`.
- You need permissions on the serial port (group `dialout`/`uucp` or udev rules; or run with elevated privileges).

#### Non-interactive log capture
To record the log to a file (without interactive input), use the script:
```bash
# [seconds] [file], the device defaults to /dev/ttyUSB0
src/kernel/sunxi/uart-capture.sh 120 /tmp/opendm858-uart.log
# or with another port
UART=/dev/ttyUSB1 src/kernel/sunxi/uart-capture.sh 120 /tmp/opendm858-uart.log
```
Do not run capture and an interactive terminal on the same port at the same time.

### 5.4 Interactive shell access after booting our kernel

For interactive work, connect a terminal program to the same UART port (115200 8N1), **before** or during boot:

```bash
# examples (pick the utility you have installed, change the port if needed)
picocom -b 115200 /dev/ttyUSB0          # exit: Ctrl-A, then Ctrl-X
screen /dev/ttyUSB0 115200              # exit: Ctrl-A, then k (y)
tio /dev/ttyUSB0 -b 115200
minicom -D /dev/ttyUSB0 -b 115200
python3 -m serial.tools.miniterm /dev/ttyUSB0 115200  # needs pyserial
```

What to expect after a successful FEL boot:
- The console shows messages from U-Boot, the Linux 6.12 kernel (`console` on UART0) and the initramfs (`opendm858 init:
  ...`).
- In our initramfs the busybox init runs `/etc/init.d/rcS`, and then keeps respawning the shell on the serial console:
  `ttyS0::respawn:/bin/sh`.
- When initialization finishes, the marker `opendm858 init: shell available on ttyS0` is printed - an interactive shell
  (busybox `sh`) is available on `ttyS0` for debugging.

Practical notes:
- `opendm858` (UI on the panel, `--display`) starts in the background, and its stdout/stderr go to `/dev/ttyS0`, so UI
  output can be interleaved with the prompt/commands. Press Enter to see the prompt, and type commands as usual.
- For the usual environment you can run `. /etc/profile` (PATH, prompt `dm858#`).
- Useful commands: `dmesg`, `ls /dev/spidev*`, `lsmod`, `cat /proc/fb`, `ps`, `mount`, and the utilities present in the
  initramfs (`devmem`, `opendm858`, `reboot-efex`, etc.). Note that the main `opendm858` instance is already running.
- To go to FEL from our Linux you can run `reboot efex` (or `reboot fel`) while the stock loader is in the eMMC: the
  kernel writes a flag to the SoC's RTC and resets, and the stock's boot0 reads it and enters FEL. OpenDM858's own
  loader does not look for the flag, so an installed meter starts again
  ([dm858-boot.md](dm858-boot.md#the-pieces)).
- `fel-cycle.sh` opens the UART log itself for the duration of the cycle; for a manual interactive session it is more
  convenient to use `fel-boot.sh` separately and keep a terminal connected to the UART.

### 5.5 Connecting over SSH (Ethernet)

After boot the initramfs brings up the network and, if SSH is enabled in the OpenDM858 configuration, starts `dropbear`
on port 22 (`opendm858 init: dropbear SSH started (port 22)` in the UART log).

Default parameters (see `src/kernel/sunxi/initramfs.sh` / `src/app/meter/src/net.rs`):
- **IP:** from DHCP by default; with Static (Settings > Network) the address set there - a fresh install offers
  `192.168.50.147/24` as the template. The meter shows its address in the curtain's Network pane.
- **Port:** `22`
- **User:** `root`
- **Password:** empty (dropbear is started with `-B`, blank-password login is allowed)

Connecting from the host:
```bash
ssh root@192.168.50.147
```

If the SSH client rejects an empty password or tries keys first:
```bash
ssh -o PreferredAuthentications=password -o PubkeyAuthentication=no root@192.168.50.147
```

Notes:
- The host must have a route to the network `192.168.50.0/24` (for example, an IP `192.168.50.x/24` on a host
  interface).
- The ed25519 host key is generated at boot if it is not in `/etc/dropbear`; with a FEL/RAM boot and no saved state the
  key may change between boots, so the SSH client may warn about a changed key.
- SSH can be disabled/enabled and the network configured in Settings > Network; the settings are saved to the OpenDM858
  state file if it is available.

## 6. What should happen after boot
- U-Boot -> kernel (6.12, `-opendm858`) -> initramfs `/init` (busybox) load in turn.
- `rcS`: mount proc/sys/dev(/devtmpfs/debugfs), reset the display path and modprobe the display modules (mainline DRM),
  `devmem` PE5=HIGH, wait for `/dev/fb0`, `kdgraphics`, start the UI. With `OPEN_DM_HY_PROBE_DEBUG=1` set in it, it
  first reads the HY3131's registers onto the UART.
- On UART: boot messages, `opendm858 init: ...` logs, the marker `opendm858 init: shell available on ttyS0` and an
  interactive shell available on `ttyS0` (see 5.4). On the screen (if the display works) the UI starts.
- If a spidev is present, the UI starts with the hardware front end (`/dev/spidev0.0`, `actuate-hy3131`, `actuate-595`).
- `opendm858` applies the stock HY3131+595 configurations when functions and ranges are selected, and decodes every
  reading by the meter's factory calibration (or the user's, where set; `docs/dm858-measurement.md`). The script word
  `readad` (over the command FIFO) prints the raw AD1, AD2 and low-pass registers.

## 7. Common problems
- **`adb devices` is empty / `Connection refused` to `192.168.50.147:55555`**: no connection to the instrument's ADB;
  `fel-cycle.sh` cannot do `reboot efex`. Connect ADB to the right address/transport or enter FEL in hardware, then run
  `fel-boot.sh`.
- **`no usable FEL` / stale FEL**: the device is in `1f3a:efe8`, but `sunxi-fel version` does not succeed - a USB
  reset/reconnect is needed (see the `fel-cycle.sh` logic), then retry.
- **`error: initramfs.cpio.zst is older than .../modules.tar.gz`**: rebuild the initramfs
  (`src/kernel/sunxi/initramfs.sh` or `src/kernel/sunxi/build-fast.sh`).
- **`missing .../u-boot-sunxi-with-spl.bin` / `zImage` / `dtb` / `initramfs`**: build the missing artifacts (see section
  3 and `src/kernel/sunxi/README.md`).
- **No `/dev/ttyUSB0` or an empty UART log**: set `UART=/dev/ttyUSBx`, check permissions/cable/the 115200 speed.
- **The panel is black, but UART is alive**: a display/backlight/init problem - check the UART and
  `docs/dm858-display.md`.

## 8. Safety
- RAM/FEL only: nothing is installed, and a power cycle boots what the eMMC holds. The development boot does write
  the data partition (p8): the settings in `/data/opendm858` and, at the first boot, the calibration copy.
- A change that could cut the meter off (the network, the kernel, the init script), or a meter that nobody can
  power-cycle: boot a test image with the FEL guard (`GUARD_NET=1 src/kernel/sunxi/test-image.sh`). It sets the eMMC
  read-only before anything mounts it, and reboots into FEL when the host gives no answer, so the next `fel-boot.sh`
  reaches the meter again. A meter left running is booted without the guard (`src/kernel/sunxi/test-image.sh`: the eMMC
  read-only alone): with it, any short gap in the network sends the meter to FEL.
- The booted system is a working meter: from its start it sets the relays and the HY3131 for the function and the range
  on the screen, every range of the DM858 included. Keep the leads off anything dangerous while you try a change to the
  front end.
