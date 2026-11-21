/* SPDX-License-Identifier: GPL-2.0-or-later */
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/reboot.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <linux/reboot.h>

int main(int argc, char **argv)
{
	const char *cmd = "efex";

	if (argc > 1 && argv[1] && argv[1][0]) {
		if (!strcmp(argv[1], "efex") || !strcmp(argv[1], "fel"))
			cmd = argv[1];
		else if (!strcmp(argv[1], "-f")) {
			cmd = (argc > 2 && argv[2]) ? argv[2] : "efex";
		} else {
			cmd = argv[1];
		}
	}

	sync();
	if (syscall(SYS_reboot, LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2,
		    LINUX_REBOOT_CMD_RESTART2, cmd) < 0) {
		perror("reboot");
		return 1;
	}
	return 0;
}
