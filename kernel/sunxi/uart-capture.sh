#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# uart-capture.sh: capture the DM858 UART0 console (CH340, 115200 8N1).
#
#   kernel/sunxi/uart-capture.sh [seconds] [file]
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
if ! timeout "$secs" cat "$dev" > "$out"; then
	[ $? -eq 124 ] || exit $?
fi
echo "captured $(wc -c < "$out") bytes" >&2
