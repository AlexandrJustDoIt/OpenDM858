/* fbserv.c - the DM858 panel over HTTP: the meter serves its own screen on the network.
 *
 *   fbserv [port] [/dev/fb0]
 *
 * GET /        the viewer page (canvas, polls /fb.raw a few times a second)
 * GET /fb.raw  one frame: w h bpp line_length (4 x u32 le) then the packed rows
 *
 * The frame is mmap()ed from the framebuffer and copied out per request: no encoding,
 * no shared state with opendm858, and the page shows exactly what the panel shows.
 */
#include <arpa/inet.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <netinet/in.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static const char PAGE[] =
"<!DOCTYPE html>\n"
"<html lang=\"ru\">\n"
"<head>\n"
"<meta charset=\"utf-8\">\n"
"<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n"
"<title>OpenDM858</title>\n"
"<style>\n"
"  body { background:#15171a; color:#e8e8e8; font:13px/1.4 system-ui,sans-serif; margin:16px; }\n"
"  h1 { font-size:15px; font-weight:600; margin:0 0 10px; }\n"
"  #screen { width:100%; max-width:1024px; border:1px solid #333; border-radius:6px;\n"
"            image-rendering:pixelated; display:block; background:#000; }\n"
"  #st { color:#9ab; font-family:monospace; font-size:12px; margin-top:8px; }\n"
"</style>\n"
"</head>\n"
"<body>\n"
"<h1>OpenDM858 DM858 - the meter screen</h1>\n"
"<canvas id=\"screen\" width=\"1024\" height=\"600\"></canvas>\n"
"<div id=\"st\">connecting...</div>\n"
"<script>\n"
"const cv = document.getElementById('screen');\n"
"const ctx = cv.getContext('2d');\n"
"const st = document.getElementById('st');\n"
"let busy = false;\n"
"async function tick() {\n"
"  if (busy) return;\n"
"  busy = true;\n"
"  try {\n"
"    const r = await fetch('/fb.raw?t=' + Date.now());\n"
"    const b = await r.arrayBuffer();\n"
"    const d = new DataView(b);\n"
"    const w = d.getUint32(0, true), h = d.getUint32(4, true);\n"
"    const bpp = d.getUint32(8, true), line = d.getUint32(12, true);\n"
"    if (w !== cv.width || h !== cv.height) { cv.width = w; cv.height = h; }\n"
"    const src = new Uint8Array(b, 16);\n"
"    const img = ctx.createImageData(w, h);\n"
"    const p = img.data;\n"
"    const px = bpp / 8;\n"
"    for (let y = 0; y < h; y++) {\n"
"      let si = y * line, di = y * w * 4;\n"
"      for (let x = 0; x < w; x++, si += px, di += 4) {\n"
"        p[di] = src[si + 2]; p[di + 1] = src[si + 1]; p[di + 2] = src[si]; p[di + 3] = 255;\n"
"      }\n"
"    }\n"
"    ctx.putImageData(img, 0, 0);\n"
"    st.textContent = w + 'x' + h + '  ' + new Date().toLocaleTimeString();\n"
"  } catch (e) { st.textContent = 'no connection: ' + e; }\n"
"  busy = false;\n"
"}\n"
"tick(); setInterval(tick, 500);\n"
"</script>\n"
"</body>\n"
"</html>\n";

static unsigned char *fb;
static size_t fblen;
static unsigned hdr[4]; /* w h bpp line */

static void wr(int fd, const void *buf, size_t n) {
    const unsigned char *p = buf;
    while (n) {
        ssize_t w = write(fd, p, n);
        if (w <= 0) return;
        p += (size_t)w;
        n -= (size_t)w;
    }
}

static void serve(int c) {
    char req[1024];
    ssize_t n = read(c, req, sizeof(req) - 1);
    if (n <= 0) { close(c); return; }
    req[n] = 0;

    int raw = strncmp(req, "GET /fb.raw", 11) == 0;
    const char *ctype = raw ? "application/octet-stream" : "text/html; charset=utf-8";
    size_t row = (size_t)hdr[0] * hdr[2] / 8;
    size_t blen = raw ? row * hdr[1] + sizeof(hdr) : sizeof(PAGE) - 1;
    char head[256];
    int hl = snprintf(head, sizeof(head),
        "HTTP/1.0 200 OK\r\nContent-Type: %s\r\nContent-Length: %zu\r\n"
        "Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        ctype, blen);
    wr(c, head, (size_t)hl);
    if (raw) {
        wr(c, hdr, sizeof(hdr));
        /* copy the packed rows of one frame */
        for (unsigned y = 0; y < hdr[1]; y++)
            wr(c, fb + (size_t)y * hdr[3], row);
    } else {
        wr(c, PAGE, sizeof(PAGE) - 1);
    }
    close(c);
}

int main(int argc, char **argv) {
    int port = argc > 1 ? atoi(argv[1]) : 80;
    const char *dev = argc > 2 ? argv[2] : "/dev/fb0";

    int fd = open(dev, O_RDONLY);
    if (fd < 0) { perror("open fb"); return 1; }
    struct fb_fix_screeninfo fix;
    struct fb_var_screeninfo var;
    if (ioctl(fd, FBIOGET_FSCREENINFO, &fix) < 0 || ioctl(fd, FBIOGET_VSCREENINFO, &var) < 0) {
        perror("fb ioctl"); return 1;
    }
    hdr[0] = var.xres; hdr[1] = var.yres; hdr[2] = var.bits_per_pixel; hdr[3] = fix.line_length;
    fblen = (size_t)fix.line_length * var.yres_virtual;
    fb = mmap(NULL, fblen, PROT_READ, MAP_SHARED, fd, 0);
    if (fb == MAP_FAILED) { perror("mmap"); return 1; }

    signal(SIGCHLD, SIG_IGN); /* collect children implicitly */
    int s = socket(AF_INET, SOCK_STREAM, 0);
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
    struct sockaddr_in a;
    memset(&a, 0, sizeof(a));
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_ANY);
    a.sin_port = htons(port);
    if (bind(s, (struct sockaddr *)&a, sizeof(a)) < 0) { perror("bind"); return 1; }
    listen(s, 8);
    fprintf(stderr, "fbserv: %s %ux%u bpp=%u on :%d\n", dev, hdr[0], hdr[1], hdr[2], port);

    for (;;) {
        int c = accept(s, NULL, NULL);
        if (c < 0) continue;
        if (fork() == 0) { close(s); serve(c); _exit(0); }
        close(c);
    }
}
