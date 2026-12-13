#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# meter-power: restart or switch off the DM858 through its front-panel microcontroller (the MCU),
# which owns the meter's power: it cuts and restores the power of the whole meter, the panel
# included, as its power key does. The initramfs installs it as /sbin/meter-power.
#
# A reset of the SoC alone leaves the panel powered, keeping the setup our panel driver sent it;
# Rigol's loader sets the panel up as if from power-on, and the stock system then starts with the
# backlight on and no picture. A power-off through the AXP221 alone leaves the MCU on, its power key
# still green, and one press only switches it off.
#
#   meter-power shutdown              init's ::shutdown: stop the app, release the network (Wi-Fi
#                                     leaves its access point, every link goes down), sync, unmount
#                                     or remount read-only (a USB stick is unmounted), then ask the
#                                     MCU for what the intent says
#   meter-power intent restart|off    what the next shutdown asks for: the reboot and poweroff
#                                     wrappers write it. Without one nothing is asked: `reboot efex`
#                                     resets the SoC alone, which FEL needs
#   meter-power restart|off           ask the MCU now and wait for the cut
#
# The MCU cuts the power at once (measured: no answer 0.3 s after the frame), so everything is on
# the eMMC before the frame goes. If the cut does not come, init goes on with a reset of the SoC, or
# the AXP221's power-off.
#
# The frames, on /dev/ttyS3 at 1 500 000 baud (docs/dm858-protocols.md): FA 03 code 00 crc7 AF,
# group 3 POWER_CMD, code 3 RESTART or 1 DOWN. For the tests: MCU_TTY (a file standing in for the
# port), MCU_INTENT, MCU_WAIT (seconds), MCU_TEST=1 (no processes stopped, nothing unmounted).
TTY=${MCU_TTY:-/dev/ttyS3}
INTENT=${MCU_INTENT:-/tmp/opendm858-power}
WAIT=${MCU_WAIT:-3}

frame() { # restart|off
	case "$1" in
	restart) printf '\372\003\003\000\154\257' ;;
	off) printf '\372\003\001\000\172\257' ;;
	*) return 1 ;;
	esac
}

ask() { # restart|off: send the frame, then wait for the cut; returns only when it did not come
	[ -c "$TTY" ] && stty -F "$TTY" 1500000 raw -echo 2>/dev/null
	frame "$1" > "$TTY" || return 1
	echo "meter-power: the MCU was asked to $1" >&2
	sleep "$WAIT"
	echo "meter-power: no power cut from the MCU; going on without it" >&2
	return 1
}

shutdown() {
	what=$(cat "$INTENT" 2>/dev/null)
	if [ -z "${MCU_TEST:-}" ]; then
		# the app first: it keeps its settings on /data
		killall -TERM opendm858 2>/dev/null
		i=0
		while pidof opendm858 >/dev/null 2>&1 && [ $i -lt 30 ]; do
			usleep 100000
			i=$((i + 1))
		done
		# the network: wpa_supplicant leaves its access point as it stops (a Wi-Fi stick tells it the
		# meter has gone), the DHCP clients stop, and every link but the loopback goes down - a Wi-Fi
		# stick or a USB Ethernet adapter is idle when the power goes
		killall -TERM wpa_supplicant udhcpc 2>/dev/null
		i=0
		while pidof wpa_supplicant >/dev/null 2>&1 && [ $i -lt 10 ]; do
			usleep 100000
			i=$((i + 1))
		done
		for link in /sys/class/net/*; do
			name=${link##*/}
			[ "$name" = lo ] || ip link set dev "$name" down 2>/dev/null
		done
		# then the files: everything on the eMMC and the USB sticks, each unmounted (or read-only)
		sync
		umount -a -r 2>/dev/null
		sync
	fi
	case "$what" in
	restart|off) ask "$what" ;;
	esac
	return 0
}

case "${1:-}" in
shutdown) shutdown ;;
intent)
	case "${2:-}" in
	restart|off) echo "$2" > "$INTENT" ;;
	*) echo "meter-power: intent restart|off" >&2; exit 2 ;;
	esac
	;;
restart|off) sync; ask "$1" ;;
*) sed -n '3,/^TTY=/p' "$0" | grep '^#' | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
