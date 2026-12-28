#!/bin/sh
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
#
# test-meter-power.sh: files/sbin/meter-power on a file standing in for the MCU's port - the exact frames
# for a restart and a power-off, the shutdown asking for what the intent says, and nothing asked
# without one (reboot efex). No process is stopped, nothing is unmounted. CI runs it; anyone can:
# sh src/initramfs/test-meter-power.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT INT TERM
n=0
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { n=$((n + 1)); echo "ok $n - $*"; }
mp() { MCU_TTY="$T/tty" MCU_INTENT="$T/intent" MCU_WAIT=0 MCU_TEST=1 sh "$here/files/sbin/meter-power" "$@" 2>/dev/null; }
hex() { od -An -tx1 "$1" | tr -d ' \n'; }

# FA group code event crc7 AF: group 3 POWER_CMD, RESTART 3 / DOWN 1 (docs/dm858-protocols.md)
: > "$T/tty"
mp restart || true
[ "$(hex "$T/tty")" = fa0303006caf ] || fail "restart frame: $(hex "$T/tty")"
: > "$T/tty"
mp off || true
[ "$(hex "$T/tty")" = fa0301007aaf ] || fail "off frame: $(hex "$T/tty")"
ok "restart and off send the MCU's RESTART and DOWN frames"

for what in restart off; do
	: > "$T/tty"
	mp intent "$what"
	mp shutdown
	want=$([ "$what" = restart ] && echo fa0303006caf || echo fa0301007aaf)
	[ "$(hex "$T/tty")" = "$want" ] || fail "shutdown with intent $what sent $(hex "$T/tty")"
	rm -f "$T/intent"
done
ok "the shutdown asks the MCU for what the intent says"

: > "$T/tty"
mp shutdown
[ ! -s "$T/tty" ] || fail "a shutdown without an intent sent $(hex "$T/tty")"
ok "without an intent (reboot efex) the shutdown asks nothing"

if mp intent sideways; then fail "an unknown intent was taken"; fi
[ ! -e "$T/intent" ] || fail "an unknown intent was written"
ok "an unknown intent is refused"

echo "all $n meter-power cases pass"
