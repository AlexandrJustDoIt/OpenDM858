#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: mainline U-Boot for the DM858 (Allwinner R40), based on the Bananapi M2 Ultra (same SoC, 2 GiB DDR3).
#   src/kernel/sunxi/uboot/build.sh        build u-boot-sunxi-with-spl.bin (downloads the source if needed)
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
ver=2026.10
src="$here/src/u-boot-$ver"
tarball="$here/src/u-boot-$ver.tar.gz"
out="$here/out"

[ -d "$src" ] || {
  mkdir -p "$here/src"
  # The tarball is fetched once and stays in src/, which git ignores; one that is there already is used.
  [ -f "$tarball" ] || \
    curl -fsSL -o "$tarball" "https://github.com/u-boot/u-boot/archive/refs/tags/v$ver.tar.gz"
  # every downloaded source is pinned: uboot.sha256 is checked whether the tarball was there or came from the net
  sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
  (cd "$here/src" && sha256 -c ../uboot.sha256 >/dev/null) || { echo "$tarball: wrong checksum" >&2; rm -f "$tarball"; exit 1; }
  tar -xzf "$tarball" -C "$here/src"
}
# the container has the cross compiler and the U-Boot host tools (swig, setuptools, pyelftools, gnutls); its base is
# the kernel build image, and both are tagged by the hash of their Dockerfile (../docker.sh)
. "$here/../docker.sh"
image=$(opendm858_uboot_image) || exit 1
# the kernel build image is this one's base and must survive the prune too.
# It is asked for here because the variable opendm858_uboot_image sets for it lives only in the $(...) subshell above.
base=$(opendm858_kbuild_image) || exit 1
opendm858_prune "$image" "$base"
mkdir -p "$out"
docker run --rm -e VER="$ver" -v "$src:/u" -v "$here:/k:ro" -v "$out:/out" -w /u "$image" sh -euc '
  stamp=$(cat /k/patches/*.patch 2>/dev/null | sha256sum | cut -c1-12)
  if [ "$(cat .opendm858-patches 2>/dev/null)" != "$stamp" ]; then
    # a tree patched with other patches is unpacked again: the patches apply to the pristine source only
    if [ -e .opendm858-patches ]; then
      find /u -mindepth 1 -delete
      tar -xzf "/k/src/u-boot-$VER.tar.gz" -C /u --strip-components=1
    fi
    for p in /k/patches/*.patch; do
      [ -e "$p" ] || continue
      patch -p1 < "$p" || exit 1
    done
    echo "$stamp" > .opendm858-patches
  fi
  cp /k/rigol_dm858_defconfig configs/
  cp /k/sun8i-r40-rigol-dm858.dts arch/arm/dts/
  # the address check of the falcon SPL: the patch includes it, test-falcon.c runs it on the PC
  cp /k/dm858-falcon.h include/
  ulimit -f 2097152
  make rigol_dm858_defconfig >/dev/null </dev/null
  make CROSS_COMPILE=arm-linux-gnueabihf- -j"$(nproc)" </dev/null >/tmp/mk.log 2>&1 || { tail -30 /tmp/mk.log; exit 1; }
  cp u-boot-sunxi-with-spl.bin u-boot.bin /out/
'
ls -l "$out/u-boot-sunxi-with-spl.bin" "$out/u-boot.bin"
