/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Copyright (C) 2026 OpenDM858 */
/*
 * The falcon SPL's check of a boot image's addresses (patches/0001-falcon-spl-dm858.patch; build.sh
 * copies this file into the U-Boot tree). The header of the image in the recovery slot says where its
 * kernel, ramdisk and DTB go; the SPL loads them there only if each part is 4 KiB aligned, inside the
 * RAM the boot may use - from the start of DRAM up to U-Boot's bootm limit, where U-Boot itself sits
 * on FEL boots (src/install/layout.env) - and apart from the others, and the zImage lies below
 * 0x48000000: from there AUTO_ZRELADDR would unpack the kernel 128 MiB up. 32-bit arithmetic, the same
 * on the PC as in the SPL: test-falcon.c runs it there.
 *
 * The bounds are the same for every release: an update that was stopped or undone leaves the new
 * loader kept in the meter beside the old image, and the next choice of what boots puts the two
 * together.
 */
#ifndef DM858_FALCON_H
#define DM858_FALCON_H

#define DM858_RAM_LO	0x40000000U
#define DM858_RAM_HI	0x4a000000U
#define DM858_ZIMAGE_HI	0x48000000U

/* printed when the check fails: Linux is not started then */
#define DM858_FALCON_BAD_ADDRESSES	"falcon: header addresses out of range\n"

static inline int dm858_inside(unsigned int at, unsigned int len, unsigned int hi)
{
	return len && !(at & 0xfffU) && at >= DM858_RAM_LO && at < hi && len <= hi - at;
}

static inline int dm858_apart(unsigned int a, unsigned int alen, unsigned int b, unsigned int blen)
{
	return a + alen <= b || b + blen <= a;
}

/* the header's page size: a power of two the block reads can count in */
static inline int dm858_falcon_page_ok(unsigned int page)
{
	return page >= 512 && page <= 16384 && !(page & (page - 1));
}

static inline int dm858_falcon_layout_ok(unsigned int kernel, unsigned int klen,
					 unsigned int ramdisk, unsigned int rlen,
					 unsigned int dtb, unsigned int dlen)
{
	return dm858_inside(kernel, klen, DM858_ZIMAGE_HI) &&
	       dm858_inside(ramdisk, rlen, DM858_RAM_HI) &&
	       dm858_inside(dtb, dlen, DM858_RAM_HI) &&
	       dm858_apart(kernel, klen, ramdisk, rlen) &&
	       dm858_apart(kernel, klen, dtb, dlen) &&
	       dm858_apart(ramdisk, rlen, dtb, dlen);
}

#endif
