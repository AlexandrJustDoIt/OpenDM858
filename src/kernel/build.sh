#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: build the DM858 kernel: Linux from kernel.org (linux.sha256 names the version) for the Allwinner R40 (ARMv7),
# with our patches (patches/), settings (dm858_defconfig) and device tree (dts/), and the modules of modules/. No vendor
# tree. Results in out/. At its end it packs the initramfs again (src/initramfs/build.sh), which holds the kernel's
# modules.
#
#   src/kernel/build.sh            download the source if needed, build all of it
#   src/kernel/build.sh fast       build again only what changed since the last build
#   src/kernel/build.sh shell      open a shell in the build container
#   src/kernel/build.sh image      only make sure the container image is there and print its name
#
# Docker is used for one repeatable compiler, and so that nobody needs to install an ARM
# cross toolchain on the host. The container is x86-64 or arm64; either way it carries Ubuntu's arm-linux-gnueabihf
# cross compiler.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out="$here/out"
version=$(sed 's/.* linux-\(.*\)\.tar\.xz$/\1/' "$here/linux.sha256")
tarball="$here/downloads/linux-$version.tar.xz"

mode=${1:-full}
case $mode in
full | fast | shell | image) ;;
*) echo "build.sh: \"$mode\"? fast, shell, image or nothing" >&2; exit 2 ;;
esac

# the image is tagged by the hash of its Dockerfile and the base image is pinned by its digest (src/docker.sh)
. "$here/../docker.sh"
image=$(opendm858_kbuild_image) || exit 1
if [ "$mode" = image ]; then
	echo "$image"
	exit 0
fi

if [ ! -f "$tarball" ]; then
	echo "downloading $tarball" >&2
	mkdir -p "$here/downloads"
	curl -fL --retry 3 -o "$tarball.part" "https://cdn.kernel.org/pub/linux/kernel/v${version%%.*}.x/linux-$version.tar.xz"
	mv "$tarball.part" "$tarball"
fi
sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
(cd "$here/downloads" && sha256 -c ../linux.sha256 >/dev/null) || { echo "$tarball: wrong checksum" >&2; rm -f "$tarball"; exit 1; }

docker volume create opendm858-kbuild-sunxi >/dev/null
mkdir -p "$out"
if [ "$mode" = shell ]; then
	exec docker run --rm -it -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" bash
fi
# the results belong to whoever runs the build (on Linux, Docker writes as root)
docker run --rm -e VERSION="$version" -e MODE="$mode" -e OUT_OWNER="$(id -u):$(id -g)" \
	-v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" sh -euc '
	arm-linux-gnueabihf-gcc --version | head -1
	ulimit -f 2097152
	W=/w/work; K=$W/linux-$VERSION; O=$W/kbuild-$VERSION
	export KCFLAGS="-ffile-prefix-map=$W/=" KAFLAGS="-ffile-prefix-map=$W/="
	export KBUILD_BUILD_TIMESTAMP="Fri Oct 30 18:11:06 UTC 2026" KBUILD_BUILD_USER=opendm858 KBUILD_BUILD_HOST=opendm858
	export KBUILD_BUILD_VERSION=1 SOURCE_DATE_EPOCH=1793383866 LOCALVERSION=-opendm858
	kmake() {
		make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- INSTALL_MOD_PATH="$W/modroot" \
			INSTALL_MOD_STRIP=1 "$@" </dev/null >> "$W/make.log" 2>&1 || { tail -n 40 "$W/make.log"; exit 1; }
	}

	# a fast build is the same build on the objects of the last one
	[ "$MODE" = fast ] || rm -rf "$W"
	mkdir -p "$O"
	: > "$W/make.log"

	# The source fresh from the tarball, then every patch: unpacked files keep their dates, so make
	# rebuilds only what the patches and the device tree touch. A file that the patches of the build before changed
	# and these do not is back to the text and date of the tarball, older than its object: make would keep the
	# object, so the file is touched. patch itself names the files it changes (patched-files).
	rm -rf "$K"; mkdir "$K"
	tar -xJf "/k/downloads/linux-$VERSION.tar.xz" -C "$K" --strip-components=1
	touch "$W/patched-files"
	: > "$W/patched-files.new"
	for p in /k/patches/*.patch; do
		(cd "$K" && patch -p1 --fuzz=0 < "$p") > "$W/patch.out" || { cat "$W/patch.out"; echo "$p does not apply" >&2; exit 1; }
		sed -n "s/^patching file //p" "$W/patch.out" >> "$W/patched-files.new"
	done
	# until this build succeeds, a file either set of patches changed may hold an object of the other
	sort -u "$W/patched-files" "$W/patched-files.new" > "$W/patched-files.all"
	mv "$W/patched-files.all" "$W/patched-files"
	(cd "$K" && while read -r f; do [ ! -e "$f" ] || touch "$f"; done < "$W/patched-files")
	cp /k/dts/*.dts "$K/arch/arm/boot/dts/allwinner/"

	# the settings: a line without an effect, or one that is missing, stops the build
	cp /k/dm858_defconfig "$K/arch/arm/configs/"
	kmake dm858_defconfig
	kmake savedefconfig
	for f in /k/dm858_defconfig "$O/defconfig"; do
		grep -E "^(# )?CONFIG_" "$f" | sort > "$W/$(basename "$f").lines"
	done
	diff "$W/dm858_defconfig.lines" "$W/defconfig.lines" || {
		echo "dm858_defconfig: the < lines have no effect, the > lines are missing" >&2; exit 1; }

	kmake -j"$(nproc)" zImage modules
	# the DTB target is relative to arch/arm/boot/dts, and the ARM build keeps one folder per vendor
	kmake allwinner/sun8i-r40-rigol-dm858.dtb
	sort -u "$W/patched-files.new" > "$W/patched-files"

	rm -rf "$W/modroot"
	kmake modules_install
	# the modules built beside the kernel (the rtw88 and rtw89 Wi-Fi drivers of a newer one), each with its patch for
	# the 6.12 mac80211, installed with the others
	for m in /k/modules/*/; do
		name=$(basename "$m")
		mkdir -p "$W/mod-$name"
		cp -a "$m." "$W/mod-$name/"
		patch -p1 -s -d "$W/mod-$name" --no-backup-if-mismatch < "/k/modules/$name-linux-6.12.patch"
		kmake -j"$(nproc)" M="$W/mod-$name" modules
		kmake M="$W/mod-$name" modules_install
	done
	# modules_install points build/source at the build tree; those links are meaningless outside the container
	rm -f "$W"/modroot/lib/modules/*/build "$W"/modroot/lib/modules/*/source

	# the zImage and the DTB apart: the FEL boot passes the DTB in r2, and mkbootimg.py appends
	# it to the zImage for the installed boots (CONFIG_ARM_APPENDED_DTB: the boota of the stock loader
	# passes only a BSP tree of its own), after writing the exact range of the initramfs into its /chosen; the
	# System.map tells check-layout.sh where the unpacked kernel ends
	rm -rf /out/*
	cp "$O/arch/arm/boot/zImage" "$O/arch/arm/boot/dts/allwinner/sun8i-r40-rigol-dm858.dtb" "$O/System.map" /out/
	cp "$O/.config" /out/config
	tar -C "$W/modroot" -czf /out/modules.tar.gz .
	chown -R "$OUT_OWNER" /out
	ls -la /out
'

# the unpacked kernel must end below the zImage it unpacks from (src/install/layout.env)
"$here/../install/check-layout.sh"

# The FEL boot takes the display modules from the initramfs, so pack the freshly built modules right away; otherwise
# the next boot silently runs the previous driver. This needs the program and an ARM compiler on this machine, which a
# build of the kernel alone does not: without them it is a warning.
"$here/../initramfs/build.sh" || echo "warning: initramfs rebuild failed; run src/initramfs/build.sh" >&2
