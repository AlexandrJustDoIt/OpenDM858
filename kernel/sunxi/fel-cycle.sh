#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# fel-cycle.sh - wait for the DM858 to come up, switch it to FEL and boot the
# current kernel/initramfs, streaming the UART log as it arrives.
#
# Usage: fel-cycle.sh [logfile]
set -u
here=$(cd "$(dirname "$0")" && pwd)
log=${1:-/tmp/opencode/uart-live.log}

echo "waiting for DM858 on USB (1ab1:210a) or already in FEL (1f3a:efe8)..."
for i in $(seq 1 600); do
	if lsusb | grep -q '1ab1:210a'; then echo "Android USB up after ${i}s"; break; fi
	if lsusb | grep -q '1f3a:efe8'; then echo "already in FEL after ${i}s"; break; fi
	sleep 1
done

if lsusb | grep -q '1ab1:210a'; then
	ok=0
	for i in $(seq 1 60); do
		adb connect 192.168.50.147:55555 >/dev/null 2>&1
		if adb devices | grep -q '192.168.50.147:55555[[:space:]]*device'; then ok=1; break; fi
		sleep 2
	done
	[ "$ok" = 1 ] || { echo "adb did not come up" >&2; exit 1; }
	echo "adb up, switching to FEL"
	adb shell reboot efex >/dev/null 2>&1 || true
fi

for i in $(seq 1 40); do
	lsusb | grep -q '1f3a:efe8' && { echo "FEL ready after ${i}s"; break; }
	sleep 1
done
lsusb | grep -q '1f3a:efe8' || { echo "not in FEL" >&2; exit 1; }
sleep 1

rm -f "$log"
"$here/uart-capture.sh" 120 "$log" &
cap=$!
sleep 2
"$here/fel-boot.sh"
echo "=== UART live:"

# Stream the log until it stops growing for a while (hang) or the capture ends.
last=0; idle=0
while kill -0 "$cap" 2>/dev/null; do
	size=$(wc -c < "$log" 2>/dev/null || echo 0)
	if [ "$size" != "$last" ]; then
		tail -c +"$((last + 1))" "$log" | cat -v
		last=$size
		idle=0
	else
		idle=$((idle + 1))
		if [ "$idle" -ge 6 ]; then
			echo "=== UART idle for ~${idle}s, stopping early"
			kill "$cap" 2>/dev/null
			break
		fi
	fi
	sleep 1
done
wait "$cap" 2>/dev/null
echo "=== DBG tail:"
grep -a 'DBG\|no boot_fb0\|disp_init finish\|opendm init\|Kernel panic\|Unable to handle\|Call trace' "$log" | tail -60 | cat -v
