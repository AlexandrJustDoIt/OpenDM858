#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh - build the DM858 kernel: mainline Linux 6.12 for Allwinner R40 (ARMv7), our board DTS, the OOS config.
#
# The DHO kernel in ../build-base.sh is Rockchip's BSP for the RK3399 and does not apply here. This build uses the
# kernel.org 6.12.121 source with our small patch series (patches/), no vendor tree. Results in sunxi/out/base/.
#
#   kernel/sunxi/build.sh            download if needed, build (about 5-15 minutes on an x86-64 host)
#   kernel/sunxi/build.sh shell      open a shell in the build container
#   kernel/sunxi/build.sh image      only make sure the container image is there and print its name
#   kernel/sunxi/build.sh --native   no Docker: the host's arm-linux-gnueabihf-gcc (WSL: setup-wsl.sh)
#
# Docker is used for the same reason as in ../build-base.sh: one repeatable compiler, and no need to install an ARM
# cross toolchain on the host. The container is x86-64 or arm64; either way it carries Ubuntu's arm-linux-gnueabihf
# cross compiler.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/src"
tarball="$src/linux-6.12.121.tar.xz"
out="$here/out/base"

# the image is tagged by the hash of its Dockerfile and the base image is pinned by its digest (docker.sh)
native=no
[ "${1:-}" = --native ] && native=yes
if [ "$native" = no ]; then
	. "$here/docker.sh"
	image=$(opendm858_kbuild_image) || exit 1
	opendm858_prune "$image"
fi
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

mkdir -p "$out"
if [ "$native" = yes ]; then
	# no Docker: the host's own cross compiler (WSL: kernel/sunxi/setup-wsl.sh installs it)
	SUNXI="$here" WORK="${OPENDM858_KBUILD_DIR:-$HOME/.cache/opendm858-kbuild}" OUT="$out" sh "$here/kbuild-inner.sh"
	"$here/check-layout.sh"
	"$here/initramfs.sh"
	exit 0
fi
docker volume create opendm858-kbuild-sunxi >/dev/null
if [ "${1:-}" = shell ]; then
	exec docker run --rm -it -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" bash
fi
# the results belong to whoever runs the build (on Linux, Docker writes as root)
docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -e SUNXI=/k -e WORK=/w -e OUT=/out \
	-v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" sh /k/kbuild-inner.sh

# the unpacked kernel must end below the zImage it unpacks from (layout.env)
"$here/check-layout.sh"

# The FEL boot takes the display modules from the initramfs, so pack the freshly built
# modules right away; otherwise the next boot silently runs the previous driver.
if [ -x "$here/initramfs.sh" ]; then
	"$here/initramfs.sh" || echo "warning: initramfs rebuild failed; run kernel/sunxi/initramfs.sh" >&2
fi
