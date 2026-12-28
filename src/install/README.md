# The boot image, the update and the installs

What a meter gets installed, and the tests that keep an install from leaving a meter dark. How a meter boots, what each
install writes and the ways back are in [docs/dm858-boot.md](../../docs/dm858-boot.md), a release step by step in
[docs/dm858-build.md](../../docs/dm858-build.md#version-and-releases).

| File | What |
|---|---|
| `layout.env` | where each part goes in RAM: U-Boot's standard sunxi addresses |
| `check-layout.sh` | holds the DTS, the loaders and the tools to `layout.env`, and after a kernel build the kernel's end below the zImage |
| `draw-layout.py` | draws the layout picture in `docs/dm858-boot.md` from `layout.env`; `--check` (run by `check-layout.sh`) fails when the committed one is stale |
| `draw-sectors.py` | draws the pictures of the eMMC's sectors in `docs/dm858-boot.md` and `docs/dm858-storage.md`: what lies where and whose it is, what each install writes in which order, and what the meter starts if the power goes; `--check` as above |
| `mkbootimg.py` | the boot image, `out/opendm858-boot.img`: the zImage with the DTB appended, which names the exact range of the initramfs; `test_mkbootimg.py` |
| `build-gel.py` | the update for the stock's own updater, `out/OpenDM858Update.GEL`: the boot image, the loader and `emmc-install.sh`, which `do_extract.sh` runs, and the MD5 sums it checks first |
| `emmc-install.sh` | the install, over ssh or from the update file, the backups and the choice of what boots |
| `test-boot-choice.sh` | runs both installs on files standing in for the eMMC |
| `fuzz-installs.py` | cuts the power, fails the write or lets it lie, at every write of every install, update and boot choice on fake meters, the app's own code included, and checks what the meter would boot (CI: `--quick`) |
| `release.sh` | every file of a GitHub release from a clean checkout, into `out/release/`; it checks that the image's app is this commit's. `app`, `kernel`, `loader` or `files` after it does that part alone, as the release workflow does for a `v*` tag: the first three side by side, then `files` packs them |
