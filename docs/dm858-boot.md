# DM858 boot process

How the DM858 boots, what the stock loader can do, and where OpenDM858 hooks in. The stock's part comes from read-only
dumps of its eMMC - the 36 MiB before the first partition, the `env` (p5) and `misc` (p9) partitions, the `boot` image
(p6) - and from the strings in its U-Boot.

## The chain

```
power on
  └─ BROM (the sun8i-r40 mask ROM)
       ├─ SD card (mmc0)  – no slot is wired on the DM858, so this never finds anything
       ├─ eMMC  (mmcblk0) – the boot medium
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

With OpenDM858 installed, the loader at sector 16 decides; both read the same image header in p10:

```mermaid
flowchart TD
    BROM["Boot ROM (R40)"] -->|"the loader at sector 16 of the eMMC"| L{"which loader?"}
    BROM -.->|"no valid loader"| FEL["FEL over USB: fel-boot.sh"]
    L -->|"OpenDM858: falcon SPL"| SPL["SPL reads the p10 header and checks its addresses (dm858-falcon.h)"]
    SPL -->|"good"| LX["Linux + initramfs: OpenDM858"]
    SPL -->|"no good header, or c on the UART"| UB["full U-Boot, its bootcmd"]
    UB -->|"misc boot-recovery, or p6 magic OPEN858!"| P10["p10: the parts to the header's addresses, bootz"]
    UB -->|"otherwise, or no image in p10"| PROMPT["U-Boot's prompt on the UART: it cannot start the stock"]
    P10 --> LX
    L -->|"stock boot0"| SU["stock U-Boot"]
    SU -->|"misc boot-recovery, or p6 magic OPEN858!"| BOOTA["boota p10: the header's addresses"]
    SU -->|"otherwise"| P6["p6: the stock system"]
    BOOTA --> LX
```

## The pieces

- **BROM.** The SoC's mask ROM looks for a boot medium in order: SD, then eMMC, and falls back to FEL over USB
  (`1f3a:efe8`), where `fel-boot.sh` takes over. There is no SD slot on the DM858 (the mmc0 controller probes and times
  out on every stock boot), so eMMC is the only boot medium and FEL is the way in when the medium is broken.
- **boot0 / SPL.** Initialises DRAM and loads U-Boot. It starts at sector 16 (8 KiB) of the unpartitioned area before
  p2, with a spare copy at 128 KiB, and U-Boot is further on in the same area ([the map](#back-to-the-stock-loader)).
  The eMMC's hardware boot partitions `mmcblk0boot0/boot1` are empty. The stock's boot0 can also jump into the boot
  ROM's FEL mode, by its code: on the flag that `reboot efex` leaves in the SoC's RTC (`0x5aa5a55a` at `0x01c20508`),
  and on a `2` typed on the UART in its first 30 ms. OpenDM858's loader looks for neither, so `reboot efex` reaches FEL
  only while the stock loader is in place.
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

OpenDM858 goes into the **recovery slot (p10)** as an Android boot image, as the OOS project does on the DHO. The stock
system stays whole: in its boot image, p6, only the eight bytes of the magic ever change, for the default boot below.

With the stock loader at sector 16:

- A normal power-on boots the stock system.
- `adb reboot recovery` boots OpenDM858 once.
- `misc` set to `boot-recovery` (`src/kernel/sunxi/emmc-install.sh switch recovery`) boots OpenDM858 at every start,
  until `emmc-install.sh switch normal` clears it.

OpenDM858's own loader boots the recovery slot whatever the flags say ([below](#opendm858s-loader)).

**The persistent default** (`emmc-install.sh default us|stock`, or *System → Starts with* in the meter's settings) sets
flags for every power-on. `default us` writes the `boot-recovery` command into `misc` **and** breaks the magic of the
stock boot image in p6 (`ANDROID!` → `OPEN858!`): the loader's normal path fails its image check and falls through to
the recovery slot - the trick OOS uses on the DHO stock card (`switch.py` writes `OOSK` over `KRNL` there).
`default stock` restores `ANDROID!` and clears `misc`, so the stock loader boots the stock again - the bytes to put back
are the well-known magic. With our falcon loader at sector 16 the flags are not enough: it boots the recovery slot
whatever they say ([below](#back-to-the-stock-loader)), so `default stock` and *Starts with: Stock* also put the stock
loader back from its backup, and `default us` puts ours back. The settings do the same writes directly.

Safety: `emmc-install.sh` keeps p10 in the meter and on the UDISK volume (p1) before writing anything, refuses images
that do not start with `ANDROID!` or do not fit, and dry-runs without `--yes`. The stock's system (p7), its data and
calibration (p15) and its loader's environment (p5) are never written.

## The install image, and where it goes in RAM

`src/kernel/sunxi/mkbootimg.py` packs our kernel, initramfs and DTB into the v0 format the stock loader's `boota`
takes (page 2048): `out/opendm858-boot.img`. Its header says where each part goes in RAM, and every loader
follows it: the stock `boota` (its log prints "RAM disk load addr"), our falcon SPL and our full U-Boot. The
addresses are U-Boot's own layout for 32-bit Allwinner boards with 256 MiB or more
(`include/configs/sunxi-common.h`: "32M uncompressed kernel, 16M compressed kernel, 1M fdt, 1M script, 1M pxe,
1M dt overlay and the ramdisk at the end"), kept in `src/kernel/sunxi/layout.env`:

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
kernel ends below the zImage. The picture holds only what `layout.env` fixes - `src/kernel/sunxi/draw-layout.py`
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
unpack past the zImage. `src/kernel/sunxi/check-layout.sh` holds the DTS, the falcon SPL, the U-Boot bootcmd and the
tools to `layout.env`; CI runs it, and the kernel build with the fresh `System.map`. `test_mkbootimg.py` tests the
packer.

Every loader that boots it reads the header: the stock `boota`, our falcon SPL and our full U-Boot's bootcmd.

```sh
python3 src/kernel/sunxi/mkbootimg.py   # out/base/zImage, initramfs.cpio.zst, out/base/*.dtb -> out/opendm858-boot.img
python3 src/kernel/sunxi/build-gel.py   # the image and uboot/out/u-boot-sunxi-with-spl.bin -> out/OpenDM858Update.GEL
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
together in `OpenDM858Update.GEL`. Every path keeps the release's loader in the meter for the boot choice
(`/data/opendm858/u-boot-sunxi-with-spl.bin`, which *Starts with* puts at sector 16). The image and its loader
go in together. Three paths, after the rules they share.

**What guards an install.** Each write is ordered so that a power cut, or a write that fails, leaves a whole system to
boot wherever that is possible:

- **The slot is written header last.** The flags go to the stock first (back as they were at the end), the
  header sector of p10 is blanked, the rest of the image is written and read back, and the header sector goes in
  last. Stopped anywhere, the slot holds the image before, the new one, or no image - never half of one. A write that
  fails while the system runs puts the slot's previous content back the same way (kept in
  `/data/opendm858/opendm858-p10-backup.img`).
- **A loader is checked the way the boot ROM checks it** (the eGON checksum over its length). A damaged loader
  file is refused before anything is written; a loader at sector 16 whose checksum fails - a write that stopped
  half way - is replaced by the next install, and `default stock` or *Starts with: Stock* put the stock loader
  back over it.
- **An image without its loader must suit the one at sector 16**: its header's addresses are checked with the
  falcon SPL's own rules (`uboot/dm858-falcon.h`, which `check-layout.sh` holds the copies to). One outside them
  is refused, with the advice to put its release's loader next to it.

Two windows are left:

- **No image in the slot, under OpenDM858's loader.** The stock loader then boots the stock (the flags are clear), and
  the update can be run again from there. OpenDM858's loader boots nothing: its SPL finds no image, and the U-Boot
  behind it cannot start the stock (`src/kernel/sunxi/uboot/README.md`). A power cut while the image is written leaves
  such a meter dark at every power-on, waiting at U-Boot's prompt on the UART. That prompt can read the backups in
  `/data/opendm858` (`ext4load`) and write the eMMC (`mmc write`); nobody has tried a rescue that way.
- **The loader write itself.** A cut inside its first 32 KiB (a few milliseconds) leaves a loader the boot ROM refuses,
  and the meter waits on USB - FEL, from where `fel-boot.sh` and a second `install` bring it back.

`src/kernel/sunxi/fuzz-installs.py` checks the rest: it runs the installs on fake meters, cuts the power or fails the
write at every write of every path, and reads what the meter would boot (CI runs it with `--quick`). It counts an empty
slot under OpenDM858's loader as one that boots the stock, so it does not report the first window.

**From our system** - *Updates > From the USB stick* in the settings opens a file browser on the USB stick (the app
mounts `/dev/sda1` and the like at `/mnt/usb`; `/media` and `/mnt/media_rw` count too). Only the stick is listed: the
UDISK volume holds backups, not updates. Picking a `.GEL`, `.tar.gz` or a boot image (`.img`) asks *Install this
update?* (files named like backups are refused); a download - the release on offer, or one of *Updates > Older
versions* - ends in the same question. A GEL is unpacked to `/tmp`. The app takes the image and the loader from it (a
bare image: the loader next to it), keeps the loader as above and puts it at sector 16 first when ours is there and
differs (a stock loader stays: the owner's choice). The loader it replaces is kept in
`/data/opendm858/opendm858-loader-before-update.bin` until the new one reads back right, then deleted. A write that
fails puts it back at once; after a meter stopped half way the file is still there, and a FEL boot puts it back:
`emmc-install.sh loader install /data/opendm858/opendm858-loader-before-update.bin --yes`. Then the app keeps the
current slot inside the meter (`/data/opendm858/opendm858-p10-backup.img`, one file, overwritten each time - on the
stick it looked like an update), writes p10 as above and restarts the meter. The running system is in RAM, so
rewriting the slot underneath it is safe. Versions of the app itself are in About.

**Over ssh** - copy `emmc-install.sh`, `u-boot-sunxi-with-spl.bin` and `opendm858-boot.img` into one folder on
the meter and run `emmc-install.sh install opendm858-boot.img --yes`. It does what the app does: checks both files
before writing anything, keeps the loader, puts it at sector 16 first when ours is there and differs (the loader it
replaces kept in `opendm858-loader-before-update.bin` until the new one reads back, and put back at once when it
does not take), then keeps the slot in the meter and on the UDISK volume and writes the image as above. A loader
elsewhere is named after the image: `install IMAGE LOADER`. `src/kernel/sunxi/test-boot-choice.sh` covers it on fake
disks, failed writes included.

**From the stock system** - the stock Rigol updater: `src/kernel/sunxi/build-gel.py` packs `OpenDM858Update.GEL` - a
gzip tar in the format of the stock's own `rigol/build_gel.sh` and `rigol/shell/do_update.sh`, which unpacks it to
`/mnt/tmp` and runs `shell/do_extract.sh` as root after checking its `product_name=DM2058` line. Our `do_extract.sh`
checks its files first (the image and its size, the loader), then backs up: the recovery slot (p10) and `/rigol/data`
(calibration, licence, productconfig) to the stick, and this meter's stock loader (the first 4 MiB of the user area)
into the meter, `/data/opendm858/opendm858-stock-loader.img`, and onto the stick. Then it writes the image to p10, our
loader to sector 16 - only if that copy of the stock loader was kept - and the default-boot flag, and keeps our loader
in the meter in any case. Files on the stick change that: `opendm858-stock-default.txt` (no flag, and the stock loader
stays), `opendm858-no-flag.txt` (no flag), `opendm858-no-loader.txt` (the loader at sector 16 stays).
`src/kernel/sunxi/test-boot-choice.sh` runs it and `emmc-install.sh` on files standing in for the eMMC. The user starts
the update from the stock's *System/Utility → Update* screen. The stock also has `force_update_gel.sh`, which updates
from a `<model>Update.GEL` on a USB stick when a flag file is present.

## Rescue over the UART

The console on UART0 (a CH340 adapter, `/dev/ttyUSB0`, 115200 8N1) speaks in every boot state, also when the panel is
dark. The stock loader waits two seconds for a key there, and these scripts catch the moment:

```sh
src/kernel/sunxi/uart-capture.sh 60                         # watch the console
src/kernel/sunxi/uart-react.sh x "stop autoboot" 60         # press a key the moment the window opens: the U-Boot shell
src/kernel/sunxi/uart-key.sh "run setargs_mmc boot_normal"  # type into that shell: the stock system
src/kernel/sunxi/uart-key.sh "efex"                         # ... or FEL, then fel-boot.sh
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
~4.5 s of every boot. OpenDM858's is mainline U-Boot 2026.10 (`src/kernel/sunxi/uboot`) with
a falcon-mode SPL patch: the SPL reads the p10 recovery image itself and jumps straight to
Linux - U-Boot proper never runs. Full U-Boot stays reachable with `c` at the SPL prompt.

Where it lives: the R40 BROM **ignores eMMC boot partitions** (that trick is H3+), it loads
the boot image from **user-area sector 16 (8 KiB)** - exactly where the stock boot0 sat
(`eGON.BT0` verified). `emmc-install.sh loader install IMG` writes our
`u-boot-sunxi-with-spl.bin` there (`dd bs=1k seek=8`); `loader backup` / `loader restore`
keep the stock loader safe (4 MiB of the user area, UDISK + /data/opendm858).

The boot chain: BROM -> our SPL (DRAM init) -> falcon reads the Android-v0 image header from
p10 -> each part to the address the header names (the zImage to 0x42000000, the initramfs to
0x43400000, the DTB to 0x43000000 in r2; `uboot/dm858-falcon.h` checks them first, and on a bad
header full U-Boot takes over) -> Linux, which finds the initramfs's exact range in the DTB
appended to the zImage. Our full U-Boot's bootcmd reads the same header. Measured on the unit
(UART timestamps): reset -> SPL 0.6 s, SPL -> "Starting kernel" 0.9 s, kernel+initramfs+app
2.3 s, **UI in ~3.9 s**, against ~10 s with the stock loader.

The falcon path only runs when the SPL is the boot ROM's payload: a FEL boot always runs full U-Boot (`fel-boot.sh`). If
the SPL finds no good image, full U-Boot takes over. The SPL never reads misc or p6 (`spl_start_uboot` only looks for
`c` on the serial console), so with our loader at sector 16 the meter boots OpenDM858 whatever the flags say: the stock
comes back only with the stock loader.

### Back to the stock loader

The first 4 MiB of the user area, as read on the unit (read-only, 2026-12-09):

| Where | What |
|---|---|
| sector 0 | the MBR (`55 aa`): p1 UDISK (FAT32) from sector 39657472, p2 from sector 73728, an extended partition from sector 1 |
| sectors 1-13 | the extended records, one per logical partition (p5-p17) |
| sector 16 (8 KiB) | the loader. Stock boot0 (32 KiB): `eGON.BT0` at 4, its header length (`30 00 00 00`) at 0x14, `4.0` at 0x2c. Ours (a mainline U-Boot SPL, with U-Boot after it: 550 KiB): `eGON.BT0` at 4, `SPL` at 0x14 |
| 128 KiB | the stock boot0's spare copy (ours covers it; it is inside the 4 MiB backup) |
| 12 MiB, ~16 MiB | the stock U-Boot package (`sunxi-package`, ~1.1 MiB) and its spare copy - never touched |
| 20 MiB | 64 KiB of stock data; zeros from there to 36 MiB, where the first partition (p2) starts |

A stock loader backup is these 4 MiB taken while the stock loader is in place. Every tool tells the two loaders
apart by the `SPL` at 0x14, and refuses a "backup" that holds ours (one taken after the install) - it would bring
nothing back. A backup is written back **only from sector 16 on** (`bs=512 skip=16 seek=16 count=8176`): our
install never touches sectors 0-15 (the table fills 0-13), and writing them would replace the partition table with
whatever the file holds - harmless with this meter's own backup, destructive with another meter's. A whole eMMC dump of
the meter serves too: only its first 4 MiB are used.

Where the copies are: `/data/opendm858/opendm858-stock-loader.img` in the meter - the GEL install, `loader
install` and *Starts with: OpenDM858* keep it, refreshed each time the stock loader is about to be replaced;
`opendm858-stock-loader.img` on the install stick (a stick that holds one already - another meter's, or from an
earlier install - keeps it, and this one goes next to it with the date in its name); and `dm858-stock-loader-latest.img`
in the UDISK folder from `emmc-install.sh`. *Starts with: Stock* and `emmc-install.sh default stock` look in the meter
first, then on the USB sticks; without a good backup they write nothing. Each switch writes in the order that leaves a
bootable meter if it stops half way: to the stock, the loader first, then the flags (the stock loader boots
OpenDM858 by the flags until they change); to OpenDM858, the flags first, then our loader. With the stock loader
still at sector 16 (installed without ours), the flags alone switch, and no backup is needed.

After switching to the stock, restart the meter. OpenDM858 restarts and switches off through the front-panel MCU,
which owns the meter's power (`src/kernel/sunxi/meter-power.sh`, run by init's shutdown): `reboot`, *System → Restart*
and the restart after an update power-cycle the whole meter, and `poweroff` switches it off as its power key does.
A reset of the SoC alone leaves the panel powered, still holding the setup our panel driver sent it; Rigol's loader
sets the panel up as if from power-on, so the stock would come up with the backlight on and no picture (its
`pwm device hdl is NULL` messages are there on every boot and are not the cause). `reboot efex` still resets the
SoC alone, as FEL needs.

## Not known

- **A key for the recovery slot or for FEL.** The stock loader acts on an analog key value at power-on (0x10..0x13 the
  recovery slot, 0x2..0x8 fastboot), but which key of the meter gives one, if any, has not been found. The panel's keys
  go through the MCU on `ttyS3`, which U-Boot does not read. The `2` on the UART that boot0 takes for FEL has not been
  tried.
- **boot0's spare copy.** Whether the boot ROM tries the copy at 128 KiB when the loader at sector 16 is broken.
- **The stock loader with the flags on p10 and no image there.** Whether it falls back to the stock.

## Related

- The partition table: [dm858-storage.md](dm858-storage.md).
- The FEL boot, for development: `src/kernel/sunxi/fel-boot.sh`,
  [dm858-fel-from-stock.md](dm858-fel-from-stock.md).
- The kernel and the initramfs: [dm858-kernel.md](dm858-kernel.md).
