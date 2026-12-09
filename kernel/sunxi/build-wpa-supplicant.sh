#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
# build-wpa-supplicant.sh - build the WiFi userspace tools for the meter's dongle (ARMv7, static):
# wpa_supplicant and iw, the scanner behind the SSID list.
#
# The image needs a supplicant to join a network (Menu -> Network -> WiFi Config) and iw to list the
# networks it sees; dropbear-arm next to this script is the same kind of deal: small userspace tools
# cross-built in the kernel container and packed into the initramfs (initramfs.sh takes them when they
# are here). Built against libnl's static nl80211 (the cfg80211 drivers need it), internal TLS -
# WPA-PSK and open networks, no EAP.
#
#   kernel/sunxi/build-wpa-supplicant.sh     download if needed, build -> kernel/sunxi/{wpa_supplicant-arm,iw-arm}
#
# Sources: libnl 3.11.0, wpa_supplicant 2.11 and iw 5.19, checked by the sums below.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/src"
out="$here/wpa_supplicant-arm"

. "$here/docker.sh"
image=$(opendm858_kbuild_image) || exit 1

# the sources, on the host like the kernel's (one place that runs curl)
fetch() {
	url="$1"; file="$2"; sum="$3"
	if [ ! -f "$src/$file" ]; then
		echo "downloading $file" >&2
		mkdir -p "$src"
		curl -fL --retry 3 -o "$src/$file.part" "$url"
		mv "$src/$file.part" "$src/$file"
	fi
	sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
	echo "$sum  $src/$file" | sha256 -c - >/dev/null || { echo "$file: wrong checksum" >&2; rm -f "$src/$file"; exit 1; }
}
fetch https://github.com/thom311/libnl/releases/download/libnl3_11_0/libnl-3.11.0.tar.gz libnl-3.11.0.tar.gz \
	2a56e1edefa3e68a7c00879496736fdbf62fc94ed3232c0baba127ecfa76874d
fetch https://w1.fi/releases/wpa_supplicant-2.11.tar.gz wpa_supplicant-2.11.tar.gz \
	912ea06f74e30a8e36fbb68064d6cdff218d8d591db0fc5d75dee6c81ac7fc0a
fetch https://kernel.org/pub/software/network/iw/iw-5.19.tar.xz iw-5.19.tar.xz \
	f167bbe947dd53bb9ebc0c1dcef5db6ad73ac1d6084f2c6f9376c5c360cc4d4e

docker volume create opendm858-kbuild-sunxi >/dev/null
docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$here:/out" "$image" sh -euc '
	arm-linux-gnueabihf-gcc --version | head -1
	ulimit -f 2097152
	W=/w/wpa; rm -rf "$W"; mkdir -p "$W"; cd "$W"

	# libnl, static, into /w/nl
	tar -xzf /k/src/libnl-3.11.0.tar.gz
	cd libnl-3.11.0
	./configure --host=arm-linux-gnueabihf --prefix=/w/nl --disable-shared --enable-static --disable-cli >/dev/null
	make -j"$(nproc)" >/dev/null
	make install >/dev/null
	cd ..

	# wpa_supplicant against it: nl80211 (cfg80211 drivers), internal TLS, no dbus/qt/readline
	tar -xzf /k/src/wpa_supplicant-2.11.tar.gz
	cd wpa_supplicant-2.11/wpa_supplicant
	cat > .config <<EOF
CONFIG_DRIVER_NL80211=y
CONFIG_DRIVER_WEXT=y
CONFIG_IEEE80211N=y
CONFIG_TLS=internal
CONFIG_INTERNAL_LIBTOMMATH=y
CONFIG_LIBNL32=y
CONFIG_CTRL_IFACE=y
CONFIG_CTRL_IFACE_UNIX=y
CFLAGS += -I/w/nl/include/libnl3
LIBS += -L/w/nl/lib -lm
EOF
	make CC=arm-linux-gnueabihf-gcc LDFLAGS=-static -j"$(nproc)" >/dev/null
	cp wpa_supplicant /out/wpa_supplicant-arm
	arm-linux-gnueabihf-strip /out/wpa_supplicant-arm
	chown "$OUT_OWNER" /out/wpa_supplicant-arm

	# iw, the scanner behind the SSID list, against the same static libnl. The container has no
	# pkg-config; iw only asks it for libnl, so a stub answers for the static one in /w/nl.
	cd "$W"
	tar -xJf /k/src/iw-5.19.tar.xz
	cd iw-5.19
	mkdir -p /tmp/bin
	cat > /tmp/bin/pkg-config <<PCS
#!/bin/sh
case "\$*" in
  *--exists*) exit 0 ;;
  *--modversion*) echo 3.11.0 ;;
  *--cflags*) echo -I/w/nl/include/libnl3 ;;
  *--libs*) echo "-L/w/nl/lib -lnl-genl-3 -lnl-3" ;;
  *) exit 0 ;;
esac
PCS
	chmod +x /tmp/bin/pkg-config
	make CC=arm-linux-gnueabihf-gcc PKG_CONFIG=/tmp/bin/pkg-config LDFLAGS=-static -j"$(nproc)" >/dev/null
	cp iw /out/iw-arm
	arm-linux-gnueabihf-strip /out/iw-arm
	chown "$OUT_OWNER" /out/iw-arm
'
echo "$out: $(ls -l "$out" | awk "{print \$5}") bytes"
