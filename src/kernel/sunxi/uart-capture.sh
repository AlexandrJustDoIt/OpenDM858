#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# uart-capture.sh: capture the DM858 UART0 console (CH340, 115200 8N1).
#
#   src/kernel/sunxi/uart-capture.sh [seconds] [file]
#
# Defaults: 60 seconds, /tmp/opendm858-uart.log. Override the device with UART=.
# The UART is independent of the display stack, so this works even when the
# panel stays black.
set -eu
dev=${UART:-/dev/ttyUSB0}
secs=${1:-60}
out=${2:-/tmp/opendm858-uart.log}

[ -c "$dev" ] || { echo "$dev: not a character device" >&2; exit 1; }
stty -F "$dev" ${UART_BAUD:-115200} raw -echo -echoe -echok -crtscts
echo "capturing $dev for ${secs}s -> $out" >&2
# every line gets its wall-clock time since capture start, so the boot phases can be measured
# straight from the log (SPL/DRAM, falcon or U-Boot, Starting kernel, kernel, rcS, first frame)
t0=$(date +%s%N)
if ! timeout "$secs" sh -c '
	t0="$1"; out="$2"; dev="$3"
	while IFS= read -r line; do
		t=$(date +%s%N)
		d=$((t - t0))
		printf "[%4d.%03d] %s\n" $((d / 1000000000)) $(((d / 1000000) % 1000)) "$line"
	done < "$dev" > "$out"
' sh "$t0" "$out" "$dev"; then
	[ $? -eq 124 ] || exit $?
fi
echo "captured $(wc -c < "$out") bytes" >&2
