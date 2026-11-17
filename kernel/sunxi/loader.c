/* Minimal init: load disp2 fbdev modules, draw color bars, log to UART. */
#define _GNU_SOURCE
#include <sys/syscall.h>
#include <sys/mman.h>
#include <sys/ioctl.h>
#include <linux/fb.h>
#include <fcntl.h>
#include <unistd.h>
#include <string.h>
#include <stdio.h>
#include <stdarg.h>

#ifndef __NR_finit_module
#define __NR_finit_module 379
#endif

static int uartfd = -1;

static void logf(const char *fmt, ...)
{
	char b[256];
	va_list ap;
	int n;
	va_start(ap, fmt);
	n = vsnprintf(b, sizeof(b), fmt, ap);
	va_end(ap);
	printf("%s\n", b);
	if (uartfd >= 0) {
		write(uartfd, b, n);
		write(uartfd, "\n", 1);
	}
}

static int load(const char *path)
{
	int fd = open(path, O_RDONLY);
	if (fd < 0) { logf("open %s failed", path); return -1; }
	long r = syscall(__NR_finit_module, fd, "", 0);
	close(fd);
	if (r != 0) { logf("finit_module %s failed: %ld", path, r); return -1; }
	logf("loaded %s", path);
	return 0;
}

static void draw(void)
{
	int fd = open("/dev/fb0", O_RDWR);
	struct fb_fix_screeninfo fix;
	struct fb_var_screeninfo var;
	unsigned char *fb;
	unsigned int x, y;

	if (fd < 0) { logf("open /dev/fb0 failed"); return; }
	if (ioctl(fd, FBIOGET_FSCREENINFO, &fix) < 0) { logf("fscrninfo failed"); return; }
	if (ioctl(fd, FBIOGET_VSCREENINFO, &var) < 0) { logf("vscrninfo failed"); return; }
	logf("fb0: %ux%u bpp=%u smem_len=%u stride=%u",
	     var.xres, var.yres, var.bits_per_pixel, fix.smem_len, fix.line_length);

	fb = mmap(NULL, fix.smem_len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (fb == MAP_FAILED) { logf("mmap failed"); return; }

	for (y = 0; y < var.yres; y++) {
		unsigned char r, g, b;
		if (y < var.yres / 4)        { r = 255; g = 0;   b = 0; }
		else if (y < var.yres / 2)    { r = 0;   g = 255; b = 0; }
		else if (y < var.yres * 3/4)  { r = 0;   g = 0;   b = 255; }
		else                          { r = 255; g = 255; b = 255; }
		for (x = 0; x < var.xres; x++) {
			unsigned char *p = fb + y * fix.line_length + x * 3;
			p[0] = b; p[1] = g; p[2] = r;
		}
	}
	logf("color bars drawn");
}

int main(void)
{
	uartfd = open("/dev/ttyS0", O_WRONLY | O_NOCTTY);
	logf("opendm init: loading display modules");
	load("/cfbfillrect.ko");
	load("/cfbcopyarea.ko");
	load("/cfbimgblt.ko");
	load("/disp.ko");
	logf("opendm init: drawing color bars");
	draw();
	logf("opendm init: done, idling");
	for (;;) pause();
	return 0;
}
