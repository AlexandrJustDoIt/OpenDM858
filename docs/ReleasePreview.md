# Release preview: OpenDM858 0.0.3 (draft)

Draft release notes. **Not released yet**: the `v0.0.3` tag goes on after hardware verification. The version
lives in `meter/Cargo.toml` (CI checks the tag); *About* shows the version and the build commit. 56 commits
since `v0.0.2`; most of them (the screen, the kernel, measurements, infrastructure) are the work of
**Stefanos (FireDeveloper)**, merged from his `develop` branch.

## What's new since 0.0.2

**Boot and recovery** (fixes the 0.0.1/0.0.2 reports)
- *Boot Default* checks everything before it writes (refused = nothing written), the stock loader is kept
  inside the meter, and the menu shows what will actually boot. "Shows Stock but boots OpenDM858" is fixed.
- `restore-stock/` - a stock-restoration kit for stuck units (the loader image + SSH scripts, dry run).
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
- *Remote UI* - the meter's screen in a browser, ~30 fps, the mouse as the touch screen (panel and browser
  work side by side).
- Updates over the network: *Upload & install* in the browser, or `echo install ... > /tmp/opendm858-cmd`
  over SSH; the meter asks "Install this update?" like it does for a file on a stick.
- **WiFi (USB dongles)**: drivers and firmware for the common Realtek/MediaTek/Atheros sticks, a *WiFi
  Config* settings page (SSID and password), a WLAN status line in the top bar under LAN, and
  wpa_supplicant in the image.
- SCPI: `SYST:TEMP?` / `SYST:TEMP:CJ?` - the temperature in the log for tempco work.

**Kernel**
- Updated **6.12.119 -> 6.12.121** - the current point release of the 6.12 LTS branch (stable-branch fixes);
  `kernel.release = 6.12.121-opendm858`.

**System** (FireDeveloper)
- `fel-boot.sh` boots the kernel it loads, not the one found on the eMMC.
- CI: tests + clippy + repeatable UI scripts + boot-logic checks; the version tied to the tag and the commit.

## Installing

### 1. From a stock meter
1. Put `OpenDM858Update.GEL` from the release in the root of a USB stick (FAT32).
2. On the meter: *System/Utility -> Update*, pick the GEL - the stock updater flashes it itself.
3. Check: *About* = `0.0.3`; `/data/opendm858/opendm858-stock-loader.img` exists
   (`ssh root@<ip> ls -l /data/opendm858/`).

Only the recovery slot (p10) and the loader (sector 16) are written; the stock system, calibration and
licence are untouched, and everything overwritten is backed up first. Try before installing:
`kernel/sunxi/fel-boot.sh` boots the build over FEL/RAM without writing anything.

### 2. From a meter with 0.0.1 / 0.0.2
1. First bring the stock loader's backup into the meter (those versions kept it only on the stick):
   ```sh
   scp restore-stock/dm858-stock-loader.img root@192.168.50.147:/data/opendm858/opendm858-stock-loader.img
   ```
   (or `dm858-stock-loader-latest.img` from your install stick; only a verified image is accepted).
2. Update: *System -> Install Update* from the stick - or *Remote UI -> Upload & install* - or
   `scp` + `echo install /tmp/OpenDM858Update.GEL > /tmp/opendm858-cmd`.
3. Check: *About* = `0.0.3`, *Boot Default* switches both ways; after switching to Stock, cold-power-cycle
   the meter (a warm reboot can leave the panel dark).

### 3. If the meter is stuck (0.0.1/0.0.2)
1. `./restore-stock.sh root@192.168.50.147 --yes` (Windows: `restore-stock.bat ...`) - the stock loader comes
   back (dry run by default).
2. Power off, ~10 s, power on - the meter is stock again.
3. Install 0.0.3 as in scenario 1.

### Back to stock
*System -> Boot Default -> Stock* (needs the backup in `/data/opendm858/`) + a cold power cycle; no backup -
`restore-stock/`.

## Check on hardware before the tag
- [ ] Install from stock (scenario 1), the loader backup in place.
- [ ] Update 0.0.2 -> 0.0.3 (all three ways).
- [ ] *Boot Default* both ways (with/without a backup, from a stick; refused without writing), cold cycle.
- [ ] `restore-stock/` on a stuck unit (dry run and `--yes`).
- [ ] Remote UI from a PC/phone; an update through *Upload & install*.
- [ ] WiFi dongle: the WLAN line in the top bar, joining a network from *WiFi Config*, an IP and SSH over
      WiFi after a reboot.
- [ ] Duty/width, LIMIT PASS/FAIL + beeper, AD1CHOP, WARMUP/SETTLED.
- [ ] Measurements against a calibrated Fluke; four cores and throttling.

## Artifacts
`OpenDM858Update.GEL`, `opendm858` (ARMv7), `zImage` + DTB (6.12.121), `initramfs`, `restore-stock/`, `SHA256SUMS`.
