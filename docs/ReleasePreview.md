# OpenDM858 0.0.4

Release notes. The version lives in `meter/Cargo.toml` (CI checks the tag); *About* shows the version and
the build commit. 80 commits since `v0.0.2`. The boot chain, the screen, measurements and the power
control are the work of **Stefanos (FireDeveloper)**, merged from his branches and PRs (#23-#26, #29-#31);
the network (WiFi, Remote UI, updates) and the recovery kit are the rest of the project's work.

## What's new since 0.0.2

**WiFi (USB dongles)**
- Common Realtek/MediaTek/Atheros sticks (drivers, firmware, wpa_supplicant and iw in the image):
  *System -> Network -> WiFi Config* scans the networks, offers the SSID from a list and takes the password
  on a full keyboard (123 / ABC / Sym pages - every printable symbol of a WPA passphrase).
- The dongle joins with one *Apply* (the screen never waits for it - the network work runs in the
  background), and **rejoins the saved network at every start** - no setup after a power cycle.
- WiFi is always DHCP, so the wired LAN keeps its address (the same IP on two interfaces used to switch
  the LAN off). The top bar shows WLAN under LAN; both refresh live.

**Power and restarts** (FireDeveloper)
- Restarts and power-offs go through the front-panel MCU, which owns the meter's power: `reboot` and
  *System -> Reboot* power-cycle the whole meter, the panel included, and `poweroff` goes to standby
  (red LED; one press of the power key starts it). The stock no longer starts with a dark screen after a
  restart out of OpenDM858. `reboot efex` (FEL) is unchanged.

**Boot and recovery** (fixes the 0.0.1/0.0.2 reports)
- *Boot Default* checks everything before it writes (refused = nothing written), the stock loader is kept
  inside the meter, and the menu shows what will actually boot. "Shows Stock but boots OpenDM858" is fixed.
- `restore-stock/` - a stock-restoration kit for stuck units (the loader image + scripts, dry run by
  default). **Verified working on Linux and on Windows** (the .bat needs nothing but the built-in
  `ssh.exe`; the meter has no scp/sftp of its own).
- The GEL install keeps a backup of the loader in `/data/opendm858/` and `/rigol/data` on the stick.

**Screen and performance** (FireDeveloper)
- The UI is on Slint (all screens, Roboto/DSEG7) - faster and cooler; the hand-drawn renderer and the 9 MB
  font atlas are gone.
- All four R40 cores now run, with CPU frequency/voltage scaling (720 MHz-1.2 GHz, throttling at 80 C).
- `WARMUP`/`SETTLED` from the drift of the internal temperature, and the temperature on screen.
- Menu/popup fixes, capacitance (averaging, steady readings), honest resolution digits (4.5/5.5), continuity,
  MIN/MAX/trend protected from OL and range changes.

**Measurements** (FireDeveloper)
- Duty cycle and pulse width on FREQ/PERIOD; LIMIT (PASS/FAIL, colour, beeper); AD1CHOP on/off.
- FREQ/PERIOD ranges are shown in volts, as the data sheet has them (they said "hertz" before).

**Network**
- *Remote UI* - the meter's screen in a browser at `http://<meter>:8080/` (turn *System -> Remote UI* on),
  ~30 fps, the mouse as the touch screen (panel and browser work side by side) and a script command box.
- Updates over the network: *Upload & install* in the browser, or `echo install ... > /tmp/opendm858-cmd`
  over SSH; the meter asks "Install this update?" like it does for a file on a stick.
- SCPI: `SYST:TEMP?` / `SYST:TEMP:CJ?` - the temperature in the log for tempco work.

**Kernel**
- Updated **6.12.119 -> 6.12.121** - the current point release of the 6.12 LTS branch (stable-branch fixes);
  `kernel.release = 6.12.121-opendm858`.

**System** (FireDeveloper)
- `fel-boot.sh` boots the kernel it loads, not the one found on the eMMC.
- CI: tests + clippy + repeatable UI scripts + boot-logic checks; the version tied to the tag and the commit.

## Installing

### 1. From a stock meter
1. Put `OpenDM858Update.GEL` from this release in the root of a USB stick (FAT32).
2. On the meter: *System/Utility -> Update*, pick the GEL - the stock updater flashes it itself.
3. Check: *About* = `0.0.4`; `/data/opendm858/opendm858-stock-loader.img` exists
   (`ssh root@<ip> ls -l /data/opendm858/`).

Only the recovery slot (p10) and the loader (sector 16) are written; the stock system, calibration and
licence are untouched, and everything overwritten is backed up first. Try before installing:
`kernel/sunxi/fel-boot.sh` boots the build over FEL/RAM without writing anything.

### 2. From a meter with 0.0.1 / 0.0.2
1. First bring the stock loader's backup into the meter (those versions kept it only on the stick):

   ```sh
   ssh root@192.168.50.147 "cat > /data/opendm858/opendm858-stock-loader.img" < restore-stock/dm858-stock-loader.img
   ```

   (or `dm858-stock-loader-latest.img` from your install stick; only a verified image is accepted. The
   meter has no scp/sftp - the file goes through the shell.)
2. Update - any way you like: *System -> Install Update* from the stick - or *Remote UI ->
   Upload & install* at `http://<meter>:8080/` - or over SSH:
   `ssh root@<ip> "cat > /tmp/OpenDM858Update.GEL" < OpenDM858Update.GEL` and then
   `echo install /tmp/OpenDM858Update.GEL > /tmp/opendm858-cmd`.
3. Check: *About* = `0.0.4`; *Boot Default* switches both ways (a restart is enough - since 0.0.4 the
   meter power-cycles itself through the MCU).

### 3. If the meter is stuck (0.0.1/0.0.2)
1. `./restore-stock.sh root@192.168.50.147 --yes` (Windows: `restore-stock.bat root@192.168.50.147 --yes`)
   - the stock loader comes back (dry run by default).
2. Power off, ~10 s, power on - the meter is stock again.
3. Install 0.0.4 as in scenario 1.

### Back to stock
*System -> Boot Default -> Stock* (needs the backup in `/data/opendm858/`) + a restart; no backup -
`restore-stock/`.

## Verified on hardware for this release
- Install from stock from a USB stick (the loader backup lands in `/data/opendm858/`).
- Update 0.0.2 -> 0.0.4 from a stick and over the network (*Upload & install*).
- *Boot Default* both ways; restarts and power-offs through the MCU (full power cycle, standby + one press).
- `restore-stock/` on a stuck unit - dry run and `--yes`, on Linux and on Windows.
- *Remote UI* from a PC; an update through *Upload & install*.
- WiFi dongle (RTL8188EU): the WLAN line, joining from *WiFi Config*, an IP and SSH over WiFi, and
  rejoining the saved network after a power cycle.

## Artifacts
`OpenDM858Update.GEL`, `opendm858-boot.img`, `u-boot-sunxi-with-spl.bin`, `emmc-install.sh`, and the
restore kit `restore-stock.sh` / `restore-stock.bat` / `dm858-stock-loader.img` (SHA256SUMS in the
repository).
