#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# setup-host.sh - install everything needed to build and FEL-boot OpenDM858.
#
#   sudo src/setup-host.sh
#
# Run once on a fresh Debian or Ubuntu host. Idempotent: safe to re-run. Nothing is
# written to the DM858; this only prepares the PC.

set -eu

here=$(cd "$(dirname "$0")" && pwd)
user=${SUDO_USER:-$(id -un)}

if [ "$(id -u)" -ne 0 ]; then
	echo "run with sudo: sudo $0" >&2
	exit 1
fi

echo "Installing host packages ..." >&2
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
	build-essential gcc g++ make bc flex bison \
	libssl-dev libelf-dev \
	cpio xz-utils zstd file patch curl git python3 python3-pip \
	device-tree-compiler u-boot-tools pkg-config \
	libusb-1.0-0-dev libfdt-dev zlib1g-dev \
	gcc-arm-linux-gnueabihf libc6-dev-armhf-cross

# Package names differ between Ubuntu releases.
apt-get install -y -qq --no-install-recommends adb 2>/dev/null || \
	apt-get install -y -qq --no-install-recommends android-tools-adb
apt-get install -y -qq --no-install-recommends docker.io 2>/dev/null || true
# Debian 13 and later ship the docker command in its own package, which docker.io only recommends.
apt-get install -y -qq --no-install-recommends docker-cli 2>/dev/null || true

# Serial console (CH340 on /dev/ttyUSB0), FEL USB and Docker without sudo.
usermod -aG dialout,docker "$user" 2>/dev/null || true
cat > /etc/udev/rules.d/99-opendm858-fel.rules <<'EOF'
SUBSYSTEM=="usb", ATTR{idVendor}=="1f3a", ATTR{idProduct}=="efe8", MODE="0666"
SUBSYSTEM=="tty", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="7523", MODE="0666"
EOF
udevadm control --reload-rules >/dev/null 2>&1 || true
udevadm trigger >/dev/null 2>&1 || true
# Immediate access for any already-running session; a re-login is still needed
# for the group change to be inherited by new processes.
[ ! -e /dev/ttyUSB0 ] || chmod 666 /dev/ttyUSB0
chmod 666 /var/run/docker.sock 2>/dev/null || true
service docker start >/dev/null 2>&1 || systemctl enable --now docker >/dev/null 2>&1 || true

echo "Building sunxi-fel natively ..." >&2
fel_dir="$here/fel/out/sunxi-fel"
src="$here/fel/downloads/sunxi-tools"
if [ ! -x "$fel_dir/sunxi-fel" ]; then
	rm -rf "$src"
	git clone --depth 1 https://github.com/linux-sunxi/sunxi-tools.git "$src"
	make -C "$src" sunxi-fel
	mkdir -p "$fel_dir"
	cp "$src/sunxi-fel" "$fel_dir/"
	# Same layout src/fel/fel-boot.sh expects from its Docker build.
	for lib in $(ldd "$fel_dir/sunxi-fel" | grep -oE '/[^ ]+\.so[^ ]*' | sort -u); do
		cp "$lib" "$fel_dir/" 2>/dev/null || true
	done
	# made by root here, used by the scripts of the user
	chown -R "$user:" "$here/fel/out" "$here/fel/downloads"
fi

echo "Installing Rust and the ARMv7 musl target ..." >&2
if ! su - "$user" -c 'command -v cargo >/dev/null 2>&1'; then
	su - "$user" -c 'curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal'
fi
su - "$user" -c 'rustup target add armv7-unknown-linux-musleabihf' || true

echo "Done. Re-login once so the dialout/docker groups take effect." >&2
echo "Check: ls -l /dev/ttyUSB0; adb devices; $fel_dir/sunxi-fel version" >&2
