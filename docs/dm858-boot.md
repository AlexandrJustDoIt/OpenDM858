# DM858 boot process

How the DM858 boots, what the stock loader can do, and where OpenDM858 hooks in. Everything here comes from
read-only dumps of the stock eMMC (`/home/alex/Projects/BuckupMMC_DM858/partitions/`: the 36 MiB loader gap, the
`env` (p5) and `misc` (p9) partitions, the `boot` image (p6)) and from the strings in the stock U-Boot. Nothing
has been written to a unit.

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
                                └─ boota: Android boot image -> kernel + ramdisk (+ DTB)
                                     └─ init (the whole system is in the initramfs for OpenDM858)
```

## The pieces

- **BROM.** The SoC's mask ROM looks for a boot medium in order: SD, then eMMC, and falls back to FEL over USB
  (`1f3a:efe8`, the `reboot-efex` / `fel-boot.sh` path this project uses). There is no SD slot on the DM858
  (the mmc0 controller probes and times out on every stock boot), so eMMC is the only boot medium and FEL is the
  way in when the medium is broken.
- **boot0 / SPL.** Initialises DRAM and loads U-Boot. It lives with U-Boot in the unpartitioned area before p2
  (sectors 1..73727, about 36 MiB; dumped as `gap-0-36MiB.img`) and possibly in the eMMC hardware boot
  partitions `mmcblk0boot0/boot1` (4 MiB each, also dumped). The exact split is not analysed yet.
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
  a key can send it to FEL. Which physical key gives 0x10..0x13 on this hardware is to be confirmed on the unit
  (the panel keys go through the MCU on ttyS3 and are invisible to U-Boot; the likely candidate is POWER).
- **The boot image.** Android v0 (magic `ANDROID!`, page 2048): a header, the kernel (stock: 13.6 MB at
  0x40008000), the ramdisk (3 MB at 0x41000000). The stock image's dt field is 0 - its kernel carries its own
  DTB. `boota` copies the segments to the addresses in the header and starts the kernel **without any DTB**
  (verified on the unit over the UART: the kernel started and died silently with an external DTB). OpenDM858
  therefore appends its DTB to the kernel image (`CONFIG_ARM_APPENDED_DTB`, `build.sh` cats zImage + dtb): the
  kernel finds it itself, and a bootloader that passes a valid DTB (the FEL boot's `booti`) still takes
  precedence.
- **The system.** The stock: the Android kernel + initramfs mounts p7 (system) and p15 (rigol - the meter app,
  `blueDamsel` daemon, calibration and licence). OpenDM858: its own kernel and a self-contained initramfs; it
  mounts p15 read-only when the stock data is wanted and never writes to eMMC.

**Calibration is per unit.** The `cali_*.cal` files of p15 (`/rigol/data`) are unique to each meter, so
OpenDM858 never trusts a calibration baked into its image: at first boot the init mounts p15 read-only and
copies its `data` folder to `/opendm858-cal`, and the decode loads from that copy first (then from
`/rigol/data` if someone mounted p15 there, and only then falls back to the provisional linear scaling).
An image built with the old `caldata/` folder would have read every other meter with one unit's calibration -
that baking is gone.

## Where OpenDM858 installs

Exactly the OOS scheme, on the stock eMMC instead of the stock SD card: OpenDM858 goes into the **recovery
slot (p10)** as an Android boot image; **p6 (the stock boot) is never written**.

- Boot the stock system: power on normally.
- Boot OpenDM858: `adb reboot recovery`, or `misc` set to `boot-recovery`
  (`kernel/sunxi/emmc-install.sh switch recovery`), or hold the recovery key at power-on if the key turns out
  to work.
- Back to stock: a normal reboot (and `emmc-install.sh switch normal` clears `misc` again).

**The persistent default** (`emmc-install.sh default us|stock`, or the meter's System menu → Boot Default):
`adb reboot recovery` is a one-shot, so "boot OpenDM858 every power-on" needs a flag. `default us` writes the
`boot-recovery` command into `misc` **and** breaks the magic of the stock boot image in p6 (`ANDROID!` →
`OPEN858!`): the loader's normal path fails its image check and falls through to the recovery slot - the trick
OOS uses on the DHO stock card (`switch.py` writes `OOSK` over `KRNL` there). `default stock` restores
`ANDROID!` and clears `misc`, so the stock loader boots the stock again - the bytes to put back are the
well-known magic. With our falcon loader at sector 16 the flags are not enough: it boots the recovery slot
whatever they say ([below](#back-to-the-stock-loader)), so `default stock` and the menu's Boot Default also put
the stock loader back from its backup, and `default us` puts ours back. The menu does the same writes directly.

Safety: `emmc-install.sh` backs p10 up to the UDISK volume (p1) before writing anything, refuses images that do
not start with `ANDROID!` or do not fit, and dry-runs without `--yes`. The stock recovery image that p10 holds
today is kept in that backup. The stock's own recovery, p6, p15 (calibration, licence), the loader gap and the
env are not touched at all. FEL remains the last-resort recovery for every step.

## The install image

`kernel/sunxi/mkbootimg.py` packs our kernel, initramfs and DTB into the same v0 format the stock loader's
`boota` takes (page 2048). The ramdisk address is **0x41000000** everywhere: `boota` honors the header
addresses (its log prints "RAM disk load addr"), our FEL U-Boot's `bootcmd` (`bootz 0x42000000
0x41000000:0x800000 0x43000000`) uses the same one, and the DTB's `/chosen` carries the window statically
(`linux,initrd-start`) since `boota` passes no initrd information of its own. The DTB also rides in the
Android "second" segment and the sunxi `dt` field - `boota` reads neither into the kernel, but the fields
cost nothing.

```sh
python3 kernel/sunxi/mkbootimg.py \
    kernel/sunxi/out/base/Image \
    kernel/sunxi/initramfs.cpio.gz \
    kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb \
    /tmp/opendm858-boot.img
```

## How the kernel gets its DTB

Three facts learned the hard way, each worth a black screen:

- **`boota` passes its own DTB in r2.** It carries an internal tree (its log: `fdt addr: 0xb6e89f78`) and even
  patches its DRAM node before boot (`update dtb dram start/end`). That tree is BSP-shaped: a mainline kernel
  booted with it finds none of its nodes and dies silently before the console. So the kernel must bring its
  own tree: `CONFIG_ARM_APPENDED_DTB=y`, `cat zImage dtb > Image` (`build.sh`), the appended tree overriding
  whatever the loader passed.
- **`CONFIG_ARM_ATAG_DTB_COMPAT` must be OFF.** With it on, the decompressor folds the loader's ATAGs into our
  tree - the live ones from `boota`, or stale ones sitting at RAM+0x100 after a stock boot when going through
  FEL ("try the typical 0x100 offset and hope for the best", in the kernel's own words). The result is a
  corrupted memory/cmdline picture and the classic symptom: the picture freezes mid-frame at a random line
  with exactly **one** `dispaly` interrupt in `/proc/interrupts` for the whole uptime.
- **The timer node is load-bearing for the slot.** The stock loader never programs CNTFRQ, so without
  `timer { clock-frequency = <24000000>; }` the arch timer probes "0.00MHz", divides by zero and the boot dies
  before init. Our FEL U-Boot does program CNTFRQ with the same 24 MHz, so the node is a no-op there.

The FEL path boots the same `Image` through our U-Boot (`fel-boot.sh`): same kernel, same tree, same ramdisk
address - the two paths differ only in who loads them.

## Updating OpenDM858

Two paths, both writing only the recovery slot:

**From our system** - System menu → *Install Update* opens a file browser on the USB stick (the app mounts
`/dev/sda1` and the like at `/mnt/usb`; `/media` and `/mnt/media_rw` count too). Only the stick is listed: the
UDISK volume holds backups, not updates. Picking a `.GEL`, `.img` or `.tar.gz` asks *Install this update?*
(files named like backups are refused); a GEL or tar is unpacked to `/tmp` and the boot image inside it is
used. The app checks the `ANDROID!` magic and the slot size, backs the current slot up inside the meter
(`/data/opendm858/opendm858-p10-backup.img`, one file, overwritten each time - on the stick it looked like an
update), writes p10 and restarts the meter. The running system is in RAM, so rewriting the slot underneath it
is safe. Without a stick, `emmc-install.sh` over ssh writes the slot too. Versions of the app itself are in
About.

**From the stock system** - the stock Rigol updater: `kernel/sunxi/build-gel.py` packs `OpenDM858Update.GEL` -
a gzip tar in the format of the stock's own `rigol/build_gel.sh` and `rigol/shell/do_update.sh`, which unpacks
it to `/mnt/tmp` and runs `shell/do_extract.sh` as root after checking its `product_name=DM2058` line. Our
`do_extract.sh` checks its files first (the image and its size, our loader), then backs up: the recovery slot
(p10) and `/rigol/data` (calibration, licence, productconfig) to the stick, and this meter's stock loader (the
first 4 MiB of the user area) into the meter, `/data/opendm858/opendm858-stock-loader.img`, and onto the stick.
Then it writes the image to p10, our loader to sector 16 - only if that copy of the stock loader was kept - and
the default-boot flag. Files on the stick change that: `opendm858-stock-default.txt` (no flag, and the stock
loader stays), `opendm858-no-flag.txt` (no flag), `opendm858-no-loader.txt` (the stock loader stays).
`kernel/sunxi/test-boot-choice.sh` runs it, and `emmc-install.sh`, on files standing in for the eMMC. The stock
also has `force_update_gel.sh`,
which updates from a `<model>Update.GEL` on a USB stick when a flag file is present - install without touching
the UI at all. Which stock UI entry takes the GEL (`Storage > Upgrade` on the DHO) is to be confirmed on the
unit; the daemon has `ApiUtility_SetUpdate`, so the app-side path exists.

## Rescue over the UART

The console on UART0 (the CH340 adapter, `/dev/ttyUSB0`, 115200 8N1) is the way out of every boot state, and
the stock loader's two-second windows automate:

```sh
kernel/sunxi/uart-capture.sh 60            # watch the console (it works even when the panel is dark)
kernel/sunxi/uart-react.sh x "stop autoboot" 60   # press a key the moment the window opens
kernel/sunxi/uart-react.sh x "enter efex" 60      # ... or the one that enters FEL
kernel/sunxi/uart-key.sh "run boot_normal"        # type into the U-Boot shell
```

The windows redraw their countdown over one line with `\r`, so `uart-react.sh` reads raw chunks and reacts on
the prompt text itself - pressing by hand inside two seconds is a lottery. What the shell offers, whatever the
eMMC boots: `run setargs_mmc boot_normal` (the stock - the bootargs step matters, `run boot_normal` alone boots
the kernel without them and it hangs), `run boot_recovery` (the recovery slot), `efex` (FEL - then `fel-boot.sh`
on the PC). The `efex` **window** ignores console keys (only the shell's `efex` command enters FEL), and only
one process may read the UART at a time - overlapping watchers split the bytes and miss the prompts. Note that
the `boot-recovery` command in `misc` is **not** self-clearing on this loader: once set, every power-on goes to
the recovery slot until `emmc-install.sh switch normal` (or the menu switch) clears it.

## To verify on the unit

1. `emmc-install.sh show` from the stock - the current p10 and the `misc` contents (read-only).
2. `adb reboot recovery` on the stock - does the loader honour it and boot p10? (If it boots the stock recovery
   screen, the slot works and the install is safe.)
3. Which key, if any, gives the recovery key value 0x10..0x13 at power-on (try POWER, held over power-up).
4. `emmc-install.sh backup`, `install`, `switch recovery` - then the boots: normal, `reboot recovery`, and the
   key.
5. After installing OpenDM858: check that the stock still boots normally and that p15 is intact
   (`ls /rigol` in the stock).
6. **The default-boot fallback** (before trusting `default us`): with OpenDM858 in p10, change only the magic
   of p6 (`emmc-install.sh default us`), power-cycle, and see whether the loader falls through to recovery.
   If it hangs instead, the flag must rely on `misc` alone or on the key - FEL brings the meter back in any
   case (`reboot-efex` or `fel-boot.sh`).
7. **The stock updater and the GEL**: find the stock UI entry that installs `OpenDM858Update.GEL` from a USB
   stick (the daemon has `ApiUtility_SetUpdate` and the rigol partition has `do_update.sh`/`force_update_gel.sh`,
   so the path exists) and run our GEL through it; check `opendm858-install.log` on the stick and the
   `sys.rigol.upstate` progress on screen. Then System → Install Update in our app, picking the GEL on the stick.

## Related

- The partition table: [dm858-storage.md](dm858-storage.md).
- The FEL boot this replaces for daily use: `kernel/sunxi/fel-boot.sh`, [dm858-fel-from-stock.md](dm858-fel-from-stock.md).
- The kernel and the initramfs: [dm858-kernel.md](dm858-kernel.md).

## Our own U-Boot: done - falcon boot from sector 16

The stock loader (BOOT0 + U-Boot 2014.07 + the boot logo + two "Hit any key" windows) cost
~4.5 s of every boot. It is replaced by mainline U-Boot 2026.10 (`kernel/sunxi/uboot`) with
a falcon-mode SPL patch: the SPL reads the p10 recovery image itself and jumps straight to
Linux - U-Boot proper never runs. Full U-Boot stays reachable with `c` at the SPL prompt
(BCB, bootcmd, efex, mmc).

Where it lives: the R40 BROM **ignores eMMC boot partitions** (that trick is H3+), it loads
the boot image from **user-area sector 16 (8 KiB)** - exactly where the stock boot0 sat
(`eGON.BT0` verified). `emmc-install.sh loader install IMG` writes our
`u-boot-sunxi-with-spl.bin` there (`dd bs=1k seek=8`); `loader backup` / `loader restore`
keep the stock loader safe (4 MiB of the user area, UDISK + /data/opendm858).

Bootchain now: BROM -> our SPL (DRAM init) -> falcon reads the Android-v0 image header from
p10 (kernel_size/ramdisk_size from the header) -> kernel 0x42000000, ramdisk 0x41000000 (the
DTB /chosen initrd window is static), dtb 0x43000000 in r2 -> Linux. Measured on the unit
(UART timestamps): reset -> SPL 0.6 s, SPL -> "Starting kernel" 0.9 s, kernel+initramfs+app
2.3 s, **UI in ~3.9 s** (was ~10 s with the stock loader).

Notes: the falcon path only runs when SPL is the BROM payload (a FEL boot always runs full
U-Boot - that is the rescue path, `fel-boot.sh`); if falcon fails to parse the image it
falls back to full U-Boot automatically. The SPL never reads misc or p6 (`spl_start_uboot`
only looks for `c` on the serial console), so with our loader at sector 16 the meter boots
OpenDM858 whatever the flags say: the stock comes back only with the stock loader.

### Back to the stock loader

The first 4 MiB of the user area, as read on the unit (read-only, 2026-12-09):

| Where | What |
|---|---|
| sector 0 | the MBR (`55 aa`): p1 UDISK (FAT32) from sector 39657472, p2 from sector 73728, an extended partition from sector 1 |
| sector 1 | the first extended record |
| sector 16 (8 KiB) | the loader. Stock boot0: `eGON.BT0` at 4, its header length (`30 00 00 00`) at 0x14, `4.0` at 0x2c. Ours (a mainline U-Boot SPL): `eGON.BT0` at 4, `SPL` at 0x14 |
| up to 36 MiB | the rest of the boot area; the first partition (p2) starts there |

A stock loader backup is these 4 MiB taken while the stock loader is in place. Every tool tells the two loaders
apart by the `SPL` at 0x14, and refuses a "backup" that holds ours (one taken after the install) - it would bring
nothing back. A backup is written back **only from sector 16 on** (`bs=512 skip=16 seek=16 count=8176`): our
install never touches sectors 0-15, and writing them would replace the partition table with whatever the file
holds - harmless with this meter's own backup, destructive with another meter's. A whole eMMC dump of the meter
serves too: only its first 4 MiB are used.

Where the copies are: `/data/opendm858/opendm858-stock-loader.img` in the meter - the GEL install, `loader
install` and the menu's Boot Default (on) keep it, refreshed each time the stock loader is about to be replaced;
`opendm858-stock-loader.img` on the install stick (a stick that holds one already - another meter's, or from an
earlier install - keeps it, and this one goes next to it with the date in its name); and `dm858-stock-loader-latest.img` in the UDISK folder from
`emmc-install.sh`. The menu's Boot Default (off) and `emmc-install.sh default stock` look in the meter first,
then on the USB sticks; without a good backup they write nothing. Each switch writes in the order that leaves a
bootable meter if it stops half way: to the stock, the loader first, then the flags (the stock loader boots
OpenDM858 by the flags until they change); to OpenDM858, the flags first, then our loader. With the stock loader
still at sector 16 (installed without ours), the flags alone switch, and no backup is needed.

0.0.1 and 0.0.2 kept the backup only on the stick, and their Boot Default looked only in the meter, after it had
already changed the flags: it answered "no stock loader backup", or showed Stock while the meter booted
OpenDM858. The recovery for those meters is in the README (Back to the stock).

After switching to the stock, **power the meter off and on**: a warm restart out of OpenDM858 can leave the
stock's screen dark (`[DISP] disp_lcd_pwm_enable: pwm device hdl is NULL` - the stock's display driver does not
set up the backlight PWM; its loader does at power-on). Seen in a community rescue of a meter installed with
0.0.1.
