#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: mainline U-Boot for the DM858 (Allwinner R40), based on the Bananapi M2 Ultra (same SoC, 2 GiB DDR3).
#   kernel/sunxi/uboot/build.sh        build u-boot-sunxi-with-spl.bin (downloads the source if needed)
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
ver=2026.10
src="$here/src/u-boot-$ver"
image="oos-uboot:r40-armhf"
out="$here/out"

[ -d "$src" ] || {
  mkdir -p "$here/src"
  # Prefer the offline tarball shipped in the tree; fetch only when missing.
  [ -f "$here/src/u-boot-$ver.tar.gz" ] || \
    curl -fsSL -o "$here/src/u-boot-$ver.tar.gz" "https://github.com/u-boot/u-boot/archive/refs/tags/v$ver.tar.gz"
  tar -xzf "$here/src/u-boot-$ver.tar.gz" -C "$here/src"
}
# the container has the cross compiler and the U-Boot host tools (swig, setuptools, pyelftools, gnutls)
docker image inspect "$image" >/dev/null 2>&1 || docker build -t "$image" - >&2 <<'DOCKER'
FROM oos-kbuild:sunxi-armhf
RUN apt-get update -y && apt-get install -y --no-install-recommends \
    swig python3-setuptools python3-pyelftools python3-dev libgnutls28-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
DOCKER
mkdir -p "$out"
docker run --rm -v "$src:/u" -v "$here:/k:ro" -v "$out:/out" -w /u "$image" sh -euc '
  cp /k/rigol_dm858_defconfig configs/
  cp /k/sun8i-r40-rigol-dm858.dts arch/arm/dts/
  make rigol_dm858_defconfig >/dev/null
  make CROSS_COMPILE=arm-linux-gnueabihf- -j"$(nproc)" >/tmp/mk.log 2>&1 || { tail -30 /tmp/mk.log; exit 1; }
  cp u-boot-sunxi-with-spl.bin u-boot.bin /out/
'
ls -l "$out/u-boot-sunxi-with-spl.bin" "$out/u-boot.bin"
