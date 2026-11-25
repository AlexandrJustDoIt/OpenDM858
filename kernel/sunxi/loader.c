/* Minimal init: load the disp2 fbdev modules, keep the boot log on the panel
 * (console=tty0) and then hand the panel to opendm858.
 *
 * Diagnostic: the picture (boot log or colour bars) appears and then vanishes
 * about a second after the panel is enabled, while every SoC display register
 * stays "on".  Two causes look identical from outside: either the framebuffer
 * memory is cleared/overwritten (then redrawing keeps the picture), or the
 * panel/DSI stops showing a perfectly intact framebuffer (then the panel or
 * the pixel clock is at fault).  The monitor below counts the non-zero bytes
 * of the framebuffer every 500 ms and logs them, without drawing anything so
 * the boot log stays on screen.  A vanishing picture with a stable count means
 * the display path broke, not the memory; a count that drops to ~0 means the
 * framebuffer was cleared and a redraw would fix it.
 */
#define _GNU_SOURCE
#include <sys/syscall.h>
#include <sys/mman.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/reboot.h>
#include <linux/fb.h>
#include <linux/kd.h>
#include <fcntl.h>
#include <unistd.h>
#include <string.h>
#include <stdio.h>
#include <stdarg.h>

#ifndef __NR_finit_module
#define __NR_finit_module 379
#endif

/* How long the boot log stays on the panel before opendm858 takes over.  The
 * kernel's last asynchronous probes (deinterlace, cedrus) finish around 13 s;
 * this leaves the log up for the whole bring-up. */
#define OPENDM858_DELAY_MS 13000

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

/* Watch the framebuffer contents without touching them. */
static void monitor(void)
{
	struct fb_fix_screeninfo fix;
	struct fb_var_screeninfo var;
	unsigned char *fb;
	int fd, i;

	fd = open("/dev/fb0", O_RDWR);
	if (fd < 0) { ulog("open /dev/fb0 failed"); return; }
	if (ioctl(fd, FBIOGET_FSCREENINFO, &fix) < 0) { ulog("fscrninfo failed"); return; }
	if (ioctl(fd, FBIOGET_VSCREENINFO, &var) < 0) { ulog("vscrninfo failed"); return; }
	ulog("fb0: %ux%u bpp=%u smem_len=%u stride=%u",
	     var.xres, var.yres, var.bits_per_pixel, fix.smem_len, fix.line_length);

	fb = mmap(NULL, fix.smem_len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (fb == MAP_FAILED) { ulog("mmap failed"); return; }

	for (i = 0; i < 40; i++) {
		unsigned long nz = 0, j;
		for (j = 0; j < fix.smem_len; j++)
			if (fb[j])
				nz++;
		ulog("fb watch %02d: non-zero %lu", i, nz);
		usleep(500000);
	}
}

int main(void)
{
	int i;

	/* The kernel does not mount devtmpfs for us, so create the nodes we need:
	 * UART0 for the log, fb0 for the display and /dev/null for opendm858's stdin. */
	mkdir("/dev", 0755);
	mknod("/dev/ttyS0", S_IFCHR | 0666, makedev(4, 64));
	mknod("/dev/fb0", S_IFCHR | 0666, makedev(29, 0));
	mknod("/dev/null", S_IFCHR | 0666, makedev(1, 3));
	uartfd = open("/dev/ttyS0", O_WRONLY | O_NOCTTY);
	ulog("opendm858 init: loading display modules");
	load("/cfbfillrect.ko");
	load("/cfbcopyarea.ko");
	load("/cfbimgblt.ko");
	load("/disp.ko");

	/* disp2 brings the panel up from a workqueue, so the framebuffer is only
	 * usable a moment after the module returns. */
	ulog("opendm858 init: waiting for the display");
	for (i = 0; i < 50; i++) {
		if (access("/dev/fb0", F_OK) == 0)
			break;
		usleep(100000);
	}

	/* opendm858's live loop reads commands from stdin; as PID 1 that is the
	 * console and a read would block the redraw, so use /dev/null (EOF).
	 * Point stderr at the UART so opendm858's diagnostics (the present verify)
	 * reach uart-capture instead of the panel console. */
	i = open("/dev/null", O_RDONLY);
	if (i >= 0) {
		dup2(i, 0);
		if (i != 0)
			close(i);
	}
	if (uartfd >= 0)
		dup2(uartfd, 2);

	/* The meter (opendm858) is the DM858's real UI: run it on /dev/fb0 instead
	 * of rebooting into the stock Android.  As PID 1 with no arguments it
	 * defaults to its live screen. */
	ulog("opendm858 init: waiting for the boot log to settle");
	usleep(OPENDM858_DELAY_MS * 1000);

	/* fbcon and opendm858 share /dev/fb0.  console=tty0 keeps the boot log on
	 * the panel until here, but afterwards every printk makes fbcon repaint
	 * the console over the meter and the UI flickers away.  Put the VT in
	 * graphics mode (KD_GRAPHICS) so fbcon stops drawing and opendm858 owns the
	 * framebuffer. */
	mknod("/dev/tty0", S_IFCHR | 0666, makedev(4, 0));
	{
		int tty = open("/dev/tty0", O_RDWR | O_NOCTTY);
		if (tty < 0)
			ulog("opendm858 init: open /dev/tty0 failed");
		else if (ioctl(tty, KDSETMODE, KD_GRAPHICS) < 0)
			ulog("opendm858 init: KDSETMODE KD_GRAPHICS failed");
		else
			ulog("opendm858 init: console in graphics mode");
	}

	ulog("opendm858 init: starting the meter UI on /dev/fb0");
	{
		char *const argv[] = { (char *)"opendm858", NULL };
		char *const envp[] = { (char *)"PATH=/", NULL };
		execve("/opendm858", argv, envp);
	}
	ulog("opendm858 init: exec /opendm858 failed");
	for (;;) pause();
	return 0;
}
