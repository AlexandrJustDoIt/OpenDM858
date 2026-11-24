#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# docker.sh - the build images of the DM858 kernel, U-Boot and the FEL tool; sourced by build.sh, build-fast.sh,
# fel-boot.sh and uboot/build.sh.
# The idea and the pattern are tools/lib/docker.sh of OOS: an image is tagged by the hash of its Dockerfile, so an
# edit of the Dockerfile builds it again and no stale image is reused. The base image is named once, pinned by its
# digest (the index for all platforms, so the same name serves an x86-64 and an arm64 host). To bump the base:
# `docker buildx imagetools inspect ubuntu:26.04` prints the Digest the tag points to now.
#
#   oos_kbuild_image    the armhf cross compiler and the kernel build tools
#   oos_uboot_image     the U-Boot host tools on top of oos_kbuild_image
#   oos_fel_image       the sunxi-fel build deps (libusb, libfdt) on top of oos_kbuild_image

OOS_UBUNTU=ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db

oos_hash() { { sha256sum 2>/dev/null || shasum -a 256; } | cut -c1-12; }

oos_kbuild_df=$(cat <<EOF
FROM $OOS_UBUNTU
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \\
      make gcc g++ bc flex bison libssl-dev libelf-dev cpio xz-utils kmod python3 file ca-certificates \\
      device-tree-compiler u-boot-tools patch curl \\
      gcc-arm-linux-gnueabihf libc6-dev-armhf-cross \\
    && rm -rf /var/lib/apt/lists/*
EOF
)

oos_kbuild_image() {
	oos_tag="oos-kbuild:sunxi-armhf-$(printf '%s\n' "$oos_kbuild_df" | oos_hash)"
	if ! docker image inspect "$oos_tag" >/dev/null 2>&1; then
		printf '%s\n' "$oos_kbuild_df" | docker build -t "$oos_tag" - >&2 || return 1
	fi
	echo "$oos_tag"
}

oos_uboot_image() {
	oos_base=$(oos_kbuild_image) || return 1
	oos_df=$(cat <<EOF
FROM $oos_base
RUN apt-get update -y && apt-get install -y --no-install-recommends \\
    swig python3-setuptools python3-pyelftools python3-dev libgnutls28-dev libssl-dev \\
    && rm -rf /var/lib/apt/lists/*
EOF
)
	oos_tag="oos-uboot:r40-armhf-$(printf '%s\n' "$oos_df" | oos_hash)"
	if ! docker image inspect "$oos_tag" >/dev/null 2>&1; then
		printf '%s\n' "$oos_df" | docker build -t "$oos_tag" - >&2 || return 1
	fi
	echo "$oos_tag"
}

oos_fel_image() {
	oos_base=$(oos_kbuild_image) || return 1
	oos_df=$(cat <<EOF
FROM $oos_base
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \\
    git libusb-1.0-0-dev libfdt-dev zlib1g-dev pkg-config \\
    && rm -rf /var/lib/apt/lists/*
EOF
)
	oos_tag="oos-fel:r40-armhf-$(printf '%s\n' "$oos_df" | oos_hash)"
	if ! docker image inspect "$oos_tag" >/dev/null 2>&1; then
		printf '%s\n' "$oos_df" | docker build -t "$oos_tag" - >&2 || return 1
	fi
	echo "$oos_tag"
}
