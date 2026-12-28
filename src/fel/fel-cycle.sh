#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# fel-cycle.sh - wait for the DM858 to come up, switch it to FEL and boot the
# current kernel/initramfs, streaming the UART log as it arrives.
#
# For a meter whose eMMC boots the stock system: its Android is asked for FEL
# over adb. With OpenDM858 started from RAM on such a meter, `reboot efex` over
# ssh and then fel-boot.sh do the same.
#
# If the SoC is stuck in a stale FEL session (the usual state after a boot that
# hung inside the kernel), a USB port reset makes it reboot back into Android;
# we then ask Android to re-enter FEL cleanly.
#
# Usage: METER=ADDRESS[:PORT] fel-cycle.sh [logfile]     the meter's address in its Android, adb's port 55555 there
set -u
here=$(cd "$(dirname "$0")" && pwd)
meter=${METER:?"METER is the meter's address, for adb"}
case $meter in *:*) ;; *) meter=$meter:55555 ;; esac
log=${1:-/tmp/uart-live.log}
FEL_TOOL="$here/out/sunxi-fel"

fel_works() {
	LD_LIBRARY_PATH="$FEL_TOOL" "$FEL_TOOL/sunxi-fel" version >/dev/null 2>&1
}

usb_reset() {
	python3 - <<'PY'
import fcntl, os, re, subprocess
out = subprocess.check_output(['lsusb']).decode()
for line in out.splitlines():
    if '1f3a:efe8' in line:
        m = re.search(r'Bus (\d+) Device (\d+)', line)
        path = '/dev/bus/usb/%03d/%03d' % (int(m.group(1)), int(m.group(2)))
        try:
            fd = os.open(path, os.O_RDWR)
            fcntl.ioctl(fd, ord('U') << 8 | 20, 0)  # USBDEVFS_RESET
            os.close(fd)
            print('usb reset sent to', path)
        except OSError as e:
            print('usb reset failed:', e)
        break
PY
}

wait_usb() {
	i=0
	while [ "$i" -lt "$1" ]; do
		if lsusb | grep -q '1ab1:210a'; then return 0; fi
		if lsusb | grep -q '1f3a:efe8' && fel_works; then return 0; fi
		i=$((i + 1))
		sleep 1
	done
	return 1
}

echo "waiting for DM858 (1ab1:210a) or a working FEL (1f3a:efe8)..."
wait_usb 15 || {
	if lsusb | grep -q '1f3a:efe8'; then
		echo "stale FEL session detected, resetting USB"
		usb_reset
		sleep 3
	fi
	echo "waiting for a power-cycle / Android boot (up to 30 min)..."
	wait_usb 1800 || { echo "device never came up" >&2; exit 1; }
}

if lsusb | grep -q '1ab1:210a'; then
	ok=0
	for i in $(seq 1 60); do
		adb connect "$meter" >/dev/null 2>&1
		if adb devices | grep -q "^$meter[[:space:]]*device"; then ok=1; break; fi
		sleep 2
	done
	[ "$ok" = 1 ] || { echo "adb did not come up" >&2; exit 1; }
	echo "adb up, switching to FEL"
	adb -s "$meter" shell reboot efex >/dev/null 2>&1 || true
fi

for i in $(seq 1 40); do
	lsusb | grep -q '1f3a:efe8' && fel_works && { echo "FEL ready after ${i}s"; break; }
	sleep 1
done
lsusb | grep -q '1f3a:efe8' && fel_works || { echo "no usable FEL" >&2; exit 1; }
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
echo "=== what the init said, and any crash:"
grep -a 'opendm858 init\|Kernel panic\|Unable to handle\|Call trace' "$log" | tail -80 | cat -v
