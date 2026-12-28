# DM858 boot process

How the DM858 boots, what the stock loader can do, and where OpenDM858 hooks in. The stock's part comes from read-only
dumps of its eMMC - the 36 MiB before the first partition, the `env` (p5) and `misc` (p9) partitions, the `boot` image
(p6) - and of the processor's boot ROM, and from the strings in its U-Boot.

## The chain

```
power on
  └─ BROM (the sun8i-r40 mask ROM)
       ├─ SD card (mmc0)  – no slot is wired on the DM858, so this never finds anything
       ├─ eMMC  (mmcblk0) – the boot medium: the loader at sector 16, or the one at sector 256
       └─ FEL  (USB, 1f3a:efe8) – the recovery entry when nothing boots
            └─ SPL / boot0: DRAM init, loads U-Boot
                 └─ U-Boot (Allwinner android U-Boot)
                      ├─ env from p5 (`env`, 16 MiB)
                      ├─ bootdelay=2: "Hit any key to stop autoboot", "Hit any key to enter efex"
                      ├─ key detect: recovery key -> recovery, fastboot key -> fastboot
                      └─ bootcmd=run setargs_nand boot_normal
                           ├─ boot_normal  = sunxi_flash read 40007800 boot;     boota 40007800   (p6)
                           └─ boot_recovery= sunxi_flash read 40007800 recovery; boota 40007800   (p10)
                                └─ boota: Android boot image -> kernel + ramdisk, with U-Boot's own DTB
                                     └─ init (the whole system is in the initramfs for OpenDM858)
```

With OpenDM858 installed, the first of the two places holds its loader and the second the stock's. Both read the same
image header in p10:

![How the meter starts, with the sectors. The boot ROM starts the loader at sectors 16 to 79, OpenDM858's, which starts
the image in p10. When that one is broken it starts the one at sectors 256 to 319, Rigol's, whose U-Boot starts p10 when
p9 holds the command boot-recovery, and Rigol's software otherwise. When neither is whole it waits for a computer on
USB](images/dm858-start.svg)

`src/install/draw-sectors.py` draws this picture and the others with sectors on this page; `check-layout.sh` (CI) fails
when a committed one is stale.

## The pieces

- **BROM.** The SoC's mask ROM looks for a boot medium in order: SD, then eMMC, and falls back to FEL over USB
  (`1f3a:efe8`), where `fel-boot.sh` takes over. There is no SD slot on the DM858 (the mmc0 controller probes and times
  out on every stock boot), so eMMC is the only boot medium and FEL is the way in when the medium is broken. On the eMMC
  it takes the loader at sector 16 (8 KiB) of the user area. When that one fails the check - the magic `eGON.BT0`, and a
  checksum over the length its header gives - it takes the one at sector 256 (128 KiB); after that it would look into
  the hardware boot partitions `mmcblk0boot0/boot1`, which are empty and switched off. This is the ROM's own code: read
  out of a DM858 and run on a PC against a DM858's first sectors, it loads the second place whenever the first one is
  blank, half written or wrong in a single bit.
- **boot0 / SPL.** Initialises DRAM and loads U-Boot. The stock has it at sector 16 of the unpartitioned area before p2,
  with a spare copy at sector 256, and U-Boot further on in the same area ([the map](#back-to-the-stock-loader)). The
  stock's boot0 can also jump into the boot ROM's FEL mode, by its code: on the flag that `reboot efex` leaves in the
  SoC's RTC (`0x5aa5a55a` at `0x01c20508`), and on a `2` typed on the UART in its first 30 ms. OpenDM858's loader looks
  for neither, so `reboot efex` reaches FEL only while the stock loader is in place.
- **U-Boot.** Allwinner's Android U-Boot. Its environment lives in p5 and is complete and readable; the boot
  commands are:
  - `bootcmd=run setargs_nand boot_normal`
  - `boot_normal=sunxi_flash read 40007800 boot;boota 40007800` — the stock system from **p6**.
  - `boot_recovery=sunxi_flash read 40007800 recovery;boota 40007800` — **p10, the recovery slot.**
  - `boot_fastboot=fastboot`
  - `bootdelay=2`, `recovery_key_value_min=0x10 max=0x13`, `fastboot_key_value_min=0x2 max=0x8`.
  The binary's strings show the logic around them: `run key detect`, `key value %d`, `recovery key high %d,
  low %d`, `key found, android recovery`, `boot-recovery`, `Recovery detected, will boot recovery`, and
  `Hit any key to enter efex` — so during the two-second delay it watches a key (an analog value in
  0x10..0x13 boots recovery, 0x2..0x8 fastboot), it knows the Android `boot-recovery` command from `misc`, and
  a key can send it to FEL. No key of the meter is known to do either ([below](#not-known)).
- **The boot image.** Android v0 (magic `ANDROID!`, page 2048): a header, the kernel (stock: 13.6 MB at
  0x40008000), the ramdisk (3 MB at 0x41000000). The stock's kernel is a plain ARM `Image`, and the image brings no
  device tree (its dt field is 0). `boota` copies the segments to the addresses in the header and starts the kernel with
  **its own tree in r2**: an internal, BSP-shaped DTB a mainline kernel cannot use
  ([below](#how-the-kernel-gets-its-dtb); on the unit over the UART, a mainline kernel booted with it died silently).
  OpenDM858 therefore appends its DTB to the kernel image (`CONFIG_ARM_APPENDED_DTB`; `mkbootimg.py` appends it): the
  kernel finds it itself, and it wins over any DTB a loader passes in r2. The FEL development boot uses the plain
  zImage, so there U-Boot's DTB counts.
- **The system.** The stock: the Android kernel + initramfs mounts p7 (system) and p15 (rigol - the meter app,
  `blueDamsel` daemon, calibration and licence). OpenDM858: its own kernel and a self-contained initramfs; it
  mounts p15 read-only for the meter's calibration and identity, and keeps its settings on p8, in `/data/opendm858`.

**Calibration is per unit.** The `cali_*.cal` files of p15 (`/rigol/data`) are unique to each meter, so the image
carries none: at first boot the init mounts p15 read-only and copies its `data` folder to `/data/opendm858/cal`. The
decode reads that copy, or `/rigol/data` itself where there is none (`src/app/hal/src/dm858/calibration.rs`); with
neither, the readings come from nominal scales and are marked uncalibrated.

## Where OpenDM858 installs

OpenDM858 goes into the **recovery slot (p10)** as an Android boot image, as the OOS project does on the DHO, and its
loader goes to sector 16. The stock system stays whole. Sector by sector:

![What OpenDM858 changes on the eMMC. Before the first partition only sectors 16 to 79, where its loader replaces
Rigol's; the partition table, the spare copy of Rigol's loader, both copies of Rigol's U-Boot and the list of the
partitions stay. In the partitions: a folder in p8 and the image in p10; p9 has a message only on a meter that keeps
Rigol's loader and starts OpenDM858 with it, and the calibration in p15 is only read. At the bottom the parts of the
image in p10 and the RAM address of each](images/dm858-emmc-changes.svg)

**The loader at sector 16 decides what starts.** OpenDM858's boots the recovery slot and nothing else
([below](#opendm858s-loader)), the stock's the stock system. So the choice for every power-on
(`emmc-install.sh default us|stock`, or *System → Starts with* in the meter's settings) is which of the two is there
([below](#back-to-the-stock-loader)).

The stock loader can start OpenDM858 too, for whoever keeps it:

- `adb reboot recovery` boots OpenDM858 once.
- The `boot-recovery` command at the start of `misc` (`src/install/emmc-install.sh switch recovery`) boots it at every
  start, until `emmc-install.sh switch normal` or a new choice in *Starts with* clears it. No install writes it where
  OpenDM858's loader goes in.

What the stock loader makes of `misc` and p6, read in its code, and seen by running that code as a process on a meter
with the eMMC behind it, read-only:

| `misc` at 0 | The magic in p6 | The stock loader starts |
|---|---|---|
| clear | `ANDROID!` | the stock |
| `boot-recovery` | either | p10 |
| clear | `OPEN858!` | nothing |

It looks for the command there alone: one at 16 KiB, where Rockchip loaders take theirs, does nothing here, and goes
when an install or a switch meets it. The command ends with a zero byte, which has to be written too: the loader
compares it whole, and the start of `misc` can be full of 0xff - the loader itself clears it so after other commands
(`efex`, `bootloader`), and it was so on the meter read here. An image without its magic it does not start, nor the
other one instead: it waits at its prompt on the UART at every power-on, also when `misc` names p10 and no image is
there. So an image goes into p10 only while `misc` holds no command, and a p6 that reads `OPEN858!` gets its `ANDROID!`
back first.

Safety: `emmc-install.sh` refuses an image that does not start with `ANDROID!` or does not fit, a loader that is
damaged, and a p6 with no boot image to stand in; it keeps a copy of the stock loader before it replaces it, and
dry-runs without `--yes`. Its `show` says what the meter starts, its `backup` copies p10 to `/data/opendm858` or the
folder named and reads the copy back. The stock's kernel (p6, but for that magic), its system (p7), its data and
calibration (p15) and its loader's environment (p5) are never written.

## The install image, and where it goes in RAM

`src/install/mkbootimg.py` packs our kernel, initramfs and DTB into the v0 format the stock loader's `boota`
takes (page 2048): `src/install/out/opendm858-boot.img`. Its header says where each part goes in RAM, and every loader
follows it: the stock `boota` (its log prints "RAM disk load addr"), our falcon SPL and our full U-Boot. The
addresses are U-Boot's own layout for 32-bit Allwinner boards with 256 MiB or more
(`include/configs/sunxi-common.h`: "32M uncompressed kernel, 16M compressed kernel, 1M fdt, 1M script, 1M pxe,
1M dt overlay and the ramdisk at the end"), kept in `src/install/layout.env`:

| Address | What | Room |
|---|---|---|
| 0x40008000 | the kernel, unpacked there by the zImage (`AUTO_ZRELADDR`: 32 KiB above the 128 MiB boundary below the zImage, so the zImage loads below 0x48000000) | up to the zImage: 32 MiB |
| 0x42000000 | the zImage, with the DTB appended | up to the DTB: 16 MiB |
| 0x43000000 | the DTB the loaders pass in r2 | 1 MiB |
| 0x43100000 | FEL boots: the uEnv | |
| 0x43400000 | the initramfs | up to U-Boot; the 32 MiB slot, which it shares with the zImage and the DTB, stops it first |
| 0x4A000000 | FEL boots: U-Boot (`bootm_size`) | nothing we load may reach it |

The sizes change with every build, so they are written nowhere: `mkbootimg.py` prints each part's size and what
the slot leaves, and refuses an image that does not fit; `check-layout.sh` checks after each kernel build that the
kernel ends below the zImage. The picture holds only what `layout.env` fixes - `src/install/draw-layout.py`
draws it from that file, and `check-layout.sh` (CI) fails when the committed one is stale:

![The boot image in the recovery slot, where each part goes in RAM and where it grows: the kernel, unpacked at
0x40008000, grows up to the zImage at 0x42000000; the zImage grows up to the DTB at 0x43000000, which has 1 MiB; the
initramfs at 0x43400000 grows up, and the 32 MiB slot stops it before U-Boot at 0x4A000000 does. In the slot the parts
are packed in order, so one that grows moves the next ones up](images/dm858-boot-layout.svg)

No installed boot tells the kernel where the initramfs is: `boota` passes only its own BSP tree, and the DTB
appended to the zImage wins over whatever a loader passes in r2. So `mkbootimg.py` appends the DTB itself, after writing
the archive's exact range into its `/chosen` (`linux,initrd-start` and `-end`; the DTS holds an empty placeholder at
0x43400000, so an unpacked DTB gives no initramfs rather than garbage). The kernel unpacks exactly the archive,
wherever the header put it.

The range has to be exact: the kernel takes everything up to `linux,initrd-end` for the archive, so a wider
window makes it parse the RAM after the archive, and a broken archive is reported as such.

`mkbootimg.py` refuses what would not fit: a part outside 0x40000000-0x4A000000 or over another, a zImage
reaching 0x48000000, an image larger than the slot, and - with the build's `System.map` - a kernel that would
unpack past the zImage. `src/install/check-layout.sh` holds the DTS, the falcon SPL, the U-Boot bootcmd and the
tools to `layout.env`; CI runs it, and the kernel build with the fresh `System.map`. `test_mkbootimg.py` tests the
packer.

Every loader that boots it reads the header: the stock `boota`, our falcon SPL and our full U-Boot's bootcmd.

```sh
python3 src/install/mkbootimg.py   # the zImage, the initramfs, the DTB -> src/install/out/opendm858-boot.img
python3 src/install/build-gel.py   # that image and the loader -> src/install/out/OpenDM858Update.GEL
```

## How the kernel gets its DTB

Three facts learned the hard way, each worth a black screen:

- **`boota` passes its own DTB in r2.** It carries an internal tree (its log: `fdt addr: 0xb6e89f78`) and even
  patches its DRAM node before boot (`update dtb dram start/end`). That tree is BSP-shaped: a mainline kernel
  booted with it finds none of its nodes and dies silently before the console. So the kernel must bring its
  own tree: `CONFIG_ARM_APPENDED_DTB=y`, the DTB appended to the zImage (`mkbootimg.py`), the appended tree overriding
  whatever the loader passed.
- **`CONFIG_ARM_ATAG_DTB_COMPAT` must be OFF.** With it on, the decompressor folds the loader's ATAGs into our
  tree - the live ones from `boota`, or stale ones sitting at RAM+0x100 after a stock boot when going through
  FEL ("try the typical 0x100 offset and hope for the best", in the kernel's own words). The result is a
  corrupted memory and command line, and a picture that freezes mid-frame at a random line.
- **The timer node is load-bearing for the slot.** The stock loader never programs CNTFRQ, so without
  `timer { clock-frequency = <24000000>; }` the arch timer probes "0.00MHz", divides by zero and the boot dies
  before init. Our FEL U-Boot does program CNTFRQ with the same 24 MHz, so the node is a no-op there.

The FEL path boots the same zImage and DTB through our U-Boot (`fel-boot.sh`), at the same addresses - the
two paths differ only in who loads them.

## Updating OpenDM858

A release is the boot image (`opendm858-boot.img`) and its falcon loader (`u-boot-sunxi-with-spl.bin`), packed
together in `OpenDM858Update.GEL`. Every path puts the two in together and keeps the loader in the meter for the boot
choice (`/data/opendm858/u-boot-sunxi-with-spl.bin`, which *Starts with* puts at sector 16). Three paths, after the
rules they share.

**A power cut leaves OpenDM858 or the stock to start, wherever it comes.** OpenDM858's loader can start nothing but
p10, so it must not be the one that starts while p10 is written: the stock stands in.

![What an update writes, in 10 steps, and what the meter starts if the power goes. The new loader is kept in p8,
Rigol's loader goes to sectors 16 to 79, the new image into p10, and OpenDM858's new loader to sectors 16 to 79. The
spare place holds Rigol's loader all along. The meter starts the version before up to step 2, then Rigol's software, and
the new version from step 10 on](images/dm858-writes-update.svg)

- **There is a whole loader at every moment.** The spare place at sector 256 holds the stock's, so the one at sector 16
  may be half written: the boot ROM skips it. Of our loader's file only the first 32 KiB go to the eMMC, the SPL and its
  padding; the whole file would cover the spare place. Where something does cover it, the stock's loader goes back there
  before sector 16 is written.
- **The first sector goes in last.** A loader and an image are written in three steps: their first sector blanked, the
  rest, the first sector. Stopped anywhere, there is the whole one or none, never half of one that looks whole.
- **What was written is read back** from the eMMC before the next write, the kept files too.
- **Everything is checked before the first write.** A loader the way the boot ROM checks it, the eGON checksum over its
  length. The update file as a whole: the app stops where the file does not unpack without an error, and as the stock's
  updater goes on there, `do_extract.sh` compares each part with its MD5 sum in the file. An image that comes without
  its loader, as it may over ssh, by the falcon SPL's own rules for the addresses in the header
  (`src/uboot/dm858-falcon.h`, which `check-layout.sh` holds the copies to); one outside them is refused, with the
  advice to put its release's loader next to it. And the stock has to be able to stand in: with its loader, a kept copy
  or the spare place, for the app also one on a USB stick, and with its boot image in p6.
- **A write that fails while the system runs** is undone by the app: the image before and our loader are back. Where
  that fails too, the stock's loader goes back to sector 16, the meter starts the stock, and the message says so.
  `emmc-install.sh` undoes less: where our loader did not take, the stock's goes back there; it stops and says what the
  meter starts. Run again, it repairs.

After a cut that left the stock, the update file on a USB stick puts everything in again (from the stock system, below).
A meter that has the stock loader at sector 16 by its owner's choice keeps it. Where that one starts p10 by the command
in `misc`, an update clears the command before it writes the image, and sets it again after it.

`src/install/fuzz-installs.py` checks all this. It runs the installs, the updates and the boot choice on fake meters, by
the scripts and by the app's own code; at every write it cuts the power, lets the write fail or lets it lie about having
gone through, and reads what the meter would start. A meter that stays dark, that a second try does not repair, that
changes before its backups are whole on the stick, or that an install calls done with a byte other than it should be,
fails the run (CI does a shorter one, `--quick`).

**From our system** - *Updates > From the USB stick* in the settings opens a file browser on the USB stick (the app
mounts `/dev/sda1` and the like at `/mnt/usb`; `/media` and `/mnt/media_rw` count too). Only the stick is listed.
Picking a `.GEL` or a `.tar.gz` asks *Install this update?* (files named like backups are refused); a download - the
release on offer, or one of *Updates > Older versions* - ends in the same question. The file is unpacked to `/tmp`. The
app takes the image and the loader from it, writes them as above (`src/app/meter/src/app/boot.rs`) and restarts the
meter. The running system is in RAM, so rewriting the slot underneath it is safe. Versions of the app itself are in
About.

**Over ssh** - copy `emmc-install.sh`, `u-boot-sunxi-with-spl.bin` and `opendm858-boot.img` into one folder on
the meter and run `emmc-install.sh install opendm858-boot.img --yes`. It writes what the app writes, in the same order.
A loader elsewhere is named after the image: `install IMAGE LOADER`. `src/install/test-boot-choice.sh` covers it on fake
disks, failed writes included.

**From the stock system** - the stock Rigol updater: `src/install/build-gel.py` packs `OpenDM858Update.GEL` - a gzip tar
in the format of the stock's own `rigol/build_gel.sh` and `rigol/shell/do_update.sh`, which unpacks it to `/mnt/tmp` and
runs `shell/do_extract.sh` as root after checking its `product_name=DM2058` line. Our `do_extract.sh` checks the parts,
then makes its backups next to the update file, whose path the updater keeps in the property `sys.rigol.gel_path`: the
recovery slot (p10) while it holds the stock's image, `/rigol/data` (calibration, licence, productconfig) and this
meter's stock loader (the first 4 MiB of the user area). Each copy is read back from the stick. One that is not whole
stops the install before anything in the meter changes, with the reason on the updater's screen. A copy that is there
already is not made again; another meter's stays, and this one's goes next to it with the date in its name. The rest is
the work of `emmc-install.sh`, which is in the update file too and checks the image and the loader before it writes:

![What the first installation writes, in 8 steps, and what the meter starts if the power goes. OpenDM858's loader is
kept in p8, its image goes into p10, Rigol's loader is kept in p8, and OpenDM858's loader goes to sectors 16 to 79. The
spare place holds Rigol's loader all along. The meter starts Rigol's software up to step 8, then
OpenDM858](images/dm858-writes-install.svg)

Our loader goes in only if the copy of the stock's was kept (`/data/opendm858/opendm858-stock-loader.img`). Where it
does not go in, or does not take, the stock's loader starts OpenDM858, by the `boot-recovery` command in `misc`. Two
files next to the update file change what is written: with `opendm858-no-loader.txt` the stock's loader stays and starts
OpenDM858 that way, with `opendm858-stock-default.txt` it stays and starts the stock. `src/install/test-boot-choice.sh`
runs it and `emmc-install.sh` on files standing in for the eMMC. The user starts the update from the stock's
*System/Utility → Update* screen. The stock also has `force_update_gel.sh`, which it runs 20 s after its start when the
stick holds `force_update_blue_damselfish.txt`: it takes a `DHO4000Update.GEL` or a `HDO4000Update.GEL`.

## Rescue over the UART

The console on UART0 (a CH340 adapter, `/dev/ttyUSB0`, 115200 8N1) speaks in every boot state, also when the panel is
dark. The stock loader waits two seconds for a key there, and these scripts catch the moment:

```sh
src/fel/uart-capture.sh 60                         # watch the console
src/fel/uart-react.sh x "stop autoboot" 60         # press a key the moment the window opens: the U-Boot shell
src/fel/uart-key.sh "run setargs_mmc boot_normal"  # type into that shell: the stock system
src/fel/uart-key.sh "efex"                         # ... or FEL, then fel-boot.sh
```

The windows redraw their countdown over one line with `\r`, so `uart-react.sh` reads raw chunks and reacts on the prompt
text itself - pressing by hand inside two seconds is a lottery. What the stock U-Boot's shell offers: `run setargs_mmc
boot_normal` (the stock - the bootargs step matters, `run boot_normal` alone boots the kernel without them and it
hangs), `run boot_recovery` (the recovery slot), `efex` (FEL - then `fel-boot.sh` on the PC). The `efex` **window**
ignores console keys (only the shell's `efex` command enters FEL), and only one process may read the UART at a time -
overlapping watchers split the bytes and miss the prompts. Note that the `boot-recovery` command in `misc` is **not**
self-clearing on this loader: once set, every power-on goes to the recovery slot until `emmc-install.sh switch normal`
(or *Starts with* in the settings) clears it.

## OpenDM858's loader

The stock loader (BOOT0 + U-Boot 2014.07 + the boot logo + two "Hit any key" windows) costs
~4.5 s of every boot. OpenDM858's is mainline U-Boot 2026.10 (`src/uboot`) with
a falcon-mode SPL patch: the SPL reads the p10 recovery image itself and jumps straight to
Linux. U-Boot proper, the rest of the file, is for FEL boots.

Where it lives: **user-area sector 16 (8 KiB)**, exactly where the stock boot0 sat, and like that one 32 KiB: the SPL
and its padding. `emmc-install.sh loader install IMG` writes them from `u-boot-sunxi-with-spl.bin`; `loader backup`
copies the stock loader (4 MiB of the user area) to `/data/opendm858` or the folder named, and `loader restore FILE`
brings it back.

The boot chain: BROM -> our SPL (DRAM init) -> falcon reads the Android-v0 image header from
p10 -> each part to the address the header names (the zImage to 0x42000000, the initramfs to
0x43400000, the DTB to 0x43000000 in r2; `uboot/dm858-falcon.h` checks them first) -> Linux, which finds the
initramfs's exact range in the DTB appended to the zImage. Measured on the unit (UART timestamps): reset -> SPL 0.6 s,
SPL -> "Starting kernel" 0.9 s, kernel+initramfs+app 2.3 s, **UI in ~3.9 s**, against ~10 s with the stock loader.

The falcon path only runs when the SPL is the boot ROM's payload from the eMMC: a FEL boot always runs full U-Boot
(`fel-boot.sh`), whose bootcmd reads the same header. The SPL never reads `misc` or p6, so with our loader at sector 16
the meter boots OpenDM858, and nothing at all when p10 holds no good image: the stock comes back only with the stock
loader.

### Back to the stock loader

The user area before the first partition, as read on a DM858 (read-only):

| Sectors | At | What |
|---|---|---|
| 0 | 0 | the MBR (`55 aa`): p1 UDISK (FAT32) from sector 39657472, p2 from sector 73728, an extended partition from sector 1 |
| 1-13 | 512 | the extended records, one per logical partition (p5-p17) |
| 16-79 | 8 KiB | the loader. Stock boot0: `eGON.BT0` at 4, its header length (`30 00 00 00`) at 0x14, `4.0` at 0x2c. Ours (a mainline U-Boot SPL): `eGON.BT0` at 4, `SPL` at 0x14 |
| 256-319 | 128 KiB | the stock boot0's spare copy, the same bytes: it stays |
| 24512-24521 | 12 MiB - 32 KiB | a 5 KiB test pattern, by which a loader tunes the eMMC's timing |
| 24576-26783 | 12 MiB | the stock U-Boot package (`sunxi-package`), its spare copy |
| 32800-35007 | 16 MiB + 16 KiB | the same package: the one boot0 tries first |
| 40960-41087 | 20 MiB | Allwinner's list of the partitions (`softw411`), four copies: the stock U-Boot finds p6 and p10 in it by name |

Everything between them is zeros. OpenDM858 writes sectors 16-79 here, and puts sectors 80-8191 back as the backup has
them when something covers the spare copy.

A stock loader backup is the first 4 MiB of this, taken while the stock loader is in place. Every tool tells the two
loaders apart by the `SPL` at 0x14, and refuses a "backup" that holds ours (one taken after the install) - it would
bring nothing back. A backup is written back **only from sector 16 on**: our install never touches sectors 0-15 (the
table fills 0-13), and writing them would replace the partition table with whatever the file holds - harmless with this
meter's own backup, destructive with another meter's. A whole eMMC dump of the meter serves too: only its first 4 MiB
are used.

Where the copies are: `/data/opendm858/opendm858-stock-loader.img` in the meter, refreshed each time the stock loader is
about to be replaced; and `opendm858-stock-loader.img` on the install stick (where another meter's is there already, it
stays, and this one's has the date in its name). *Starts with: Stock* and `emmc-install.sh default stock` look in the
meter first (`dm858-stock-loader-latest.img`, there or in `/data/media/sdcard`, counts too), then take the stock loader
from its spare place on the eMMC; the app also looks on the USB sticks. Without any they write nothing.

Each switch leaves a meter that starts, wherever it stops: while sector 16 is written, the spare place has the stock's
loader. To OpenDM858 is refused while p10 holds no image that our loader boots, to the stock while p6 holds no boot
image.

![What Starts with writes, and what the meter starts if the power goes. To Rigol's software in 3 steps, Rigol's loader
to sectors 16 to 79; the meter starts OpenDM858 up to step 1, then Rigol's software. To OpenDM858 in 4 steps: Rigol's
loader kept in p8, then OpenDM858's loader to sectors 16 to 79; the meter starts Rigol's software up to step 4, then
OpenDM858](images/dm858-writes-switch.svg)

With the stock loader at sector 16 already, *Starts with: Stock* has only the command in `misc` to clear, if one is
there, and needs no backup.

After switching to the stock, restart the meter. OpenDM858 restarts and switches off through the front-panel MCU,
which owns the meter's power (`src/initramfs/files/sbin/meter-power`, run by init's shutdown): `reboot`, *System →
Restart* and the restart after an update power-cycle the whole meter, and `poweroff` switches it off as its power key
does. A reset of the SoC alone leaves the panel powered, still holding the setup our panel driver sent it; Rigol's
loader sets the panel up as if from power-on, so the stock would come up with the backlight on and no picture (its
`pwm device hdl is NULL` messages are there on every boot and are not the cause). `reboot efex` still resets the SoC
alone, as FEL needs.

## Not known

- **A key for the recovery slot or for FEL.** The stock loader acts on an analog key value at power-on (0x10..0x13 the
  recovery slot, 0x2..0x8 fastboot), but which key of the meter gives one, if any, has not been found. The panel's keys
  go through the MCU on `ttyS3`, which U-Boot does not read. The `2` on the UART that boot0 takes for FEL has not been
  tried.
- **The spare loader on a real meter.** The boot ROM's code takes it when the loader at sector 16 is broken
  ([above](#the-pieces)). Nobody has broken that one on a meter to see it.

## Related

- The partition table: [dm858-storage.md](dm858-storage.md).
- The FEL boot, for development: `src/fel/fel-boot.sh`,
  [dm858-fel-from-stock.md](dm858-fel-from-stock.md).
- The kernel and the initramfs: [dm858-kernel.md](dm858-kernel.md).
