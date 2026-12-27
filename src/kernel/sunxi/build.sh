#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh - build the DM858 kernel: mainline Linux 6.12 for Allwinner R40 (ARMv7), our board DTS, sunxi_defconfig with
# config.fragment on top.
#
# It uses the kernel.org 6.12.121 source with our small patch series (patches/), no vendor tree. Results in
# src/kernel/sunxi/out/base/. At its end it packs the initramfs again (initramfs.sh), which holds the kernel's modules.
#
#   src/kernel/sunxi/build.sh            download if needed, build (about 5-15 minutes on an x86-64 host)
#   src/kernel/sunxi/build.sh shell      open a shell in the build container
#   src/kernel/sunxi/build.sh image      only make sure the container image is there and print its name
#
# Docker is used for one repeatable compiler, and so that nobody needs to install an ARM
# cross toolchain on the host. The container is x86-64 or arm64; either way it carries Ubuntu's arm-linux-gnueabihf
# cross compiler.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/src"
tarball="$src/linux-6.12.121.tar.xz"
out="$here/out/base"

# the image is tagged by the hash of its Dockerfile and the base image is pinned by its digest (docker.sh)
. "$here/docker.sh"
image=$(opendm858_kbuild_image) || exit 1
opendm858_prune "$image"
if [ "${1:-}" = image ]; then
	echo "$image"
	exit 0
fi

if [ ! -f "$tarball" ]; then
	echo "downloading $tarball" >&2
	mkdir -p "$src"
	curl -fL --retry 3 -o "$tarball.part" https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.12.121.tar.xz
	mv "$tarball.part" "$tarball"
fi
sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
(cd "$src" && sha256 -c ../base.sha256 >/dev/null) || { echo "$tarball: wrong checksum" >&2; rm -f "$tarball"; exit 1; }

docker volume create opendm858-kbuild-sunxi >/dev/null
mkdir -p "$out"
if [ "${1:-}" = shell ]; then
	exec docker run --rm -it -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" bash
fi
# the results belong to whoever runs the build (on Linux, Docker writes as root)
docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" sh -euc '
	arm-linux-gnueabihf-gcc --version | head -1
	ulimit -f 2097152
	W=/w/work; K=$W/linux-6.12.121; O=$W/kbuild-6.12-dm858
	rm -rf "$K" "$O" "$W/modroot" "$W/patched-files"; mkdir -p "$K" "$O"
	tar -xJf /k/src/linux-6.12.121.tar.xz -C "$K" --strip-components=1
	: > "$W/patched-files.new"
	for p in /k/patches/*.patch; do
		(cd "$K" && patch -p1 < "$p") > "$W/patch.out" || { cat "$W/patch.out"; echo "$p does not apply" >&2; exit 1; }
		cat "$W/patch.out"
		sed -n "s/^patching file //p" "$W/patch.out" >> "$W/patched-files.new"
	done
	cp /k/dts/*.dts "$K/arch/arm/boot/dts/allwinner/"
	for d in /k/dts/*.dts; do
		printf "dtb-\$(CONFIG_ARCH_SUNXI) += %s.dtb\n" "$(basename "$d" .dts)" >> "$K/arch/arm/boot/dts/allwinner/Makefile"
	done
	CROSS=arm-linux-gnueabihf-; JOBS=$(nproc)
	export KCFLAGS="-ffile-prefix-map=$W/=" KAFLAGS="-ffile-prefix-map=$W/="
	export KBUILD_BUILD_TIMESTAMP="Fri Oct 30 18:11:06 UTC 2026" KBUILD_BUILD_USER=opendm858 KBUILD_BUILD_HOST=opendm858
	export KBUILD_BUILD_VERSION=1 SOURCE_DATE_EPOCH=1793383866 LOCALVERSION=-opendm858
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS sunxi_defconfig
	# the fragment overrides the defconfig lines it repeats, then olddefconfig resolves the dependencies
	cat /k/config.fragment >> "$O/.config"
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS olddefconfig
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS -j"$JOBS" zImage modules </dev/null > "$W/make.log" 2>&1 || { tail -n 30 "$W/make.log"; exit 1; }
	# the DTB target is relative to arch/arm/boot/dts, and the ARM build keeps one Makefile per vendor directory
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS allwinner/sun8i-r40-rigol-dm858.dtb </dev/null >> "$W/make.log" 2>&1 || { tail -n 30 "$W/make.log"; exit 1; }
	# the files these patches change, for build-fast.sh: it touches them when its patches no longer do
	sort -u "$W/patched-files.new" > "$W/patched-files"
	# out-of-tree modules (e.g. ord_gpio_ctl, the rtw88/rtw89 WLAN drivers of a newer kernel)
	if [ -d /k/modules ]; then
		for m in /k/modules/*; do
			[ -d "$m" ] || continue
			name=$(basename "$m")
			rm -rf "$W/mod-$name"; cp -r "$m" "$W/mod-$name"
			# a module may carry a patch of its own (rtw88/rtw89 against the 6.12 mac80211)
			if [ -f "/k/modules/$name-linux-6.12.patch" ]; then
				patch -p1 -s -d "$W/mod-$name" --no-backup-if-mismatch < "/k/modules/$name-linux-6.12.patch"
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
	cp "$O/arch/arm/boot/zImage" /out/zImage
	cp "$O/arch/arm/boot/dts/allwinner/sun8i-r40-rigol-dm858.dtb" /out
	cp "$O/System.map" /out
	rm -f /out/Image
	cp "$O/.config" /out/config
	printf "%s\n" "$R" > /out/kernel.release
	tar -C "$W/modroot" -czf /out/modules.tar.gz .
	# initramfs.sh expects the built modules in this flat directory
	rm -rf /out/modules && mkdir -p /out/modules
	find "$O" -name "*.ko" -exec cp {} /out/modules/ \; 2>/dev/null || true
	find "$W" -path "$W/mod-*/*.ko" -exec cp {} /out/modules/ \; 2>/dev/null || true
	(cd /out && sha256sum zImage *.dtb > SHA256SUMS)
	chown -R "$OUT_OWNER" /out
	ls -la /out
'

# the unpacked kernel must end below the zImage it unpacks from (layout.env)
"$here/check-layout.sh"

# The FEL boot takes the display modules from the initramfs, so pack the freshly built
# modules right away; otherwise the next boot silently runs the previous driver.
if [ -x "$here/initramfs.sh" ]; then
	"$here/initramfs.sh" || echo "warning: initramfs rebuild failed; run src/kernel/sunxi/initramfs.sh" >&2
fi
