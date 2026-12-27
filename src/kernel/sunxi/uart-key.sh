#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# uart-key.sh: type into the DM858 UART0 console (CH340, 115200 8N1).
#
#   src/kernel/sunxi/uart-key.sh "run boot_recovery"      # text + newline
#   src/kernel/sunxi/uart-key.sh --raw " "                # exactly these bytes, no newline
#
# The stock loader's U-Boot shell (uart-react.sh presses the key for its prompt) can boot the stock
# (`run setargs_mmc boot_normal`), the recovery slot (`run boot_recovery`) or enter FEL (`efex`)
# whatever the flags say. OpenDM858's U-Boot has none of the three.
set -eu
dev=${UART:-/dev/ttyUSB0}
raw=""
if [ "${1:-}" = "--raw" ]; then raw=1; shift; fi
text=${1:?usage: uart-key.sh [--raw] TEXT}
stty -F "$dev" 115200 raw -echo -echoe -echok -crtscts
if [ -n "$raw" ]; then
	printf '%s' "$text" > "$dev"
else
	printf '%s\n' "$text" > "$dev"
fi
