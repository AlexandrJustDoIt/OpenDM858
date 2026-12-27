/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Copyright (C) 2026 OpenDM858 */
/*
 * The falcon SPL's address check (dm858-falcon.h) on the PC:
 *   cc -Wall -Werror -o /tmp/test-falcon src/kernel/sunxi/uboot/test-falcon.c && /tmp/test-falcon
 */
#include <stdio.h>
#include "dm858-falcon.h"

#define MIB (1U << 20)
#define KIB (1U << 10)

static int failed;

static void expect(int got, int want, const char *what)
{
	if (!got != !want) {
		printf("FAIL: %s (got %d)\n", what, got);
		failed++;
	}
}

int main(void)
{
	/* U-Boot's sunxi layout */
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x43400000, 6 * MIB, 0x43000000, 32 * KIB), 1,
	       "U-Boot's layout: zImage 0x42000000, initramfs 0x43400000, DTB 0x43000000");
	expect(dm858_falcon_layout_ok(0x42000000, 17 * MIB, 0x43400000, 25 * MIB, 0x43000000, 32 * KIB), 0,
	       "a zImage that runs into the DTB");
	expect(dm858_falcon_layout_ok(0x42000000, 16 * MIB, 0x43400000, 25 * MIB, 0x43000000 + 16 * MIB, 32 * KIB), 0,
	       "a DTB inside the initramfs");
	expect(dm858_falcon_layout_ok(0x42000000, 13 * MIB, 0x43400000, 26 * MIB, 0x43000000, 32 * KIB), 1,
	       "the biggest initramfs the slot holds");
	/* the initramfs between the kernel and the zImage */
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x41000000, 3 * MIB, 0x43000000, 32 * KIB), 1,
	       "an initramfs below the zImage: 0x41000000");
	/* what it refuses */
	expect(dm858_falcon_layout_ok(0, 0, 0, 0, 0, 0), 0, "a header of zeros");
	expect(dm858_falcon_layout_ok(0x48000000, 7 * MIB, 0x43400000, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "a zImage at 0x48000000 (the kernel would unpack 128 MiB up)");
	expect(dm858_falcon_layout_ok(0x47c00000, 7 * MIB, 0x43400000, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "a zImage across 0x48000000");
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x42400000, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "an initramfs on the zImage");
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x49c00000, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "an initramfs past 0x4a000000");
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x43400800, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "an initramfs not 4 KiB aligned");
	expect(dm858_falcon_layout_ok(0x32000000, 7 * MIB, 0x43400000, 6 * MIB, 0x43000000, 32 * KIB), 0,
	       "a zImage below DRAM");
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x43400000, 0xfffff000U, 0x43000000, 32 * KIB), 0,
	       "a length that wraps around");
	expect(dm858_falcon_layout_ok(0x42000000, 7 * MIB, 0x43400000, 0, 0x43000000, 32 * KIB), 0,
	       "an empty initramfs");
	expect(dm858_falcon_page_ok(2048), 1, "page 2048");
	expect(dm858_falcon_page_ok(4096), 1, "page 4096");
	expect(dm858_falcon_page_ok(0), 0, "page 0");
	expect(dm858_falcon_page_ok(3000), 0, "page 3000");
	expect(dm858_falcon_page_ok(1U << 20), 0, "page 1 MiB");
	if (failed) {
		printf("%d falcon address cases failed\n", failed);
		return 1;
	}
	printf("the falcon address check: all cases pass\n");
	return 0;
}
