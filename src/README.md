# Sources

Everything that runs on the meter, one folder for each part. A part keeps what it downloads in `downloads/` and what it
builds in `out/`; git ignores both.

| Folder | What | Its build |
|---|---|---|
| `app/` | `opendm858`, the meter's program: Rust crates in one Cargo workspace ([docs/dm858.md](../docs/dm858.md)) | `cargo build` in `app/meter`: one static program |
| [`kernel/`](kernel) | Linux 6.12 for the board: patches, settings, the device tree, Wi-Fi drivers | `build.sh`: `zImage`, the DTB, the modules |
| [`uboot/`](uboot) | the loader: U-Boot, with an SPL that starts Linux by itself | `build.sh`: `u-boot-sunxi-with-spl.bin` |
| [`initramfs/`](initramfs) | the system around the program: the start script, busybox, ssh, Wi-Fi, the clock, firmware | `build.sh`: `initramfs.cpio.zst`, the program and the modules in it |
| [`install/`](install) | where each part goes in RAM, the boot image, the update, the installs and their tests | `release.sh`: every file of a release |
| [`fel/`](fel) | starting a meter from RAM over USB, nothing installed; test images; the serial console | |
| `docker.sh`, `setup-host.sh` | the containers that the builds run in; what the PC needs, installed once with `sudo` | |

From the sources to a running meter, in this order:

```sh
sudo src/setup-host.sh     # once
(cd src/app/meter && cargo build --release --target armv7-unknown-linux-musleabihf)
src/uboot/build.sh
src/kernel/build.sh        # at its end it packs the initramfs, with the program in it
src/fel/fel-boot.sh        # starts all of it on a meter in FEL mode; nothing is installed
```

After a change to the program alone, build it again and run `src/initramfs/build.sh`. The guides:
[docs/dm858-build.md](../docs/dm858-build.md) for the builds and the releases,
[docs/dm858-fel-from-stock.md](../docs/dm858-fel-from-stock.md) for a start over FEL step by step, and
[docs/dm858-boot.md](../docs/dm858-boot.md) for how a meter boots and what the installs write.
