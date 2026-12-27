#!/bin/bash
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
#
# uart-react.sh: watch the DM858 UART0 console and press a key the moment a prompt appears.
#
#   src/kernel/sunxi/uart-react.sh KEY PROMPT [seconds] [logfile]
#
# The stock loader's windows are two seconds long ("Hit any key to enter efex", "Hit any key to stop
# autoboot") and their countdown redraws over one line with \r - so this reads raw chunks with a
# short timeout and reacts on the prompt text itself, not on line ends. The prompts show up
# within a few seconds of power-on, so 10 seconds of watching is plenty (the default). Example:
#
#   uart-react.sh x "stop autoboot"         # -> the U-Boot shell (then uart-key.sh; `efex` there enters FEL)
#
# The "enter efex" window takes no key from the console (docs/dm858-boot.md, Rescue over the UART).
set -eu
key=${1:?usage: uart-react.sh KEY PROMPT [seconds] [logfile]}
prompt=${2:?usage: uart-react.sh KEY PROMPT [seconds] [logfile]}
secs=${3:-10}
log=${4:-/tmp/opendm858-uart.log}
dev=${UART:-/dev/ttyUSB0}

[ -c "$dev" ] || { echo "$dev: not a character device" >&2; exit 1; }
stty -F "$dev" 115200 raw -echo -echoe -echok -crtscts
echo "uart-react: pressing [$key] when '$prompt' shows on $dev (${secs}s, log $log)" >&2

exec 3<> "$dev"
deadline=$((SECONDS + secs))
buf=""
while [ "$SECONDS" -lt "$deadline" ]; do
	if IFS= read -r -t 0.2 -N 4096 chunk <&3; then :; fi
	[ -n "${chunk:-}" ] || continue
	printf '%s' "$chunk" >> "$log"
	buf="$buf$chunk"
	# keep the buffer short: the prompt is well under 64 bytes
	buf="${buf: -512}"
	case "$buf" in
	*"$prompt"*)
		printf '%s' "$key" >&3
		echo "uart-react: pressed for $prompt" >&2
		exit 0
		;;
	esac
	chunk=""
done
echo "uart-react: '$prompt' did not appear in ${secs}s" >&2
