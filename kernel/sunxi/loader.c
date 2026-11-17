/* Minimal init: load the disp2 fbdev modules, show the boot log on the panel
 * (console=tty0) and then hand the panel to opendm.
 *
 * The kernel command line keeps console=tty0, so fbcon puts the boot log on the
 * panel as soon as disp2 registers fb0.  The log is what has to be watched while
 * the display is brought up, so opendm is started only at the end of the boot:
 * it takes over /dev/fb0 with its live meter screen, which overwrites the log.
 * opendm as PID 1 with no arguments defaults to that live screen, so we exec it
 * (a fork would leave it as PID 2 and it would refuse to start).
 */
#define _GNU_SOURCE
#include <sys/syscall.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <fcntl.h>
#include <unistd.h>
#include <string.h>
#include <stdio.h>
#include <stdarg.h>

#ifndef __NR_finit_module
#define __NR_finit_module 379
#endif

/* How long the boot log stays on the panel before opendm takes over.  The
 * kernel's last asynchronous probes (deinterlace, cedrus) finish around 13 s;
 * this leaves the log up for the whole bring-up. */
#define OPENDM_DELAY_MS 13000

static int uartfd = -1;

static void ulog(const char *fmt, ...)
{
	char b[256];
	va_list ap;
	int n;
	va_start(ap, fmt);
	n = vsnprintf(b, sizeof(b), fmt, ap);
	va_end(ap);
	printf("%s\n", b);
	fflush(stdout);
	if (uartfd >= 0) {
		write(uartfd, b, n);
		write(uartfd, "\n", 1);
	}
}

static int load(const char *path)
{
	int fd = open(path, O_RDONLY);
	if (fd < 0) { ulog("open %s failed", path); return -1; }
	long r = syscall(__NR_finit_module, fd, "", 0);
	close(fd);
	if (r != 0) { ulog("finit_module %s failed: %ld", path, r); return -1; }
	ulog("loaded %s", path);
	return 0;
}

int main(void)
{
	int i, fd;

	/* The kernel does not mount devtmpfs for us, so create the nodes we need:
	 * UART0 for the log, fb0 for opendm and /dev/null for its stdin. */
	mkdir("/dev", 0755);
	mknod("/dev/ttyS0", S_IFCHR | 0666, makedev(4, 64));
	mknod("/dev/fb0", S_IFCHR | 0666, makedev(29, 0));
	mknod("/dev/null", S_IFCHR | 0666, makedev(1, 3));
	uartfd = open("/dev/ttyS0", O_WRONLY | O_NOCTTY);
	ulog("opendm init: loading display modules");
	load("/cfbfillrect.ko");
	load("/cfbcopyarea.ko");
	load("/cfbimgblt.ko");
	load("/disp.ko");

	/* disp2 brings the panel up from a workqueue, so the framebuffer is only
	 * usable a moment after the module returns. */
	ulog("opendm init: waiting for the display");
	for (i = 0; i < 50; i++) {
		if (access("/dev/fb0", F_OK) == 0)
			break;
		usleep(100000);
	}

	/* Keep the boot log on the panel through the bring-up, then run the UI. */
	ulog("opendm init: keeping the boot log on screen for %d ms", OPENDM_DELAY_MS);
	for (i = 0; i < OPENDM_DELAY_MS; i += 100)
		usleep(100000);

	/* opendm's live loop reads commands from stdin; as PID 1 that is the
	 * console and the read would block the redraw, so use /dev/null (EOF). */
	fd = open("/dev/null", O_RDONLY);
	if (fd >= 0) {
		dup2(fd, 0);
		if (fd != 0)
			close(fd);
	}

	ulog("opendm init: starting opendm");
	{
		char *const argv[] = { (char *)"opendm", NULL };
		char *const envp[] = { (char *)"PATH=/", NULL };
		execve("/opendm", argv, envp);
	}
	ulog("opendm init: exec /opendm failed");
	for (;;) pause();
	return 0;
}
