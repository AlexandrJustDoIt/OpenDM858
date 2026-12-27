#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build-fast.sh - incremental rebuild of the DM858 kernel for the debug loop.
#
# Unlike build.sh (full: extract + defconfig + zImage + modules), this reuses the
# volume's build tree: it unpacks the source again (the files keep their dates),
# applies the patches and runs an incremental make of the zImage, the DTB and the
# modules, then packs the initramfs again (initramfs.sh).
# Run build.sh once first so the volume has the full tree + .config.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/src"
out="$here/out/base"

# the image is tagged by the hash of its Dockerfile (docker.sh); it is built when missing
. "$here/docker.sh"
image=$(opendm858_kbuild_image) || exit 1
mkdir -p "$out"

docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" sh -euc '
	W=/w/work; K=$W/linux-6.12.121; O=$W/kbuild-6.12-dm858
	[ -d "$K" ] || { echo "no source in volume, run build.sh first" >&2; exit 1; }
	[ -f "$O/.config" ] || { echo "no .config in volume, run build.sh first" >&2; exit 1; }
	[ -f "$W/patched-files" ] || { echo "no record of the files the patches change, run build.sh first" >&2; exit 1; }

	# The source fresh from the tarball, then every patch: unpacked files keep their dates, so make
	# rebuilds only what the patches and the DTS touch. A file that the patches of an earlier build changed
	# and these do not is back to the text and date of the tarball, older than its object: make would keep the
	# object, so the file is touched. patch itself names the files it changes (patched-files).
	rm -rf "$K" && mkdir -p "$K"
	tar -xJf /k/src/linux-6.12.121.tar.xz -C "$K" --strip-components=1
	: > "$W/patched-files.new"
	for p in /k/patches/*.patch; do
		(cd "$K" && patch -p1 < "$p") > "$W/patch.out" || { echo "$p does not apply" >&2; exit 1; }
		sed -n "s/^patching file //p" "$W/patch.out" >> "$W/patched-files.new"
	done
	# until this build succeeds, a file either set of patches changed may hold an object of the other
	sort -u "$W/patched-files" "$W/patched-files.new" > "$W/patched-files.all"
	mv "$W/patched-files.all" "$W/patched-files"
	(cd "$K" && while read -r f; do [ ! -e "$f" ] || touch "$f"; done < "$W/patched-files")
	cp /k/dts/*.dts "$K/arch/arm/boot/dts/allwinner/"
	grep -q "sun8i-r40-rigol-dm858" "$K/arch/arm/boot/dts/allwinner/Makefile" || \
		for d in /k/dts/*.dts; do printf "dtb-\$(CONFIG_ARCH_SUNXI) += %s.dtb\n" "$(basename "$d" .dts)" >> "$K/arch/arm/boot/dts/allwinner/Makefile"; done

	CROSS=arm-linux-gnueabihf-; JOBS=$(nproc)

	# merge the config fragment so option changes apply to incremental builds too
	cat /k/config.fragment >> "$O/.config"
	# resolve the dependencies
	grep -q "CONFIG_POWER_RESET=y" "$O/.config" || echo "CONFIG_POWER_RESET=y" >> "$O/.config"
	grep -q "CONFIG_POWER_RESET_SUNXI_FEL=y" "$O/.config" || echo "CONFIG_POWER_RESET_SUNXI_FEL=y" >> "$O/.config"
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS olddefconfig >/dev/null 2>&1
	grep -q "CONFIG_POWER_RESET=y" "$O/.config" || echo "CONFIG_POWER_RESET=y" >> "$O/.config"
	grep -q "CONFIG_POWER_RESET_SUNXI_FEL=y" "$O/.config" || echo "CONFIG_POWER_RESET_SUNXI_FEL=y" >> "$O/.config"
	export KCFLAGS="-ffile-prefix-map=$W/=" KAFLAGS="-ffile-prefix-map=$W/="
	export KBUILD_BUILD_TIMESTAMP="Fri Oct 30 18:11:06 UTC 2026" KBUILD_BUILD_USER=opendm858 KBUILD_BUILD_HOST=opendm858
	export KBUILD_BUILD_VERSION=1 SOURCE_DATE_EPOCH=1793383866 LOCALVERSION=-opendm858
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS -j"$JOBS" zImage modules > "$W/make-fast.log" 2>&1 || { tail -n 40 "$W/make-fast.log"; exit 1; }
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS allwinner/sun8i-r40-rigol-dm858.dtb >> "$W/make-fast.log" 2>&1 || { tail -n 30 "$W/make-fast.log"; exit 1; }
	sort -u "$W/patched-files.new" > "$W/patched-files"
	cp "$O/arch/arm/boot/zImage" /out/zImage
	cp "$O/arch/arm/boot/dts/allwinner/sun8i-r40-rigol-dm858.dtb" /out
	cp "$O/System.map" /out
	rm -f /out/Image
	# the modules as build.sh leaves them: the installed tree with its modules.dep (initramfs.sh packs the
	# display modules from it) and the flat directory
	rm -rf "$W/modroot"
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS INSTALL_MOD_PATH="$W/modroot" INSTALL_MOD_STRIP=1 modules_install >/dev/null
	# the out-of-tree modules build.sh made (the rtw88/rtw89 WLAN drivers, ord_gpio_ctl): built again against this
	# tree and installed with the rest, as build.sh does, so modules.tar.gz holds them (initramfs.sh packs them)
	for m in "$W"/mod-*; do
		[ -d "$m" ] || continue
		make -C "$O" M="$m" ARCH=arm CROSS_COMPILE=$CROSS modules >> "$W/make-fast.log" 2>&1 || { tail -n 40 "$W/make-fast.log"; exit 1; }
		make -C "$O" M="$m" ARCH=arm CROSS_COMPILE=$CROSS INSTALL_MOD_PATH="$W/modroot" INSTALL_MOD_STRIP=1 modules_install >/dev/null
	done
	R=$(cat "$O/include/config/kernel.release")
	rm -f "$W/modroot/lib/modules/$R/build" "$W/modroot/lib/modules/$R/source"
	tar -C "$W/modroot" -czf /out/modules.tar.gz .
	rm -rf /out/modules && mkdir -p /out/modules
	find "$O" -name "*.ko" -exec cp {} /out/modules/ \; 2>/dev/null || true
	find "$W" -path "$W/mod-*/*.ko" -exec cp {} /out/modules/ \; 2>/dev/null || true
	chown -R "$OUT_OWNER" /out
'
echo "fast build done"
ls -l "$out/zImage" "$out/sun8i-r40-rigol-dm858.dtb"
# the unpacked kernel must end below the zImage it unpacks from (layout.env)
"$here/check-layout.sh"

# The FEL boot loads the initramfs, and the initramfs packs the display modules.  Rebuild
# it here so the freshly built modules are what actually boots: a stale initramfs
# silently runs the previous driver (that is how a panel-driver change can look
# like it had no effect at all).  initramfs.sh needs the meter binary and the
# host ARM toolchain, so a failure here is only a warning.
if [ -x "$here/initramfs.sh" ]; then
	"$here/initramfs.sh" || echo "warning: initramfs rebuild failed; run src/kernel/sunxi/initramfs.sh" >&2
fi
