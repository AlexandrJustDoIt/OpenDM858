/* SPDX-License-Identifier: GPL-2.0-or-later */
/* mmc-bootcfg.c: eMMC boot-partition switch for the DM858 loader install (emmc-install.sh).
 *
 *   mmc-bootcfg show [device]         print EXT_CSD[179] PARTITION_CONFIG
 *   mmc-bootcfg boot 0|1|2 [device]   BOOT_PARTITION_ENABLE: 0 = user area (the stock loader
 *                                     at sector 16), 1 = mmcblk0boot0 (our U-Boot), 2 = boot1
 *
 * This is EXT_CSD[179] PARTITION_CONFIG written with a SWITCH command (CMD6, write byte), the
 * same thing `mmc bootpart enable` of mmc-utils does. A tiny standalone tool because the unit
 * has no mmc-utils and the stock toybox cannot ioctl; it is compiled into the initramfs so
 * `default stock` / `default us` can flip the loader from Linux without a U-Boot detour.
 *
 * BROM order: if BOOT_PARTITION_ENABLE points at a boot partition, that partition is the boot
 * source (and wins over the user area); 0 falls back to the user data partition, where the
 * stock loader sits at sector 16 (8 KiB) - untouched by our install.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/mmc/ioctl.h>
#include <stdint.h>
/* kernel-internal mmc command/response flag bits (include/linux/mmc/host.h); the cross libc
 * lacks the headers and the UAPI numbers are not these */
#define MMC_RSP_PRESENT 0x1
#define MMC_RSP_CRC     0x4
#define MMC_RSP_BUSY    0x8
#define MMC_RSP_OPCODE  0x10
#define MMC_CMD_ADTC    0x20
#define MMC_RSP_R1      (MMC_RSP_PRESENT | MMC_RSP_CRC | MMC_RSP_OPCODE)
#define MMC_RSP_R1B     (MMC_RSP_R1 | MMC_RSP_BUSY)
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define MMC_SEND_EXT_CSD 8
#define MMC_SWITCH       6
#define EXT_CSD_PART_CFG 179

static int read_extcsd(int fd, uint8_t ext[512])
{
	struct mmc_ioc_cmd ic;

	memset(&ic, 0, sizeof(ic));
	memset(ext, 0, 512);
	ic.write_flag = 0;
	ic.opcode = MMC_SEND_EXT_CSD;
	ic.arg = 0;
	ic.blksz = 512;
	ic.blocks = 1;
	ic.flags = MMC_RSP_R1 | MMC_CMD_ADTC;
	mmc_ioc_cmd_set_data(ic, ext);
	if (ioctl(fd, MMC_IOC_CMD, &ic) < 0) {
		perror("EXT_CSD read (CMD8)");
		return -1;
	}
	return 0;
}

static int write_byte(int fd, uint8_t index, uint8_t value)
{
	struct mmc_ioc_cmd ic;

	memset(&ic, 0, sizeof(ic));
	ic.write_flag = 0;
	ic.opcode = MMC_SWITCH;
	/* [31:24]=0x03 write byte, [23:16]=index, [15:8]=value, [7:0]=cmd_set 0 */
	ic.arg = (0x03u << 24) | ((unsigned)index << 16) | ((unsigned)value << 8);
	ic.flags = MMC_RSP_R1B;
	if (ioctl(fd, MMC_IOC_CMD, &ic) < 0) {
		perror("EXT_CSD write (CMD6)");
		return -1;
	}
	return 0;
}

static const char *boot_src(uint8_t cfg)
{
	switch ((cfg >> 3) & 7) {
	case 0: return "user area (stock loader)";
	case 1: return "boot0 (our U-Boot)";
	case 2: return "boot1";
	default: return "reserved";
	}
}

int main(int argc, char **argv)
{
	const char *dev = "/dev/mmcblk0";
	uint8_t ext[512], cfg;
	int fd;

	if (argc < 2) {
		fprintf(stderr, "usage: mmc-bootcfg show [dev] | mmc-bootcfg boot 0|1|2 [dev]\n");
		return 2;
	}
	if (!strcmp(argv[1], "show") && argc > 2)
		dev = argv[2];
	if (!strcmp(argv[1], "boot") && argc > 3)
		dev = argv[3];
	fd = open(dev, O_RDWR);
	if (fd < 0) {
		fprintf(stderr, "mmc-bootcfg: %s: %s\n", dev, strerror(errno));
		return 1;
	}

	if (!strcmp(argv[1], "show")) {
		if (read_extcsd(fd, ext))
			return 1;
		cfg = ext[EXT_CSD_PART_CFG];
		printf("PARTITION_CONFIG = 0x%02x\n", cfg);
		printf("  boot source   : %s\n", boot_src(cfg));
		printf("  BOOT_ACK      : %u\n", (cfg >> 6) & 1);
		printf("  boot enable   : %u\n", (cfg >> 3) & 7);
		printf("  boot access   : %u\n", cfg & 3);
		printf("  EXT_CSD_REV   : %u  CARD_TYPE 0x%02x  SEC_COUNT %u\n",
		       ext[192], ext[196],
		       ext[212] | (ext[213] << 8) | (ext[214] << 16) | (ext[215] << 24));
		return 0;
	}

	if (!strcmp(argv[1], "boot")) {
		unsigned want;

		if (argc < 3) {
			fprintf(stderr, "mmc-bootcfg: boot wants 0, 1 or 2\n");
			return 2;
		}
		want = (unsigned)strtoul(argv[2], NULL, 0);
		if (want > 2) {
			fprintf(stderr, "mmc-bootcfg: boot wants 0, 1 or 2\n");
			return 2;
		}
		if (argc > 3)
			dev = argv[3];
		if (read_extcsd(fd, ext))
			return 1;
		cfg = ext[EXT_CSD_PART_CFG];
		cfg = (uint8_t)((cfg & ~(7u << 3)) | (want << 3));
		if (write_byte(fd, EXT_CSD_PART_CFG, cfg))
			return 1;
		/* a partition switch takes a moment; read back with retries */
		for (int i = 0; i < 10; i++) {
			usleep(50000);
			if (read_extcsd(fd, ext))
				return 1;
			if (ext[EXT_CSD_PART_CFG] == cfg)
				break;
		}
		if (ext[EXT_CSD_PART_CFG] != cfg) {
			fprintf(stderr, "mmc-bootcfg: write did not stick (0x%02x != 0x%02x)\n",
				ext[EXT_CSD_PART_CFG], cfg);
			return 1;
		}
		printf("boot source: %s (PARTITION_CONFIG = 0x%02x)\n", boot_src(cfg), cfg);
		return 0;
	}

	fprintf(stderr, "mmc-bootcfg: unknown command '%s'\n", argv[1]);
	return 2;
}
