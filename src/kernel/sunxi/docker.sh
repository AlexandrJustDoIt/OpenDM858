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
#   opendm858_kbuild_image    the armhf cross compiler and the kernel build tools
#   opendm858_uboot_image     the U-Boot host tools on top of opendm858_kbuild_image
#   opendm858_fel_image       the sunxi-fel build deps (libusb, libfdt) on top of opendm858_kbuild_image

OPENDM858_UBUNTU=ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db

opendm858_hash() { { sha256sum 2>/dev/null || shasum -a 256; } | cut -c1-12; }

opendm858_kbuild_df=$(cat <<EOF
FROM $OPENDM858_UBUNTU
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \\
      make gcc g++ bc flex bison libssl-dev libelf-dev cpio xz-utils kmod python3 file ca-certificates lz4 \\
      device-tree-compiler u-boot-tools patch curl \\
      gcc-arm-linux-gnueabihf libc6-dev-armhf-cross \\
    && rm -rf /var/lib/apt/lists/*
EOF
)

opendm858_kbuild_image() {
	opendm858_tag="opendm858-kbuild:sunxi-armhf-$(printf '%s\n' "$opendm858_kbuild_df" | opendm858_hash)"
	if ! docker image inspect "$opendm858_tag" >/dev/null 2>&1; then
		printf '%s\n' "$opendm858_kbuild_df" | docker build -t "$opendm858_tag" - >&2 || return 1
	fi
	echo "$opendm858_tag"
}

opendm858_uboot_image() {
	opendm858_base=$(opendm858_kbuild_image) || return 1
	opendm858_df=$(cat <<EOF
FROM $opendm858_base
RUN apt-get update -y && apt-get install -y --no-install-recommends \\
    swig python3-setuptools python3-pyelftools python3-dev libgnutls28-dev libssl-dev \\
    && rm -rf /var/lib/apt/lists/*
EOF
)
	opendm858_tag="opendm858-uboot:r40-armhf-$(printf '%s\n' "$opendm858_df" | opendm858_hash)"
	if ! docker image inspect "$opendm858_tag" >/dev/null 2>&1; then
		printf '%s\n' "$opendm858_df" | docker build -t "$opendm858_tag" - >&2 || return 1
	fi
	echo "$opendm858_tag"
}

opendm858_fel_image() {
	opendm858_base=$(opendm858_kbuild_image) || return 1
	opendm858_df=$(cat <<EOF
FROM $opendm858_base
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \\
    git libusb-1.0-0-dev libfdt-dev zlib1g-dev pkg-config \\
    && rm -rf /var/lib/apt/lists/*
EOF
)
	opendm858_tag="opendm858-fel:r40-armhf-$(printf '%s\n' "$opendm858_df" | opendm858_hash)"
	if ! docker image inspect "$opendm858_tag" >/dev/null 2>&1; then
		printf '%s\n' "$opendm858_df" | docker build -t "$opendm858_tag" - >&2 || return 1
	fi
	echo "$opendm858_tag"
}

# Disk hygiene: every Dockerfile edit changes the hash tag and leaves the previous image
# behind, and the docker build cache is unbounded - together they ate 100 GB during long
# build sessions. Prune our stale hash-tagged images and old build cache; anything used in
# the last two days (i.e. the image a build is about to run) stays.
opendm858_prune() {
	# the images to keep are the arguments (the one this build is about to use) - the
	# until filter is age-based and would otherwise delete the very image in use
	docker images --filter "until=48h" --format '{{.Repository}}:{{.Tag}}' 2>/dev/null | while read -r t; do
		case "$t" in
		opendm858-*) ;;
		*) continue ;;
		esac
		keep=no
		for k in "$@"; do
			[ "$t" = "$k" ] && keep=yes
		done
		if [ "$keep" = no ]; then
			docker rmi -f "$t" >/dev/null 2>&1 || true
		fi
	done
	docker builder prune -f --filter "until=48h" >/dev/null 2>&1 || true
}
