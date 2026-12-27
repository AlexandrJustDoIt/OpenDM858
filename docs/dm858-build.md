# Building OpenDM858 for the DM858

Everything builds on a PC with Docker (the ARM cross toolchains and the build tools run in containers); the Rust crates
build with the host toolchain plus the `armv7-unknown-linux-musleabihf` target, the release pinned in
`src/app/rust-toolchain.toml`. No hardware is needed to build; the FEL boot needs the DM858 on USB.

## 1. Prerequisites

Everything is installed by one idempotent script:

```sh
sudo src/kernel/sunxi/setup-host.sh
```

It installs the host toolchain, ARM cross compiler, `dtc`/`mkimage`, `adb`,
Docker, `libusb`/`libfdt`, builds `sunxi-fel` into `src/kernel/sunxi/.fel-tool/`,
adds the user to `dialout`/`docker` and installs Rust with the
`armv7-unknown-linux-musleabihf` target. Re-login once afterwards.

- The kernel and U-Boot builds use `opendm858-kbuild:sunxi-armhf-<hash>` /
  `opendm858-uboot:r40-armhf-<hash>`, built on first use: an image is tagged by the
  hash of its Dockerfile (`src/kernel/sunxi/docker.sh`), so an edited Dockerfile is
  built again, and the base image is pinned by its digest.
- The first build downloads the kernel's and U-Boot's source tarballs into `src/kernel/sunxi/src/` and
  `src/kernel/sunxi/uboot/src/` (gitignored); later ones use them. Every tarball is checked against
  `src/kernel/sunxi/base.sha256` and `src/kernel/sunxi/uboot/uboot.sha256`.

## 2. The meter app (`opendm858`)

```sh
cd src/app/meter
cargo test                                        # unit tests + script checks
cargo build --release --target armv7-unknown-linux-musleabihf
# the static ARMv7 binary: src/app/target/armv7-unknown-linux-musleabihf/release/opendm858
```

On a PC (headless), `cargo run -- --shot out.png` writes a screenshot and `--repl` / `--script` run the UI without a
display. As init it defaults to `--live --display`.

## 3. The mainline kernel

```sh
src/kernel/sunxi/build.sh        # Linux 6.12.121 for the R40: zImage + sun8i-r40-rigol-dm858.dtb
```

The build extracts the kernel.org source, applies `src/kernel/sunxi/patches/*.patch` (the R40 display path on mainline
DRM, the JD9365 panel driver, the R40 PWM driver and the rest; see [dm858-display.md](dm858-display.md) for the display
ones), copies the board DTS, and adds `config.fragment` on top of `sunxi_defconfig`. Results are in
`src/kernel/sunxi/out/base/`, including the installed module tree (`modules.tar.gz`) and a flat `modules/` directory for
the initramfs.

For the fast edit/test loop after a first full build:

```sh
src/kernel/sunxi/build-fast.sh   # re-applies patches and rebuilds incrementally in the volume
```

## 4. U-Boot

```sh
src/kernel/sunxi/uboot/build.sh  # mainline U-Boot 2026.10: u-boot-sunxi-with-spl.bin
```

Based on `Bananapi_M2_Ultra_defconfig` with `CONFIG_DRAM_CLK=480` (the DM858's DDR3 runs at 480 MHz, read from the stock
device tree). Its `bootcmd` boots the image in the recovery slot (p10), at the addresses its header names; for the FEL
flow `fel-boot.sh` loads a uEnv whose `bootcmd` is `bootz 0x42000000 0x43400000:<size> 0x43000000` instead, with
`initrd_high` and `fdt_high` off so nothing is copied. The addresses are U-Boot's standard sunxi layout, in
`src/kernel/sunxi/layout.env` (docs/dm858-boot.md, The install image). The falcon SPL's address check is
`uboot/dm858-falcon.h`; `uboot/test-falcon.c` runs it on the PC.

## 5. The initramfs

```sh
src/kernel/sunxi/initramfs.sh    # -> src/kernel/sunxi/initramfs.cpio.zst (the install image, the FEL boot) and .cpio.gz
```

The script packs:

- busybox: `/init` is busybox init, which runs `/etc/init.d/rcS`;
- `opendm858`, the release build for `armv7-unknown-linux-musleabihf`. Build it first: the script refuses an app built
  from another commit, since About would name that build and a meter would be offered the update it already has.
  `OPEN_DM_ANY_APP=1` packs it anyway;
- the helpers `kdgraphics`, `reboot-efex`, `mmc-bootcfg` and `meter-power`, and the beeper's module;
- dropbear, `wpa_supplicant` with `iw` (`src/kernel/sunxi/build-wpa-supplicant.sh`), and chrony (`chronyd` and
  `chronyc`, `src/kernel/sunxi/build-chrony.sh`);
- the modules of the display, the Wi-Fi sticks and the USB Ethernet adapters with their `modules.dep`, from
  `src/kernel/sunxi/out/base/modules.tar.gz`, and the sticks' firmware (`src/kernel/sunxi/firmware/`).

`rcS` mounts the meter's partitions, resets the display path, loads the display modules and starts `opendm858 --live`;
once the network is configured it starts `chronyd`, which sets the clock from NTP and keeps the RTC with it
([components/RTC.md](components/RTC.md)).

## 5b. The boot image and the update

```sh
python3 src/kernel/sunxi/mkbootimg.py   # out/base/zImage + initramfs.cpio.zst + the DTB -> out/opendm858-boot.img
python3 src/kernel/sunxi/build-gel.py   # the image + uboot/out/u-boot-sunxi-with-spl.bin -> out/OpenDM858Update.GEL
```

`mkbootimg.py` appends the DTB to the zImage after writing the initramfs's exact range into it, and checks that
every part fits (`src/kernel/sunxi/test_mkbootimg.py`); `build-gel.py` packs the loader with it.

## 6. Boot over FEL (nothing is installed)

```sh
# enter FEL mode (USB connected, then over the network):
adb shell reboot efex                         # the USB shows 1f3a:efe8

src/kernel/sunxi/fel-boot.sh                      # SPL (DRAM init) -> kernel + DTB + initramfs -> U-Boot
```

Busybox init starts `opendm858`, which draws the meter on the panel; the boot console goes to UART0 and (once the DRM
driver is up) to the panel (`console=tty0`). The boot slots and the loader stay as they are: a power cycle boots what
the eMMC holds. The running system keeps its settings in the data partition; an image made by
`src/kernel/sunxi/test-image.sh` writes nothing at all.

Full step-by-step guide (stock Android via ADB, FEL, UART capture, troubleshooting, safety):
[dm858-fel-from-stock.md](dm858-fel-from-stock.md). The board, as the kernel sees it:
[dm858-kernel.md](dm858-kernel.md).

## Reproducibility

The kernel build is reproducible (fixed `SOURCE_DATE_EPOCH` and `KBUILD_BUILD_TIMESTAMP`, see
`src/kernel/sunxi/build.sh`), and both the kernel and U-Boot build entirely inside the pinned Docker images. The
resolved kernel config is not checked in; `src/kernel/sunxi/config.fragment` is the authoritative delta.

## Version and releases

The version lives in one place: `src/app/meter/Cargo.toml`. The meter's About settings show it as *Firmware*, with the
build after it - the short commit id the binary was built from (`git rev-parse --short HEAD`, with `-dirty` when the
tree was not clean; `unknown` outside a git checkout). A screenshot of About therefore names the exact build.

A release is that version as a GitHub release, a stable version and an early one made the same way:

1. on `develop` set the version in `src/app/meter/Cargo.toml`, write the notes in `docs/ReleasePreview.md` - its first
   line is `# OpenDM858 <version>`, the rest is the release's text - and commit,
2. run the tests on `develop` (*Actions > CI > Run workflow*, `.github/workflows/ci.yml`): they never start by
   themselves, not for a push, a pull request, a merge or a tag, so this is the release's test,
3. merge `develop` into `main`,
4. tag that commit of `main` `v<version>` - `v0.0.3` for version 0.0.3 - and push the tag.

For the tag the *Release* workflow (`.github/workflows/release.yml`) builds every file of the release from the tagged
commit with `src/kernel/sunxi/release.sh` - the boot image, the update (GEL), the loader, the eMMC install and the stock
restore - and publishes it: the app, the kernel and the loader side by side, then a job that packs them. It refuses
a tag that is no version or is not on `main`, one that is not the version in `src/app/meter/Cargo.toml`, notes whose
title is not that version, and an image whose app is not the tagged commit's, so the release, About and *What's new*
cannot drift apart. A release made by hand for the tag keeps its text and gets the workflow's files. Run by hand on a
branch (*Actions > Release > Run workflow*), it builds the same files as a download of the run and publishes nothing;
`src/kernel/sunxi/release.sh` builds them here, from a clean checkout, into `src/kernel/sunxi/out/release/`.

The version on a device is what About says it is: a binary built from any other commit still names its own commit
as its build.

The meters find releases by themselves (`src/app/meter/src/ota.rs`, the Updates settings), so a release follows these
rules:

- **The tag**: `v1.2.3` is a stable version, `v1.2.3-early` an early version of it; where there are several, a number
  follows (`v1.2.3-early.2`). `src/app/meter/Cargo.toml` carries the same version (`1.2.3-early.2`), as the workflow
  checks. The early versions come before their stable one. A release with any other tag is never offered.
- **The channels**: a meter on Stable is offered stable versions, one on Early the early ones too - always the newest,
  never an older or equal version. The workflow marks an early version *pre-release* on GitHub, for people reading the
  page; the meter goes by the tag.
- **Going back**: *Updates > Older versions* lists every stable version before the one that runs, and installs the one
  picked as it installs an update. So every stable release stays on GitHub with its files, and a version leaves its
  own files (`/data/opendm858`: the settings, the calibration, the sensors) readable for the stable ones before it:
  a new key or a new kind of line, which they skip, never another meaning for an old one.
- **The update** is the asset `OpenDM858Update.GEL`. A release without it - or without the SHA-256 GitHub lists for
  every asset - is never offered; a download that does not match it is not installed.
- **The notes** (the release's text) are for the people who use the meter, on GitHub and under *What's new* on its
  screen. First what the version brings, in two or three sentences. Then, as far as there is something to say: *Before
  you update* (what to do or to know first), *New*, *Corrected readings* (what read wrong, when and by how much, so that
  earlier measurements can be judged), *Improved*, *Installing*, *Files*. A point starts with its subject in bold, says
  what is different at the meter and ends with its pull request. Names, and changes to nothing but the code, the docs
  or CI, stay out. The meter shows headings, paragraphs and simple lists, nothing else, and GitHub breaks a line where
  the file does: a paragraph or a point is one line.
- Drafts are never offered.
