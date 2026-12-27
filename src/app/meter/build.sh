#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: opendm858 for the host and for the meter (static ARMv7 musl: the Allwinner R40 is a 32-bit Cortex-A7).
#   ./build.sh          both builds
#   ./build.sh test     host build, then run every script in tests/ (screenshots in target/test-shots/*.png)
#   ./build.sh pictures the README's pictures again from the simulator (tests/readme.txt), into ../../../docs/images
#   ./build.sh wiki DIR the wiki's pictures again (tests/wiki*.txt), into the wiki's clone DIR (DIR/images)
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
if [ "$1" = pictures ]; then
	mkdir -p target/test-shots
	rm -f target/test-shots/readme-*.png
	cargo build -q
	../target/debug/opendm858 --script tests/readme.txt
	for p in target/test-shots/readme-*.png; do cp "$p" "../../../docs/images/${p##*/readme-}"; done
	ls -l ../../../docs/images/*.png
	exit 0
fi
if [ "$1" = wiki ]; then
	[ -d "$2" ] || { echo "build.sh wiki DIR: the wiki's clone" >&2; exit 1; }
	wiki=$(cd "$2" && pwd)
	mkdir -p target/test-shots "$wiki/images"
	rm -f target/test-shots/wiki-*.png
	cargo build -q
	# (as CI runs the scripts: the debug build, each on its own)
	ls tests/wiki*.txt | xargs -P 4 -n 1 ../target/debug/opendm858 --script
	for p in target/test-shots/wiki-*.png; do cp "$p" "$wiki/images/${p##*/wiki-}"; done
	ls "$wiki/images"
	exit 0
fi
cargo build --release
cargo build --release --target armv7-unknown-linux-musleabihf
# what cargo builds is in the workspace's target/, beside this folder; the scripts' pictures stay in this folder's
ls -l ../target/release/opendm858 ../target/armv7-unknown-linux-musleabihf/release/opendm858
if [ "$1" = test ]; then
	mkdir -p target/test-shots
	for t in tests/*.txt; do cargo run -q -- --script "$t"; done
	ls target/test-shots/*.png
fi
