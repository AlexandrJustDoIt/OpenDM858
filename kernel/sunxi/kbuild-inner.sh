#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# kbuild-inner.sh - the kernel build itself, shared by the Docker build (build.sh: SUNXI=/k
# WORK=/w OUT=/out inside the container) and the native one (build.sh --native, e.g. in WSL).
#
#   SUNXI      kernel/sunxi, read only: the tarball in src/, patches/, dts/, modules/ (with their 6.12 patches)
#   WORK       the work tree: the kernel source and its build - a case-sensitive Linux file
#              system (the kernel has file names that differ only in case)
#   OUT        where the results go (kernel/sunxi/out/base)
#   OUT_OWNER  optional uid:gid that gets the results (Docker writes as root)
set -eu
: "${SUNXI:?}" "${WORK:?}" "${OUT:?}"
mkdir -p "$WORK" "$OUT"
arm-linux-gnueabihf-gcc --version | head -1
ulimit -f 2097152
W=$WORK/work; K=$W/linux-6.12.121; O=$W/kbuild-6.12-dm858
rm -rf "$K" "$O" "$W/modroot" "$W/patched-files"; mkdir -p "$K" "$O"
tar -xJf $SUNXI/src/linux-6.12.121.tar.xz -C "$K" --strip-components=1
: > "$W/patched-files.new"
for p in $SUNXI/patches/*.patch; do
	(cd "$K" && patch -p1 < "$p") > "$W/patch.out" || { cat "$W/patch.out"; echo "$p does not apply" >&2; exit 1; }
	cat "$W/patch.out"
	sed -n "s/^patching file //p" "$W/patch.out" >> "$W/patched-files.new"
done
cp $SUNXI/dts/*.dts "$K/arch/arm/boot/dts/allwinner/"
for d in $SUNXI/dts/*.dts; do
	printf "dtb-\$(CONFIG_ARCH_SUNXI) += %s.dtb\n" "$(basename "$d" .dts)" >> "$K/arch/arm/boot/dts/allwinner/Makefile"
done
CROSS=arm-linux-gnueabihf-; JOBS=$(nproc)
export KCFLAGS="-ffile-prefix-map=$W/=" KAFLAGS="-ffile-prefix-map=$W/="
export KBUILD_BUILD_TIMESTAMP="Fri Oct 30 18:11:06 UTC 2026" KBUILD_BUILD_USER=opendm858 KBUILD_BUILD_HOST=opendm858
export KBUILD_BUILD_VERSION=1 SOURCE_DATE_EPOCH=1793383866 LOCALVERSION=-opendm858
make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS sunxi_defconfig
# the fragment overrides the defconfig lines it repeats, then olddefconfig resolves the dependencies
cat $SUNXI/config.fragment >> "$O/.config"
make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS olddefconfig
make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS -j"$JOBS" zImage modules </dev/null > "$W/make.log" 2>&1 || { tail -n 30 "$W/make.log"; exit 1; }
# the DTB target is relative to arch/arm/boot/dts, and the ARM build keeps one Makefile per vendor directory
make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS allwinner/sun8i-r40-rigol-dm858.dtb </dev/null >> "$W/make.log" 2>&1 || { tail -n 30 "$W/make.log"; exit 1; }
# the files these patches change, for build-fast.sh: it touches them when its patches no longer do
sort -u "$W/patched-files.new" > "$W/patched-files"
# out-of-tree modules (e.g. ord_gpio_ctl, the rtw88/rtw89 WLAN drivers of a newer kernel)
if [ -d $SUNXI/modules ]; then
	for m in $SUNXI/modules/*; do
		[ -d "$m" ] || continue
		name=$(basename "$m")
		rm -rf "$W/mod-$name"; cp -r "$m" "$W/mod-$name"
		# a module may carry a patch of its own (rtw88/rtw89 against the 6.12 mac80211)
		if [ -f "$SUNXI/modules/$name-linux-6.12.patch" ]; then
			patch -p1 -s -d "$W/mod-$name" --no-backup-if-mismatch < "$SUNXI/modules/$name-linux-6.12.patch"
		fi
		make -C "$O" M="$W/mod-$name" ARCH=arm CROSS_COMPILE=$CROSS modules </dev/null >> "$W/make.log" 2>&1 || { tail -n 40 "$W/make.log"; exit 1; }
		cp "$W/mod-$name"/*.ko "$O/" 2>/dev/null || true
	done
fi
make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS INSTALL_MOD_PATH="$W/modroot" INSTALL_MOD_STRIP=1 modules_install >/dev/null
# the out-of-tree modules install too - modprobe on the meter finds them through modules.dep
for m in "$W"/mod-*; do
	[ -d "$m" ] || continue
	make -C "$O" M="$m" ARCH=arm CROSS_COMPILE=$CROSS INSTALL_MOD_PATH="$W/modroot" INSTALL_MOD_STRIP=1 modules_install >/dev/null
done
R=$(cat "$O/include/config/kernel.release")
# modules_install points build/source at the build tree; those links are meaningless outside the container
rm -f "$W/modroot/lib/modules/$R/build" "$W/modroot/lib/modules/$R/source"
# the zImage and the DTB apart: the FEL boot passes the DTB in r2, and mkbootimg.py appends
# it to the zImage for the installed boots (CONFIG_ARM_APPENDED_DTB: the boota of the stock loader
# passes only a BSP tree of its own), after writing the exact range of the initramfs into its /chosen; the
# System.map tells check-layout.sh where the unpacked kernel ends
cp "$O/arch/arm/boot/zImage" $OUT/zImage
cp "$O/arch/arm/boot/dts/allwinner/sun8i-r40-rigol-dm858.dtb" $OUT
cp "$O/System.map" $OUT
rm -f $OUT/Image
cp "$O/.config" $OUT/config
printf "%s\n" "$R" > $OUT/kernel.release
tar -C "$W/modroot" -czf $OUT/modules.tar.gz .
# initramfs.sh expects the built modules in this flat directory
rm -rf $OUT/modules && mkdir -p $OUT/modules
find "$O" -name "*.ko" -exec cp {} $OUT/modules/ \; 2>/dev/null || true
find "$W" -path "$W/mod-*/*.ko" -exec cp {} $OUT/modules/ \; 2>/dev/null || true
(cd $OUT && sha256sum zImage *.dtb > SHA256SUMS)
if [ -n "${OUT_OWNER:-}" ]; then chown -R "$OUT_OWNER" "$OUT"; fi
ls -la $OUT
