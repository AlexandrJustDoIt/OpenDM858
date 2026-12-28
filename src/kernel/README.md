# DM858 kernel: mainline Linux 6.12 on Allwinner R40

The DM858's SoC is an **Allwinner A40i-H**, a part of the R40 family (`sun8i`, four Cortex-A7). This folder builds the
mainline kernel from kernel.org for it.

| Part | What |
|---|---|
| `linux.sha256` | names the kernel's version, with its checksum; `build.sh` downloads that tarball from kernel.org into `downloads/` and leaves it unchanged |
| `patches/` | what the R40 and this board need on top, in git's own format (`git am` takes them); [docs/dm858-kernel.md](../../docs/dm858-kernel.md) says what each one is for |
| `dm858_defconfig` | the kernel's settings, all of them, in groups with their reasons |
| `dts/sun8i-r40-rigol-dm858.dts` | the board's device tree |
| `modules/` | modules built beside the kernel: Realtek's Wi-Fi drivers of a newer one (`rtw88`, `rtw89`) |
| `panel/` | the panel's gamma measurements, and `gamma.py`, which writes the tables into the device tree ([docs/components/LCD.md](../../docs/components/LCD.md)); `kmsflip.c`, a check of the display's drivers without the program ([docs/dm858-display.md](../../docs/dm858-display.md)) |
| `build.sh` | the build, in a container; `build.sh fast` builds again only what changed |

```sh
src/kernel/build.sh
# src/kernel/out/zImage            the kernel, ARMv7 (mkbootimg.py appends the DTB for the install image)
# src/kernel/out/*.dtb             the board's DTB
# src/kernel/out/System.map        where the unpacked kernel ends: check-layout.sh holds it below the zImage
# src/kernel/out/config            the resolved kernel configuration
# src/kernel/out/modules.tar.gz    the tree of `make modules_install`
```

The first build is `build.sh` (it fills a Docker volume with the kernel's tree); after that `build.sh fast` does. Both
unpack the source again and apply every patch; the fast one keeps the objects of the build before. The unpacked files
keep their dates, so make rebuilds only what the patches touch. A file that the patches of the build before changed and
these do not is touched too, so a dropped patch leaves no object behind. A patch that needs fuzz, or a setting in
`dm858_defconfig` without an effect, stops the build.

Both end with `src/initramfs/build.sh`. That step matters: a FEL boot loads the display modules **from the initramfs**,
so a stale one silently boots the previous driver. `fel-boot.sh` refuses the default initramfs when it is older than the
built modules.

The display runs on mainline DRM; the panel (Jadard JD9365, 1024x600) gets the stock loader's setup sequence from its
driver (`patches/0009-panel-rigol-jd9365.patch`). [docs/dm858-display.md](../../docs/dm858-display.md) has the whole
path, the R40 patches and how to check it on the unit. The board itself - what is wired where, how the stock shows it,
why mainline, and what is still open - is in [docs/dm858-kernel.md](../../docs/dm858-kernel.md).
