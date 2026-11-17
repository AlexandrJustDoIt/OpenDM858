/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Raw UART0 trace helper for the DM858 bring-up.
 *
 * printk output goes through the console layer, which needs console_lock().
 * fbcon holds that lock for the whole register_framebuffer() takeover, so any
 * pr_info() emitted from inside that window never reaches ttyS0. Writing the
 * 8250 registers directly bypasses printk entirely and keeps the trace alive.
 */
#ifndef _SUNXI_DBG_UART_H
#define _SUNXI_DBG_UART_H

#include <linux/io.h>
#include <linux/types.h>

/* Physical base of UART0 on sun8i/R40 (ttyS0, the debug console). */
#define DBG_UART_PHYS 0x01c28000
#define DBG_UART_THR  0x00
#define DBG_UART_LSR  0x14
#define DBG_UART_LSR_TEMT 0x40
#define DBG_UART_LSR_THRE 0x20

extern void __iomem *g_dbg_uart_base;
extern void __iomem *g_dbg_ccu_base;

static inline void dbg_uart_putc(char c)
{
	void __iomem *b = g_dbg_uart_base;
	int n = 200000;

	if (!b)
		return;

	if (c == '\n') {
		dbg_uart_putc('\r');
	}
	while (!(readl(b + DBG_UART_LSR) & DBG_UART_LSR_THRE) && --n)
		;
	writel((unsigned char)c, b + DBG_UART_THR);
}

static inline void dbg_uart_puts(const char *s)
{
	while (*s)
		dbg_uart_putc(*s++);
}

static inline void dbg_uart_putx(unsigned long v)
{
	static const char hex[] = "0123456789abcdef";
	int i, started = 0;

	dbg_uart_putc('0');
	dbg_uart_putc('x');
	for (i = 28; i >= 0; i -= 4) {
		unsigned int d = (v >> i) & 0xf;

		if (d || started || i == 0) {
			dbg_uart_putc(hex[d]);
			started = 1;
		}
	}
}

static inline void dbg_uart_putd(int v)
{
	char buf[12];
	int i = 0;
	unsigned int u;

	if (v < 0) {
		dbg_uart_putc('-');
		u = (unsigned int)(-v);
	} else {
		u = (unsigned int)v;
	}
	if (u == 0) {
		dbg_uart_putc('0');
		return;
	}
	while (u) {
		buf[i++] = '0' + (u % 10);
		u /= 10;
	}
	while (i--)
		dbg_uart_putc(buf[i]);
}

/*
 * Off by default.  The markers are written straight to the 8250 THR and block
 * until the shift register drains, so the hot paths (de_rtmx_update_regs,
 * disp_mgr_sync, the per-vsync LCD/DSI helpers) emit a few hundred bytes per
 * frame.  At 115200 that is milliseconds of stalls per frame and a ~1 MB log,
 * which buries the register dumps and starves the DE.  Build with
 * -DDBG_UART_ENABLE=1 to get the raw trace back.
 */
#ifndef DBG_UART_ENABLE
#define DBG_UART_ENABLE 0
#endif

#if DBG_UART_ENABLE
/* Fixed-string marker: cheap, no formatting, survives console_lock. */
#define DBGU(s) do { dbg_uart_puts(s); } while (0)
#define DBGUX(v) dbg_uart_putx((unsigned long)(v))
#define DBGUD(v) dbg_uart_putd((int)(v))
#else
#define DBGU(s) do { } while (0)
#define DBGUX(v) do { } while (0)
#define DBGUD(v) do { } while (0)
#endif

#endif /* _SUNXI_DBG_UART_H */
