# DM858 storage: the stock eMMC partition table

Read from a running DM858 (`/proc/partitions`, `/proc/mounts`, `blkid`, `by-name` links, `busybox fdisk -l`). OpenDM858
keeps this table as it is. How a meter boots from it, and what an install writes, is in [dm858-boot.md](dm858-boot.md).

## The medium

- `mmcblk0`: 31.2 GB **eMMC**, 61 071 360 sectors of 512 bytes.
- Controller: `/dev/block/platform/soc.0/1c11000.sdmmc`, that is **SDC2** (`mmc@1c11000`), not MMC0 (SD, `1c0f000`).
  The device tree therefore enables `&mmc2` as 8-bit, and `mmc0` is aliased to it so the name is `mmcblk0`.
- Hardware boot partitions: `mmcblk0boot0` and `mmcblk0boot1`, 4 MiB each: all zeros, and switched off as a place to
  boot from (`PARTITION_CONFIG` is 0).
- Partition table: **MBR (msdos)**, not GPT. Logical partitions 5..17 sit inside extended partition 3.
- The area before partition 2 (sectors 1..73727, about 36 MiB) is not in any partition: the boot area, with the
  partition table, the stock's two loaders and a spare copy of each. What is in which sector:
  [dm858-boot.md](dm858-boot.md#back-to-the-stock-loader).
- The partitions follow each other with no gaps, and p1 ends with the eMMC. The table gives p1 more than there is: the
  stock kernel says `p1 size 21512192 extends beyond EOD, truncated`, which does no harm.

![The whole eMMC of a DM858 with OpenDM858 installed, part by part: its sectors, its size, what is in it, whose it is,
and what OpenDM858 writes there. OpenDM858 writes its loader before the first partition, its settings and copies in p8
and its image in p10; if asked, a message in p9 and backups in p1. Everything else stays as Rigol delivered
it](images/dm858-emmc-map.svg)

`src/install/draw-sectors.py` draws it from the table below and from the installs' own numbers.

## Partitions

Sizes from `/proc/partitions` (KiB). `by-name` links are the names the stock init uses.

| Part | by-name | Start sector | Size | FS / label | Mounted at (stock) | Note |
|---|---|---|---|---|---|---|
| p1 | UDISK | 39 657 472 | 10.21 GiB | vfat, `T3` | `/data/media/sdcard` | user storage (FAT), not an SD slot |
| p2 | bootloader | 73 728 | 32 MiB | vfat (msdos), `Volumn` | `/bootloader` | FAT16 |
| p3 | (extended) | 1 | 18.9 GiB | container | | holds p5..p17 |
| p5 | env | 139 264 | 16 MiB | raw | | the stock U-Boot's environment |
| p6 | boot | 172 032 | 32 MiB | raw | | the stock's Android boot image: kernel and ramdisk |
| p7 | system | 237 568 | 1.5 GiB | ext4, `system` | `/system` (ro) | Android system |
| p8 | data | 3 383 296 | 16 GiB | ext4 | `/data` | application data; OpenDM858's folder is `/data/opendm858` |
| p9 | misc | 36 937 728 | 16 MiB | raw | | messages to the loader: `boot-recovery` sends it to p10 |
| p10 | recovery | 36 970 496 | 32 MiB | raw | | the stock's recovery image; OpenDM858's boot image once installed |
| p11 | cache | 37 036 032 | 768 MiB | ext4 | `/cache` | |
| p12 | metadata | 38 608 896 | 16 MiB | raw | | all zeros |
| p13 | private | 38 641 664 | 16 MiB | raw | | all zeros |
| p14 | frp | 38 674 432 | 512 KiB | raw | | factory reset protection: all zeros |
| p15 | rigol | 38 675 456 | 384 MiB | ext4, `rigol` | `/rigol` | Rigol data: app, calibration, licence (see below) |
| p16 | empty | 39 461 888 | 15.5 MiB | raw | | all zeros |
| p17 | alog | 39 493 632 | 80 MiB | ext4 | `/logger` | logs |

Sectors are from `busybox fdisk -l` (the second listing, in 512-byte units). The first listing in cylinders gives the
same starts after rounding.

## What OpenDM858 does with it

- **p10 (recovery)** takes OpenDM858's boot image. The stock system, in p6 and p7, stays whole.
- **p9 (misc)** can hold a command for the stock loader: `boot-recovery` starts p10. It is written only on a meter that
  keeps that loader and starts OpenDM858 with it.
- **The unpartitioned area** holds the stock's boot0 and U-Boot, and in U-Boot the **stock device tree**: the boot image
  in p6 has none. OpenDM858's loader replaces only the stock boot0 at sector 16 (32 KiB), after keeping the first 4 MiB;
  the spare copy of that boot0 stays. **p5 (env)** holds the stock loader's commands and is only read.
- **p8 (data)** holds OpenDM858's settings, its copy of the calibration and the two loaders for the choice of what
  starts, all in `/data/opendm858`.
- **p15 (rigol)** holds what a return to the stock needs, and is mounted read-only: calibration and licence files,
  `data/productconfig.ini` with the model and serial number (`[PRODUCT]`, `SN = ...`, `MODEL = 8458` for the DM858 or
  `8459` for the DM858E), and `data/mac.conf` with the meter's factory MAC (Rigol's prefix `00:19:AF`) and a host name
  (`Host Name = rigol`, `Mac Addr = 0019AF...`). The stock sets that MAC at boot (`/system/bin/eth.sh`, from the
  `nic_monitor` service), and so does OpenDM858's init, which names the meter `DM858-<serial>` or `DM858E-<serial>` from
  productconfig.ini. Do not format or overwrite it.
- **p2 (bootloader)** is a FAT16 partition with a boot-related label. OpenDM858 does not use it.
- Three partitions (p8, p11, p17) share one filesystem UUID. Mount them by device path, never by UUID.

## Read-only dumps

What to copy for a look at the stock's boot parts, or for a backup of them. Run it on the unit with root, to a USB stick
or to `/data/media/sdcard`. It does not change the partitions it reads.

```sh
dd if=/dev/block/mmcblk0p6 of=/data/media/sdcard/dm858-boot.img        # stock boot image: kernel, ramdisk
dd if=/dev/block/mmcblk0p5 of=/data/media/sdcard/dm858-env.bin          # environment
dd if=/dev/block/mmcblk0p2 of=/data/media/sdcard/dm858-bootloader.img   # FAT16 "Volumn"
dd if=/dev/block/mmcblk0  bs=512 count=73728 of=/data/media/sdcard/dm858-gap.bin   # before the first partition
dd if=/dev/block/mmcblk0p9  of=/data/media/sdcard/dm858-misc.bin
sha256sum /data/media/sdcard/dm858-*
```

The stock device tree is in `dm858-gap.bin`, inside the U-Boot package: it starts with the bytes `d0 0d fe ed`, and the
next four (big-endian) are its length. Cut that out and decompile it with `dtc -I dtb -O dts`. There are two; the one
with `model = "sun8iw11p1"` is the board.

Keep these dumps out of the repository: they contain the device's identifiers and possibly its licence data.
