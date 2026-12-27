#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
# release.sh: every file of a GitHub release, built from this checkout.
#
#   src/kernel/sunxi/release.sh          -> src/kernel/sunxi/out/release/: the boot image, the update (GEL), the
#                                           loader, the eMMC install and the stock restore - the files a release carries
#   src/kernel/sunxi/release.sh PART..   parts of it: app, kernel and loader, of which none needs another, and files,
#                                           which packs those three
#
# CI builds the three side by side for a v* tag, packs them and publishes the files (.github/workflows/release.yml,
# docs/dm858-build.md); here it builds the same files. It takes a clean tree only: the app names the commit it was built
# from (About, "build <id>"), and an app built with changes on top names no commit. Every input is the tree's or pinned:
# the Rust release (rust-toolchain.toml) and the crates (Cargo.lock), the kernel and U-Boot tarballs (base.sha256,
# uboot/uboot.sha256) built in the pinned Docker images, busybox (src/busybox-armv7l, README.md).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out="$here/out/release"

git -C "$root" diff --quiet HEAD || {
	echo "release.sh: the tree has changes; a release is built from a clean checkout" >&2
	echo "  (the initramfs packed again counts: git checkout src/kernel/sunxi/initramfs.cpio.zst)" >&2
	exit 1
}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/src/app/meter/Cargo.toml" | head -1)
about="OpenDM858 $version, build $(git -C "$root" rev-parse --short HEAD)"
echo "release.sh: $about"

# the initramfs, the boot image and the GEL out of the three parts, then every file of the release in one place
files() {
	# packed here: build.sh only warns when packing fails, and here a failure stops the release
	"$here/initramfs.sh"
	python3 "$here/mkbootimg.py"
	python3 "$here/build-gel.py"

	# the app the image carries is this commit's, built from a clean tree
	n=$(zstd -dc "$here/initramfs.cpio.zst" | grep -a -c -F "$about" || true)
	dirty=$(zstd -dc "$here/initramfs.cpio.zst" | grep -a -c -F "$about-dirty" || true)
	if [ "$n" -eq 0 ] || [ "$dirty" -ne 0 ]; then
		echo "release.sh: the image's app is not \"$about\"" >&2
		exit 1
	fi

	rm -rf "$out"
	mkdir -p "$out"
	kit=$root/utilities/restore-stock
	cp "$here/out/opendm858-boot.img" "$here/out/OpenDM858Update.GEL" "$here/uboot/out/u-boot-sunxi-with-spl.bin" \
		"$here/emmc-install.sh" "$kit/dm858-stock-loader.img" "$kit/restore-stock.sh" "$kit/restore-stock.bat" "$out/"
	echo "release.sh: $out ($about)"
	(cd "$out" && sha256sum -- *)
}

# the app first: the kernel build packs the initramfs at its end, with whatever app it finds
for part in ${*:-app kernel loader files}; do
	case $part in
	app) (cd "$root/src/app/meter" && cargo build --release --locked --target armv7-unknown-linux-musleabihf) ;;
	kernel) "$here/build.sh" ;;
	loader) "$here/uboot/build.sh" ;;
	files) files ;;
	*) echo "release.sh: no part \"$part\": app, kernel, loader, files" >&2; exit 2 ;;
	esac
done
