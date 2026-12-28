#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
# build-chrony.sh - build chrony for the meter (ARMv7, static): chronyd, which keeps the clock on NTP time
# and the RTC with it, and chronyc, which the app asks how the clock stands (docs/components/RTC.md).
#
# chrony rather than busybox ntpd: it learns the clock's rate and keeps it (the drift file), steps a clock
# that boots far off once and then slews, copes with a network that comes and goes, and says how it stands
# (chronyc tracking). Cross-built in the kernel container like wpa_supplicant and packed into the
# initramfs with the rest of files/. No NTS (it needs gnutls), no libcap (it runs as root under init),
# no line editing (the app runs chronyc for one answer at a time).
#
#   src/initramfs/build-chrony.sh     download if needed, build -> files/usr/sbin/chronyd, files/usr/bin/chronyc
#
# Source: chrony 4.9, checked by the sum below (its PGP signature checked against Miroslav Lichvar's key
# 8F37 5C7E 8D0E E125 A3D3 BD51 537E 2B76 F768 0DAC when the sum was taken).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
downloads="$here/downloads"
. "$here/../docker.sh"
image=$(opendm858_kbuild_image) || exit 1
mkdir -p "$downloads"
file=chrony-4.9.tar.gz
sum=4924c6f530105bcd5b9e9e33c48a2ae1bfd889222c8480bc41601110efc864d0
if [ ! -f "$downloads/$file" ]; then
	curl -fL --retry 3 -o "$downloads/$file.part" "https://chrony-project.org/releases/$file"
	mv "$downloads/$file.part" "$downloads/$file"
fi
sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
echo "$sum  $downloads/$file" | sha256 -c - >/dev/null || { echo "$file: wrong checksum" >&2; rm -f "$downloads/$file"; exit 1; }
docker volume create opendm858-kbuild-sunxi >/dev/null
docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v opendm858-kbuild-sunxi:/w -v "$downloads:/k:ro" -v "$here/files/usr:/out" "$image" sh -euc '
	arm-linux-gnueabihf-gcc --version | head -1
	W=/w/chrony; rm -rf "$W"; mkdir -p "$W"; cd "$W"
	tar -xzf /k/chrony-4.9.tar.gz
	cd chrony-4.9
	# a static glibc build still resolves names: glibc keeps its dns and files lookups inside libc
	CC=arm-linux-gnueabihf-gcc CFLAGS="-O2" LDFLAGS="-static" ./configure \
		--host-system=Linux --host-release=6.12 --host-machine=armv7l \
		--prefix=/usr --sysconfdir=/etc --chronyrundir=/run/chrony --chronyvardir=/var/lib/chrony \
		--with-pidfile=/run/chrony/chronyd.pid --with-rtcdevice=/dev/rtc0 \
		--disable-readline --without-editline --without-nettle --without-gnutls --without-nss \
		--without-tomcrypt --disable-nts --without-libcap --disable-privdrop --without-seccomp >/dev/null
	make -j"$(nproc)" chronyd chronyc >/dev/null
	for b in sbin/chronyd bin/chronyc; do
		cp "${b#*/}" "/out/$b"
		arm-linux-gnueabihf-strip "/out/$b"
		chown "$OUT_OWNER" "/out/$b"
	done
'
ls -l "$here/files/usr/sbin/chronyd" "$here/files/usr/bin/chronyc"
