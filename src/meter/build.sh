#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build.sh: opendm858 for the host and for the meter (static ARMv7 musl: the Allwinner R40 is a 32-bit Cortex-A7).
#   ./build.sh          both builds
#   ./build.sh test     host build, then run every script in tests/ (screenshots in target/test-shots/*.png)
#   ./build.sh pictures the README's pictures again from the simulator (tests/readme.txt), into ../../docs/images
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
if [ "$1" = pictures ]; then
	mkdir -p target/test-shots
	cargo run -q --release -- --script tests/readme.txt
	for p in target/test-shots/readme-*.png; do cp "$p" "../../docs/images/${p##*/readme-}"; done
	ls -l ../../docs/images/*.png
	exit 0
fi
cargo build --release
cargo build --release --target armv7-unknown-linux-musleabihf
# what cargo builds is in the workspace's target/ at the root; the scripts' pictures stay in this folder's
ls -l ../../target/release/opendm858 ../../target/armv7-unknown-linux-musleabihf/release/opendm858
if [ "$1" = test ]; then
	mkdir -p target/test-shots
	for t in tests/*.txt; do cargo run -q -- --script "$t"; done
	ls target/test-shots/*.png
fi
