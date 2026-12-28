/* SPDX-License-Identifier: GPL-2.0-or-later */
/* kdgraphics.c: the console in graphics mode, so that it no longer draws on the panel (initramfs.sh, before the UI) */
#include <sys/ioctl.h>
#include <fcntl.h>
#include <unistd.h>
#include <linux/kd.h>
#include <stdio.h>

int main(void) {
    int fd = open("/dev/tty0", O_RDWR | O_NOCTTY);
    if (fd < 0) {
        perror("open /dev/tty0");
        return 1;
    }
    if (ioctl(fd, KDSETMODE, KD_GRAPHICS) < 0) {
        perror("KDSETMODE KD_GRAPHICS");
        return 1;
    }
    return 0;
}
