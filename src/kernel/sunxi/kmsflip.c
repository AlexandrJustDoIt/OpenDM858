// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Copyright (C) 2026 OpenDM858
 *
 * kmsflip: a KMS check for the display, with no library. It finds the connected connector and its first
 * mode, scans out a dumb buffer, then page-flips between two buffers, one flip per frame (a white bar sweeps
 * across color bars), and reports the flip events: how far the vblank counter stepped between them and how
 * long each frame took.
 *
 *   kmsflip [frames]    (default 240)
 *
 * Exit status 0 when every flip completed on the next vblank.
 */
#include <drm/drm.h>
#include <drm/drm_mode.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#define BAR_W 24
#define BAR_STEP 8

struct buf {
	uint32_t handle, pitch, fb;
	uint64_t size;
	uint32_t *map;
	int bar; /* the bar's x in this buffer, -1 when none is drawn */
};

static int xioctl(int fd, unsigned long req, void *arg)
{
	int r;

	do
		r = ioctl(fd, req, arg);
	while (r == -1 && (errno == EINTR || errno == EAGAIN));
	return r;
}

static void die(const char *what)
{
	perror(what);
	exit(2);
}

static uint32_t background(int x, int y, int w, int h)
{
	static const uint32_t bars[8] = { 0xffffff, 0xffff00, 0x00ffff, 0x00ff00,
					  0xff00ff, 0xff0000, 0x0000ff, 0x000000 };

	if (y < h * 3 / 4)
		return bars[x * 8 / w];
	uint32_t g = (uint32_t)x * 255 / (w - 1);
	return g << 16 | g << 8 | g;
}

static void paint_columns(struct buf *b, int x0, int x1, int w, int h, int bar)
{
	if (x0 < 0)
		x0 = 0;
	if (x1 > w)
		x1 = w;
	for (int y = 0; y < h; y++) {
		uint32_t *row = b->map + (size_t)y * (b->pitch / 4);
		for (int x = x0; x < x1; x++)
			row[x] = bar ? 0xffffff : background(x, y, w, h);
	}
}

/* Moves this buffer's bar to x: restores what the old bar covered, then draws the new one. */
static void draw_bar(struct buf *b, int x, int w, int h)
{
	if (b->bar >= 0)
		paint_columns(b, b->bar, b->bar + BAR_W, w, h, 0);
	paint_columns(b, x, x + BAR_W, w, h, 1);
	b->bar = x;
}

static int has_connectors(int fd)
{
	struct drm_mode_card_res res = { 0 };

	return xioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res) == 0 && res.count_connectors > 0;
}

static int open_card(void)
{
	char path[32], name[64];

	for (int i = 0; i < 8; i++) {
		snprintf(path, sizeof(path), "/dev/dri/card%d", i);
		int fd = open(path, O_RDWR | O_CLOEXEC);
		if (fd < 0)
			continue;
		struct drm_version v = { 0 };
		memset(name, 0, sizeof(name));
		v.name = name;
		v.name_len = sizeof(name) - 1;
		if (xioctl(fd, DRM_IOCTL_VERSION, &v) == 0 && has_connectors(fd)) {
			printf("%s: %s\n", path, name);
			return fd;
		}
		close(fd);
	}
	fprintf(stderr, "kmsflip: no KMS device with connectors\n");
	exit(2);
}

static void make_buf(int fd, struct buf *b, int w, int h)
{
	struct drm_mode_create_dumb cd = { .width = w, .height = h, .bpp = 32 };
	if (xioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd))
		die("create dumb");
	struct drm_mode_fb_cmd f = { .width = w, .height = h, .pitch = cd.pitch, .bpp = 32, .depth = 24,
				     .handle = cd.handle };
	if (xioctl(fd, DRM_IOCTL_MODE_ADDFB, &f))
		die("add fb");
	struct drm_mode_map_dumb md = { .handle = cd.handle };
	if (xioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md))
		die("map dumb");
	void *m = mmap(NULL, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	if (m == MAP_FAILED)
		die("mmap");
	*b = (struct buf){ .handle = cd.handle, .pitch = cd.pitch, .fb = f.fb_id, .size = cd.size, .map = m,
			   .bar = -1 };
	paint_columns(b, 0, w, w, h, 0);
}

/* Waits for the flip event and returns it. */
static struct drm_event_vblank wait_flip(int fd)
{
	char ev[1024];

	for (;;) {
		ssize_t n = read(fd, ev, sizeof(ev));
		if (n < 0) {
			if (errno == EINTR)
				continue;
			die("read event");
		}
		for (ssize_t i = 0; i + (ssize_t)sizeof(struct drm_event) <= n;) {
			struct drm_event *e = (struct drm_event *)&ev[i];
			if (e->type == DRM_EVENT_FLIP_COMPLETE)
				return *(struct drm_event_vblank *)e;
			i += e->length;
		}
	}
}

int main(int argc, char **argv)
{
	int frames = argc > 1 ? atoi(argv[1]) : 240;
	if (frames < 2)
		frames = 2;

	int fd = open_card();
	xioctl(fd, DRM_IOCTL_SET_MASTER, NULL);

	struct drm_mode_card_res res = { 0 };
	if (xioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res))
		die("get resources");
	uint32_t conn_ids[res.count_connectors], crtc_ids[res.count_crtcs];
	res = (struct drm_mode_card_res){ .connector_id_ptr = (uintptr_t)conn_ids,
					  .count_connectors = res.count_connectors,
					  .crtc_id_ptr = (uintptr_t)crtc_ids, .count_crtcs = res.count_crtcs };
	if (xioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res))
		die("get resources");

	struct drm_mode_modeinfo mode;
	uint32_t conn = 0, crtc = 0;
	for (uint32_t i = 0; i < res.count_connectors && !conn; i++) {
		struct drm_mode_get_connector c = { .connector_id = conn_ids[i] };
		if (xioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &c))
			die("get connector");
		if (c.connection != 1 || !c.count_modes)
			continue;
		struct drm_mode_modeinfo modes[c.count_modes];
		uint32_t encs[c.count_encoders ? c.count_encoders : 1];
		c = (struct drm_mode_get_connector){ .connector_id = conn_ids[i], .modes_ptr = (uintptr_t)modes,
						     .count_modes = c.count_modes, .encoders_ptr = (uintptr_t)encs,
						     .count_encoders = c.count_encoders };
		if (xioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &c))
			die("get connector");
		struct drm_mode_get_encoder e = { .encoder_id = c.encoder_id ? c.encoder_id : encs[0] };
		if (xioctl(fd, DRM_IOCTL_MODE_GETENCODER, &e))
			die("get encoder");
		crtc = e.crtc_id;
		for (uint32_t k = 0; !crtc && k < res.count_crtcs; k++)
			if (e.possible_crtcs & (1u << k))
				crtc = crtc_ids[k];
		mode = modes[0];
		conn = conn_ids[i];
	}
	if (!conn || !crtc) {
		fprintf(stderr, "kmsflip: no connected connector with a mode and a CRTC\n");
		return 2;
	}
	int w = mode.hdisplay, h = mode.vdisplay;
	double nominal = mode.clock * 1000.0 / ((double)mode.htotal * mode.vtotal);
	printf("connector %u, crtc %u, mode %s: %dx%d, %.2f Hz nominal\n", conn, crtc, mode.name, w, h, nominal);

	struct buf b[2];
	make_buf(fd, &b[0], w, h);
	make_buf(fd, &b[1], w, h);
	draw_bar(&b[0], 0, w, h);

	struct drm_mode_crtc sc = { .crtc_id = crtc, .fb_id = b[0].fb, .set_connectors_ptr = (uintptr_t)&conn,
				    .count_connectors = 1, .mode = mode, .mode_valid = 1 };
	if (xioctl(fd, DRM_IOCTL_MODE_SETCRTC, &sc))
		die("set crtc");

	uint32_t seq_prev = 0;
	double t_prev = 0, sum = 0, min = 1e9, max = 0;
	int steps1 = 0, skipped = 0;
	for (int i = 1; i <= frames; i++) {
		struct buf *back = &b[i & 1];
		int span = w - BAR_W;
		int x = (i * BAR_STEP) % (2 * span);
		draw_bar(back, x <= span ? x : 2 * span - x, w, h);
		struct drm_mode_crtc_page_flip pf = { .crtc_id = crtc, .fb_id = back->fb,
						      .flags = DRM_MODE_PAGE_FLIP_EVENT, .user_data = i };
		if (xioctl(fd, DRM_IOCTL_MODE_PAGE_FLIP, &pf))
			die("page flip");
		struct drm_event_vblank v = wait_flip(fd);
		double t = v.tv_sec * 1e3 + v.tv_usec / 1e3;
		if (i > 1) {
			double dt = t - t_prev;
			uint32_t step = v.sequence - seq_prev;
			sum += dt;
			min = dt < min ? dt : min;
			max = dt > max ? dt : max;
			if (step == 1)
				steps1++;
			else
				skipped++;
		}
		t_prev = t;
		seq_prev = v.sequence;
	}

	int n = frames - 1;
	printf("%d flips: %d intervals, mean %.3f ms (%.2f Hz), min %.3f ms, max %.3f ms\n", frames, n, sum / n,
	       1e3 * n / sum, min, max);
	printf("vblank counter: %d flips one vblank after the last, %d not\n", steps1, skipped);
	close(fd);
	return skipped ? 1 : 0;
}
