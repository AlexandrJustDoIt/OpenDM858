#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# setup-wsl.sh - the packages the firmware build needs in WSL (Ubuntu), without Docker: the ARM
# cross compiler and the kernel build tools. Runs as root; build-firmware.bat (local Windows helper) calls it with
# `wsl -u root`, which needs no password. Installs only what is missing; a second run does nothing.
set -eu
pkgs="make gcc bc flex bison libssl-dev libelf-dev cpio xz-utils kmod python3 lz4 zstd
      device-tree-compiler patch curl ca-certificates gcc-arm-linux-gnueabihf libc6-dev-armhf-cross"
missing=""
for p in $pkgs; do
	dpkg -s "$p" >/dev/null 2>&1 || missing="$missing $p"
done
if [ -z "$missing" ]; then
	echo "WSL build tools: all installed"
	exit 0
fi
echo "WSL build tools: installing$missing"
apt-get update -qq
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $missing
echo "WSL build tools: done"
