# Restore stock firmware (DM858 / DM858E)

This folder contains everything needed to recover a Rigol DM858/DM858E that **keeps booting
OpenDM858 and will not switch back to the stock firmware**.

It fixes the case reported by users where *System -> Boot Default -> Stock* (or the older menu)
does not bring the stock back, and the device has no `dm858-stock-loader.img` backup.

> **The image here is the same for every DM858/DM858E.** `dm858-stock-loader.img` is the
> original stock loader (first 4 MiB of the eMMC user area, Allwinner/Rigol boot0 + U-Boot,
> `eGON.BT0`, version `4.0`) extracted from a stock DM858 backup. It is only the boot loader,
> not the stock system and not calibration data.

## What the problem is

OpenDM858 can boot in two ways (see [`docs/dm858-boot.md`](../docs/dm858-boot.md)):

- **default (A/B, the normal install):** the stock loader stays at sector 16 and decides
  what to boot. `misc` / the `p6` magic select stock (`p6`) vs OpenDM858 (`p10`). This is
  what the stock updater (GEL) installs.
- **"fast boot" (`Boot Default = OpenDM858`):** the OpenDM858 *falcon* loader is written to
  sector 16. The falcon loader **always boots `p10`** (it ignores `misc`), so switching the
  menu back to "Stock" only changes `misc` but the falcon loader still boots OpenDM858.

So if fast boot was enabled (or the loader at sector 16 is the falcon loader) and there is no
stock-loader backup on the device, the menu cannot restore stock by itself.

## What you need

- A PC with `ssh` and `scp` (recommended, when OpenDM858 is running), **or** `adb`
  (when stock Android is running / reachable).
- Network access to the meter (Wi-Fi/LAN). OpenDM858 shows its IP on screen; stock uses
  `adb connect <ip>:55555`.
- The files in this folder: [`dm858-stock-loader.img`](dm858-stock-loader.img) and the
  restore script ([`restore-stock.sh`](restore-stock.sh) for Linux/macOS,
  [`restore-stock.bat`](restore-stock.bat) for Windows). The checksum is in
  [`SHA256SUMS`](SHA256SUMS)).

## Quick recovery (recommended)

Run the script from this folder on your PC. It is a **dry run by default** and writes nothing
until you pass `--yes`.

### Linux / macOS

When OpenDM858 is running (SSH):

```sh
./restore-stock.sh --ssh root@<METER_IP> --yes
# example:
./restore-stock.sh --ssh root@192.168.50.147 --yes
```

If you use the stock OpenDM858 SSH key:

```sh
./restore-stock.sh --ssh root@<METER_IP> --key ~/.ssh/id_ed25519_dm858 --yes
```

When stock/ADB is reachable:

```sh
adb connect <METER_IP>:55555
./restore-stock.sh --adb --yes
```

### Windows

Use `restore-stock.bat` (needs `adb.exe` for ADB mode, or built-in Windows `ssh`/`scp` for SSH mode).
Run it from `cmd.exe` in this folder:

```bat
restore-stock.bat --adb --yes
restore-stock.bat --ssh root@192.168.50.147 --yes
```

It is also a dry run by default (omit `--yes` to only inspect the device).

The script verifies the image, shows the current loader/p6/misc state, copies the image to the
device, writes the stock loader back to the first 4 MiB of the eMMC user area, restores the
`p6` boot magic to `ANDROID!`, clears the `misc` recovery flag, and verifies the result.

## After the script: cold power cycle

**Do a cold power cycle, not a warm reboot.** Power the meter fully off, wait ~10 seconds,
then power it on.

A warm software reboot can leave the panel backlight uninitialised (the system runs but the
screen stays black). A cold power cycle re-initialises it. This is required.

## Verify

The meter should boot the stock Rigol firmware. From a PC:

```sh
adb connect <METER_IP>:55555
adb shell getprop ro.build.version.release   # 7.1.1
adb shell getprop ro.product.model           # QUAD-CORE T3 p3
```

OpenDM858 is **still present** in the recovery slot (`p10`) and can be started with:

```sh
adb reboot recovery
```

## Manual recovery (without the script)

If you prefer to do it by hand over an SSH/adb root shell (all commands run **on the meter**):

```sh
# 1) copy dm858-stock-loader.img to the meter, e.g. /tmp/dm858-stock-loader.img
#    then verify it:
#    md5/sha256 must match SHA256SUMS; size must be 4194304 bytes

# 2) confirm the device node (OpenDM858: /dev/mmcblk0, stock Android: /dev/block/mmcblk0)
DEV=/dev/mmcblk0        # or /dev/block/mmcblk0 on stock

# 3) write the stock loader (first 4 MiB = includes sector 16 boot0)
dd if=/tmp/dm858-stock-loader.img of=$DEV bs=1048576 count=4 conv=notrunc
sync

# 4) restore the stock boot image magic and clear the recovery flag
printf 'ANDROID!' | dd of=${DEV}p6 bs=1 seek=0 count=8 conv=notrunc
dd if=/dev/zero of=${DEV}p9 bs=512 seek=0  count=1 conv=notrunc
dd if=/dev/zero of=${DEV}p9 bs=512 seek=32 count=1 conv=notrunc
sync

# 5) verify (loader should show ... eGON.BT0 ... "4.0", p6 should print ANDROID!)
dd if=$DEV bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1
dd if=${DEV}p6 bs=1 count=8 2>/dev/null; echo
```

Then **cold power cycle** the meter (power off, wait ~10 s, power on).

## Restoring from inside OpenDM858 (if you have the backup)

If the stock loader backup is already on the device, you do not need this folder:

- in the OpenDM858 menu: **System -> Boot Default -> Stock** (restores the loader from the
  backup and switches boot to stock), or
- over SSH: `emmc-install.sh loader restore` / `emmc-install.sh default stock`.

The backup is looked up at:
`/data/media/sdcard/dm858-stock-loader-latest.img`,
`/data/media/sdcard/opendm858-stock-loader.img`,
`/data/opendm858/dm858-stock-loader-latest.img`.

If none of these exist, use this recovery folder (that is exactly the case this solves).

## What this does NOT touch

- the stock system partitions and the stock boot image content (`p6`) except the 8-byte magic;
- calibration and licence data (`/rigol/data`, `p15`) — never written;
- the OpenDM858 image in the recovery slot (`p10`) — it stays bootable via `adb reboot recovery`;
- UDISK / user data.

## If something goes wrong

- **Black screen but the meter answers on adb/ssh** — boot is fine, display backlight did not
  init on a warm reboot. Do a **cold** power cycle.
- **Still boots OpenDM858** — the sector-16 write did not take; re-run and confirm the verify
  step shows `eGON.BT0` / `4.0` at the loader offset.
- **Nothing boots / USB ROM appears** — the SoC fell back to FEL (`1f3a:efe8`). This is
  recoverable with `sunxi-fel` / the OpenDM858 boot tools; then re-run this restore.
- **Want OpenDM858 back as default later** — in OpenDM858 set *System -> Boot Default* on
  (it writes the falcon loader back from `/data/opendm858/u-boot-sunxi-with-spl.bin`).

## Files

| File | Purpose |
|---|---|
| `dm858-stock-loader.img` | Stock DM858 loader (first 4 MiB of eMMC user area, `eGON.BT0` v4.0). Same for all units. |
| `SHA256SUMS` | Checksum of the image. |
| `restore-stock.sh` | PC-side restore script for Linux/macOS (ssh/adb, dry-run by default). |
| `restore-stock.bat` | PC-side restore script for Windows (ssh/adb, dry-run by default). |
| `README.md` | This document. |

## Reference

- Boot layout and how the two loaders behave: [`docs/dm858-boot.md`](../docs/dm858-boot.md)
- Install/restore implementation: [`kernel/sunxi/emmc-install.sh`](../kernel/sunxi/emmc-install.sh), [`kernel/sunxi/gel/do_extract.sh`](../kernel/sunxi/gel/do_extract.sh)
- EEVblog discussion: <https://www.eevblog.com/forum/testgear/opendm858-an-open-firmware-for-the-rigol-dm858dm858e-bench-multimeter/>
