#include "disp_al.h"
#include "de_hal.h"
#include <linux/io.h>
#include <linux/workqueue.h>
#include "../../dbg_uart.h"

/*
 * disp_al_private_data - abstract layer private data
 * @output_type: current output type of specified device(eg. LCD/HDMI/TV)
 * @output_mode: current output mode of specified device(eg. 720P,1080P)
 * @output_cs: current output color space of specified device
 * @tcon_id: the id of device connect to the specified de
 * @de_id: the id of de connect to the specified tcon
 * @disp_size: the output size of specified de
 * @output_fps: the output fps of specified device
 * @tcon_type: tcon type, 0: tcon0(drive panel), 1: tcon1(general drive HDMI/TV)
 * @direct_show: indicate if enable direct show function(bypass all CSCs)
 * @direct_show_toggle: indicate if direct show state change
 */
struct disp_al_private_data {
	u32 output_type[DEVICE_NUM];
	u32 output_mode[DEVICE_NUM];
	u32 output_cs[DEVICE_NUM];
	u32 output_color_range[DEVICE_NUM];
	u32 tcon_id[DE_NUM];
	u32 de_id[DEVICE_NUM];
	struct disp_rect disp_size[DE_NUM];
	u32 output_fps[DEVICE_NUM];
	u32 tcon_type[DEVICE_NUM];
	u32 de_backcolor[DE_NUM];
	bool direct_show[DE_NUM];
	bool direct_show_toggle[DE_NUM];
};

static struct disp_al_private_data al_priv;

static int disp_al_validate_direct_show(unsigned int disp,
			struct disp_layer_config_data *data,
			unsigned int layer_num)
{
	int tcon_id = al_priv.tcon_id[disp];
	bool direct_show = true;
	unsigned char i, vi_chn;

	/*
	 * We need to check several conditions:
	 * 1, the output must be TV(PAL/NTSC) type
	 * 2, the output must be in yuv color space,
	 * 3, only video channels are used,
	 * 4, input format must be yuv format.
	 * 5, input layer size must be in the p2p limit range
	 * 6, the layer must be display on the fullscreen or non-scalely
	 */
	if (al_priv.output_type[tcon_id] != DISP_OUTPUT_TYPE_TV) {
		direct_show = false;
		goto exit;
	}

	if ((al_priv.disp_size[disp].width != CVBS_PAL_WIDTH)
	    && (al_priv.disp_size[disp].width != CVBS_NTSC_WIDTH)) {
		direct_show = false;
		goto exit;
	}

	if ((al_priv.disp_size[disp].height != CVBS_PAL_HEIGHT)
	    && (al_priv.disp_size[disp].height != CVBS_NTSC_HEIGHT)) {
		direct_show = false;
		goto exit;
	}

	if (al_priv.output_cs[tcon_id] != 1) {
		direct_show = false;
		goto exit;
	}

	vi_chn = de_feat_get_num_vi_chns(disp);
	for (i = 0; i < layer_num; i++, data++) {
		struct disp_rect64 *crop64;
		struct disp_rect crop;
		struct disp_rect *screen_win;

		if (!data->config.enable)
			continue;

		if (data->config.channel >= vi_chn) {
			direct_show = false;
			goto exit;
		}

		if (data->config.info.fb.format < DISP_FORMAT_YUV444_I_AYUV) {
			direct_show = false;
			goto exit;
		}

		crop64 = &data->config.info.fb.crop;
		crop.x = crop64->x >> VSU_FB_FRAC_BITWIDTH;
		crop.y = crop64->y >> VSU_FB_FRAC_BITWIDTH;
		crop.width = crop64->width >> VSU_FB_FRAC_BITWIDTH;
		crop.height = crop64->height >> VSU_FB_FRAC_BITWIDTH;
		if ((crop.width < P2P_FB_MIN_WIDTH)
		    || (crop.width > P2P_FB_MAX_WIDTH)) {
			direct_show = false;
			goto exit;
		}

		if (crop.height != al_priv.disp_size[disp].height) {
			direct_show = false;
			goto exit;
		}

		screen_win = &data->config.info.screen_win;
		if ((screen_win->width != al_priv.disp_size[disp].width)
		    && (screen_win->width != crop.width)) {
			direct_show = false;
			goto exit;
		}

		if ((screen_win->height != al_priv.disp_size[disp].height)
		    && (screen_win->height != crop.height)) {
			direct_show = false;
			goto exit;
		}
	}

exit:
	if (al_priv.direct_show[disp] != direct_show)
		al_priv.direct_show_toggle[disp] = true;
	else
		al_priv.direct_show_toggle[disp] = false;
	al_priv.direct_show[disp] = direct_show;

	return 0;
}

int disp_al_layer_apply(unsigned int disp, struct disp_layer_config_data *data,
			unsigned int layer_num)
{
	bool direct_show;

	DBGU("[al_layer_apply ");
	DBGUD(disp);
	DBGU("]\n");
	disp_al_validate_direct_show(disp, data, layer_num);
	direct_show = al_priv.direct_show[disp];

	/*
	 * If direct_show_toggle, we need to update the output cs of de .
	 * When direct_show enable, we need to disable csc function,
	 * And when direct show disable, we need to enable csc function as usual
	 */
	if (al_priv.direct_show_toggle[disp]) {
		struct disp_csc_config csc_cfg;

		memset(&csc_cfg, 0, sizeof(struct disp_csc_config));
		if (direct_show) {
			csc_cfg.out_fmt = DE_RGB;
			csc_cfg.out_color_range = DISP_COLOR_RANGE_0_255;
			csc_cfg.color = (16 << 16) | (128 << 8) | (128);
		} else {
			int tcon_id = al_priv.tcon_id[disp];

			csc_cfg.out_fmt = al_priv.output_cs[tcon_id];
			if ((al_priv.disp_size[disp].width < 1280)
			    && (al_priv.disp_size[disp].height < 720))
				csc_cfg.out_mode = DE_BT601;
			else
				csc_cfg.out_mode = DE_BT709;
			csc_cfg.out_color_range =
			    al_priv.output_color_range[tcon_id];
			csc_cfg.color = al_priv.de_backcolor[disp];
		}
		de_al_mgr_apply_color(disp, &csc_cfg);
	}
	DBGU("[al_layer_apply:de_al_lyr_apply]\n");
	{
		int __r = de_al_lyr_apply(disp, data, layer_num, direct_show);
		DBGU("[al_layer_apply done]\n");
		return __r;
	}
}

int disp_al_manager_init(unsigned int disp)
{
	return de_clk_enable(DE_CLK_CORE0 + disp);
}

int disp_al_manager_exit(unsigned int disp)
{
	return de_clk_disable(DE_CLK_CORE0 + disp);
}

int disp_al_manager_apply(unsigned int disp, struct disp_manager_data *data)
{
	DBGU("[al_manager_apply ");
	DBGUD(disp);
	DBGU("]\n");
	if (data->flag & MANAGER_ENABLE_DIRTY) {
		struct disp_color *back_color = &data->config.back_color;

		al_priv.disp_size[disp].width = data->config.size.width;
		al_priv.disp_size[disp].height = data->config.size.height;
		al_priv.tcon_id[disp] = data->config.hwdev_index;
		al_priv.de_id[al_priv.tcon_id[disp]] = disp;
		al_priv.output_cs[al_priv.tcon_id[disp]] = data->config.cs;
		al_priv.output_color_range[al_priv.tcon_id[disp]] =
		    data->config.color_range;
		al_priv.de_backcolor[disp] =
		    (back_color->alpha << 24) | (back_color->red << 16)
		    | (back_color->green << 8) | (back_color->blue << 0);
	}

	if (al_priv.output_type[al_priv.tcon_id[disp]] ==
	    (u32) DISP_OUTPUT_TYPE_HDMI) {
		/*
		 * If yuv output(cs != 0), remap yuv plane to (v y u) sequency
		 * else disable color remap function
		 */
		if (data->config.cs != 0)
			tcon1_hdmi_color_remap(al_priv.tcon_id[disp], 1);
		else
			tcon1_hdmi_color_remap(al_priv.tcon_id[disp], 0);
	}
	de_update_clk_rate(data->config.de_freq);

	return de_al_mgr_apply(disp, data);
}

int disp_al_manager_sync(unsigned int disp)
{
	return de_al_mgr_sync(disp);
}

int disp_al_manager_update_regs(unsigned int disp)
{
	return de_al_mgr_update_regs(disp);
}

int disp_al_manager_query_irq(unsigned int disp)
{
	return de_al_query_irq(disp);
}

int disp_al_manager_enable_irq(unsigned int disp)
{
	return de_al_enable_irq(disp, 1);
}

int disp_al_manager_disable_irq(unsigned int disp)
{
	return de_al_enable_irq(disp, 0);
}

int disp_al_enhance_apply(unsigned int disp, struct disp_enhance_config *config)
{
	if (config->flags & ENH_MODE_DIRTY) {
		struct disp_csc_config csc_config;

		de_dcsc_get_config(disp, &csc_config);
		csc_config.enhance_mode = (config->info.mode >> 16);
		de_dcsc_apply(disp, &csc_config);
	}

	return de_enhance_apply(disp, config);
}

int disp_al_enhance_update_regs(unsigned int disp)
{
	return de_enhance_update_regs(disp);
}

int disp_al_enhance_sync(unsigned int disp)
{
	return de_enhance_sync(disp);
}

int disp_al_enhance_tasklet(unsigned int disp)
{
	return de_enhance_tasklet(disp);
}

int disp_al_capture_init(unsigned int disp)
{
	de_clk_enable(DE_CLK_WB);
	wb_ebios_dereset(disp);
	return 0;
}

int disp_al_capture_exit(unsigned int disp)
{
	wb_ebios_reset(disp);
	de_clk_disable(DE_CLK_WB);
	return 0;
}

int disp_al_capture_sync(u32 disp)
{
	wb_ebios_update_regs(disp);
	wb_ebios_writeback_enable(disp, 1);

	return 0;
}

int disp_al_capture_apply(unsigned int disp, struct disp_capture_config *cfg)
{
	return wb_ebios_apply(disp, cfg);
}

int disp_al_capture_get_status(unsigned int disp)
{
	return wb_ebios_get_status(disp);
}

int disp_al_smbl_apply(unsigned int disp, struct disp_smbl_info *info)
{
	return de_smbl_apply(disp, info);
}

int disp_al_smbl_update_regs(unsigned int disp)
{
	return de_smbl_update_regs(disp);
}

int disp_al_smbl_sync(unsigned int disp)
{
	return 0;
}

int disp_al_smbl_tasklet(unsigned int disp)
{
	return de_smbl_tasklet(disp);
}

int disp_al_smbl_get_status(unsigned int disp)
{
	return de_smbl_get_status(disp);
}

static struct lcd_clk_info clk_tbl[] = {
	{LCD_IF_HV, 6, 1, 1, 0},
	{LCD_IF_CPU, 12, 1, 1, 0},
	{LCD_IF_LVDS, 7, 1, 1, 0},
#if defined(DSI_VERSION_28)
       {LCD_IF_DSI, 6, 1, 6, 0},
#else
       {LCD_IF_DSI, 4, 1, 4, 148500000},
#endif /*endif DSI_VERSION_28 */
};

/* lcd */
/* lcd_dclk_freq * div -> lcd_clk_freq * div2 -> pll_freq */
/* lcd_dclk_freq * dsi_div -> lcd_dsi_freq */
int disp_al_lcd_get_clk_info(u32 screen_id, struct lcd_clk_info *info,
			     disp_panel_para *panel)
{
	int tcon_div = 6;
	int lcd_div = 1;
	int dsi_div = 4;
	int dsi_rate = 0;
	int i;
	int find = 0;

	if (NULL == panel) {
		__wrn("panel is NULL\n");
		return 0;
	}

	for (i = 0; i < sizeof(clk_tbl) / sizeof(struct lcd_clk_info); i++) {
		if (clk_tbl[i].lcd_if == panel->lcd_if) {
			tcon_div = clk_tbl[i].tcon_div;
			lcd_div = clk_tbl[i].lcd_div;
			dsi_div = clk_tbl[i].dsi_div;
			dsi_rate = clk_tbl[i].dsi_rate;
			find = 1;
			break;
		}
	}

	if (panel->lcd_if == LCD_IF_DSI) {
		u32 lane = panel->lcd_dsi_lane;
		u32 bitwidth = 0;

		switch (panel->lcd_dsi_format) {
		case LCD_DSI_FORMAT_RGB888:
			bitwidth = 24;
			break;
		case LCD_DSI_FORMAT_RGB666:
			bitwidth = 24;
			break;
		case LCD_DSI_FORMAT_RGB565:
			bitwidth = 16;
			break;
		case LCD_DSI_FORMAT_RGB666P:
			bitwidth = 18;
			break;
		}

		dsi_div = bitwidth / lane;
	}

	if (0 == find)
		__wrn("cant find clk info for lcd_if %d\n", panel->lcd_if);

	if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
	    panel->lcd_if == LCD_IF_DSI) {
		info->tcon_div = tcon_div / 2;
		dsi_div /= 2;
	} else
		info->tcon_div = tcon_div;

	info->tcon_div = tcon_div;
	info->lcd_div = lcd_div;
	info->dsi_div = dsi_div;
	info->dsi_rate = dsi_rate;

	return 0;
}

int disp_al_lcd_cfg(u32 screen_id, disp_panel_para *panel,
		    panel_extend_para *extend_panel)
{
	struct lcd_clk_info info;

	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_LCD;
	al_priv.output_mode[screen_id] = (u32) panel->lcd_if;
	al_priv.output_fps[screen_id] =
	    panel->lcd_dclk_freq * 1000000 / panel->lcd_ht / panel->lcd_vt;

	de_update_device_fps(al_priv.de_id[screen_id],
			     al_priv.output_fps[screen_id]);

	tcon_init(screen_id);
	DBGU("[al_lcd:tcon_init done]\n");
	disp_al_lcd_get_clk_info(screen_id, &info, panel);
	tcon0_set_dclk_div(screen_id, info.tcon_div);
	DBGU("[al_lcd:dclk_div done]\n");

#if !defined(TCON1_DRIVE_PANEL)
	al_priv.tcon_type[screen_id] = 0;
	if (0 != tcon0_cfg(screen_id, panel))
		DE_WRN("lcd cfg fail!\n");
	else
		DE_INF("lcd cfg ok!\n");
	DBGU("[al_lcd:tcon0_cfg done]\n");

	tcon0_cfg_ext(screen_id, extend_panel);
	tcon0_src_select(screen_id, LCD_SRC_DE, al_priv.de_id[screen_id]);
	DBGU("[al_lcd:tcon0_src done]\n");

	if (LCD_IF_DSI == panel->lcd_if)	{
#if defined(SUPPORT_DSI)
		if (panel->lcd_if == LCD_IF_DSI) {
			DBGU("[al_lcd:dsi_cfg begin]\n");
			if (0 != dsi_cfg(screen_id, panel))
				DE_WRN("dsi %d cfg fail!\n", screen_id);
			DBGU("[al_lcd:dsi_cfg done]\n");
			if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
			    screen_id + 1 < DEVICE_DSI_NUM) {
				if (0 != dsi_cfg(screen_id + 1, panel))
					DE_WRN("dsi %d cfg fail!\n",
					       screen_id + 1);
			}
		}

#endif
	}
#else

	/* There is no tcon0 on this platform,
	 * At fpga period, we can use tcon1 to driver lcd pnael,
	 * so, here we need to config tcon1 here.
	 */
	al_priv.tcon_type[screen_id] = 1;
	if (0 != tcon1_cfg_ex(screen_id, panel))
		DE_WRN("lcd cfg fail!\n");
	else
		DE_INF("lcd cfg ok!\n");
#endif
	return 0;
}

int disp_al_lcd_cfg_ext(u32 screen_id, panel_extend_para *extend_panel)
{
	tcon0_cfg_ext(screen_id, extend_panel);

	return 0;
}

static void dbg_hb_work(struct work_struct *w);
static void dbg_dump_work(struct work_struct *w);
static DECLARE_DELAYED_WORK(dbg_hb, dbg_hb_work);
static DECLARE_DELAYED_WORK(dbg_dump, dbg_dump_work);
static int dbg_hb_n;
static int dbg_dump_phase;
static u32 dbg_last_vid0;
static u32 dbg_last_dinst;
static u32 dbg_last_tgi;
static int dbg_stall_n;

static void dbg_hb_work(struct work_struct *w)
{
	printk(KERN_INFO "DBG heartbeat %d jiffies=%lu\n", dbg_hb_n++, jiffies);
	schedule_delayed_work(&dbg_hb, msecs_to_jiffies(2000));
}

static void dbg_dump_work(struct work_struct *w)
{
	void __iomem *ccu = ioremap(0x01c20000, 0x1000);
	void __iomem *tcon = ioremap(0x01c71000, 0x1000);
	void __iomem *dsi = ioremap(0x01ca0000, 0x1000);
	int phase = dbg_dump_phase;

	if (tcon && dsi && ccu) {
		u32 v0 = readl(ccu + 0x010);
		u32 mipi = readl(ccu + 0x040);
		u32 t0c = readl(ccu + 0x118);
		u32 tg = readl(tcon + 0x00);
		u32 tgi = readl(tcon + 0x04);
		u32 tctl = readl(tcon + 0x40);
		u32 cmd = readl(dsi + 0x200);
		u32 bc = readl(dsi + 0x10);
		u32 vid0 = readl(dsi + 0x2e0);
		u32 dinst = readl(dsi + 0x2f0);
		u32 dgi = readl(dsi + 0x04);
		u32 gint1 = readl(dsi + 0x04);
		bool collapsed = !(bc & 0x1) || vid0 == 0;
		bool stalled = false;

		if (phase >= 1 && !collapsed &&
		    vid0 == dbg_last_vid0 && dinst == dbg_last_dinst &&
		    tgi == dbg_last_tgi)
			dbg_stall_n++;
		else
			dbg_stall_n = 0;
		stalled = dbg_stall_n >= 2;

		if (phase <= 7 || collapsed || stalled) {
			printk(KERN_INFO
			       "DBG SNAP@%ds TG=%08x TGI=%08x TCTL=%08x TD=%08x TB0=%08x TT0=%08x TT1=%08x TT2=%08x TT3=%08x DG=%08x DGI=%08x BC0=%08x BC=%08x BC1=%08x SZ0=%08x SZ1=%08x IJS=%08x IJC=%08x ILS=%08x TS=%08x DRQ=%08x CMD=%08x BL=%08x BD=%08x VID0=%08x DINST=%08x V0=%08x MIPI=%08x T0C=%08x DSIC=%08x\n",
			       phase,
			       tg, tgi,
			       tctl, readl(tcon + 0x44),
			       readl(tcon + 0x48),
			       readl(tcon + 0x160), readl(tcon + 0x164),
			       readl(tcon + 0x168), readl(tcon + 0x16c),
			       readl(dsi + 0x00), dgi,
			       readl(dsi + 0x0c), bc,
			       readl(dsi + 0x14), readl(dsi + 0x18),
			       readl(dsi + 0x1c), readl(dsi + 0x48),
			       readl(dsi + 0x4c), readl(dsi + 0x40),
			       readl(dsi + 0x60), readl(dsi + 0x7c),
			       cmd, readl(dsi + 0xf0),
			       readl(dsi + 0xf4), vid0,
			       dinst,
			       v0, mipi, t0c, readl(ccu + 0x168));
		} else if ((phase % 5) == 1) {
			printk(KERN_INFO
			       "DBG SNAP@%ds stat TG=%08x TGI=%08x TCTL=%08x BC=%08x VID0=%08x DINST=%08x DGI=%08x CMD=%08x stall=%d\n",
			       phase, tg, tgi, tctl, bc, vid0, dinst, dgi, cmd, dbg_stall_n);
		}

		/* Enforce stock CCU/DSI state (CCF or DSI may diverge). */
		if (v0 != 0x83006207)
			writel(0x83006207, ccu + 0x010);
		if (mipi != 0x80c00a1f)
			writel(0x80c00a1f, ccu + 0x040);
		if (t0c != 0x01000000)
			writel(0x01000000, ccu + 0x118);
		if (!(cmd & 0x200)) {
			writel(cmd | 0x200, dsi + 0x200);
			if (phase <= 7 || collapsed || stalled || (phase % 5) == 1)
				printk(KERN_INFO "DBG SNAP@%ds fix CMD %08x->%08x\n",
				       phase, cmd, cmd | 0x200);
		}

		if (phase <= 7 || collapsed || stalled) {
			printk(KERN_INFO "DBG SNAP@%ds postforce V0=%08x MIPI=%08x T0C=%08x CMD=%08x\n",
			       phase, readl(ccu + 0x010), readl(ccu + 0x040),
			       readl(ccu + 0x118), readl(dsi + 0x200));
			printk(KERN_INFO "DBG SNAP@%ds X G08=%08x GINT1=%08x HSS=%08x HSE=%08x VSS=%08x VSE=%08x HSA0=%08x HSA1=%08x HBP0=%08x HBP1=%08x HFP0=%08x HFP1=%08x HBLK0=%08x HBLK1=%08x VBLK0=%08x VBLK1=%08x DFIFO=%08x DDATA=%08x V1=%08x\n",
			       phase,
			       readl(dsi + 0x08), readl(dsi + 0x04),
			       readl(dsi + 0xb0), readl(dsi + 0xb4),
			       readl(dsi + 0xb8), readl(dsi + 0xbc),
			       readl(dsi + 0xc0), readl(dsi + 0xc4),
			       readl(dsi + 0xc8), readl(dsi + 0xcc),
			       readl(dsi + 0xd0), readl(dsi + 0xd4),
			       readl(dsi + 0xe0), readl(dsi + 0xe4),
			       readl(dsi + 0xe8), readl(dsi + 0xec),
			       readl(dsi + 0x2f4), readl(dsi + 0x2f8),
			       readl(dsi + 0x2e4));
		}

		/* Diagnostic: if video stream collapsed or stalled, try to restart DSI HSD */
		if (phase >= 1 && (collapsed || stalled)) {
			u32 ctl0 = readl(dsi + 0x10);
			printk(KERN_INFO "DBG SNAP@%ds restart attempt bc=%08x vid0=%08x dinst=%08x stall=%d\n",
			       phase, bc, vid0, dinst, dbg_stall_n);
			/* restore HSD jump_sel (as dsi_start HSD does) and restart inst */
			writel(0x63f07006, dsi + 0x48);
			writel(ctl0 & ~0x1, dsi + 0x10);
			writel((ctl0 & ~0x1) | 0x1, dsi + 0x10);
			dbg_stall_n = 0;
			printk(KERN_INFO "DBG SNAP@%ds after-restart BC=%08x IJS=%08x VID0=%08x DINST=%08x DGI=%08x\n",
			       phase, readl(dsi + 0x10), readl(dsi + 0x48),
			       readl(dsi + 0x2e0), readl(dsi + 0x2f0), readl(dsi + 0x04));
		}

		dbg_last_vid0 = vid0;
		dbg_last_dinst = dinst;
		dbg_last_tgi = tgi;
	} else {
		printk(KERN_INFO "DBG SNAP@%ds ioremap failed ccu=%p tcon=%p dsi=%p\n",
		       phase, ccu, tcon, dsi);
	}

	if (ccu)
		iounmap(ccu);
	if (tcon)
		iounmap(tcon);
	if (dsi)
		iounmap(dsi);

	dbg_dump_phase += 2;
	schedule_delayed_work(&dbg_dump, msecs_to_jiffies(2000));
}

int disp_al_lcd_enable(u32 screen_id, disp_panel_para *panel)
{
#if !defined(TCON1_DRIVE_PANEL)

	printk(KERN_INFO "DBG disp_al_lcd_enable: lcd_if=%d dsi_if=%d fresh=%d\n",
	       panel->lcd_if, panel->lcd_dsi_if, panel->lcd_fresh_mode);
	/* The stall watchdog is load-bearing, not just diagnostic: the video engine
	 * wedges every few seconds and its HSD restart keeps the picture alive. Only
	 * its console spam is expensive. */
	schedule_delayed_work(&dbg_hb, msecs_to_jiffies(2000));
	dbg_dump_phase = 1;
	schedule_delayed_work(&dbg_dump, msecs_to_jiffies(1000));
	tcon0_open(screen_id, panel);
	printk(KERN_INFO "DBG M1 after tcon0_open\n");
	if (LCD_IF_LVDS == panel->lcd_if) {
		lvds_open(screen_id, panel);
	} else if (LCD_IF_DSI == panel->lcd_if) {
#if defined(SUPPORT_DSI)
		dsi_open(screen_id, panel);
		printk(KERN_INFO "DBG M2 after dsi_open\n");
		if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
		    screen_id + 1 < DEVICE_DSI_NUM)
			dsi_open(screen_id + 1, panel);
#endif
	}

#else
	/* There is no tcon0 on this platform,
	 * At fpga period, we can use tcon1 to driver lcd pnael,
	 * so, here we need to open tcon1 here.
	 */
	tcon1_open(screen_id);
#endif

	/* Force stock DM858 PLL/clock regs (CCF may program different values). */
	{
		void __iomem *ccu = ioremap(0x01c20000, 0x1000);
		void __iomem *tcon = ioremap(0x01c71000, 0x1000);
		void __iomem *dsi = ioremap(0x01ca0000, 0x1000);

		if (ccu) {
			writel(0x83006207, ccu + 0x010); /* PLL_VIDEO0 */
			writel(0x80c00a1f, ccu + 0x040); /* PLL_MIPI */
			writel(0x01000000, ccu + 0x118); /* TCON_LCD0 */
		}
		if (dsi) {
			u32 cmd = readl(dsi + 0x200);

			if (!(cmd & 0x200))
				writel(cmd | 0x200, dsi + 0x200);
		}

		if (tcon && dsi && ccu) {
			printk(KERN_INFO
			       "DBG SNAP@post TG=%08x TGI=%08x TCTL=%08x TD=%08x TB0=%08x TT0=%08x TT1=%08x TT2=%08x TT3=%08x DG=%08x DGI=%08x BC0=%08x BC=%08x BC1=%08x SZ0=%08x SZ1=%08x IJS=%08x IJC=%08x ILS=%08x TS=%08x DRQ=%08x CMD=%08x BL=%08x BD=%08x VID0=%08x DINST=%08x V0=%08x MIPI=%08x T0C=%08x DSIC=%08x\n",
			       readl(tcon + 0x00), readl(tcon + 0x04),
			       readl(tcon + 0x40), readl(tcon + 0x44),
			       readl(tcon + 0x48),
			       readl(tcon + 0x160), readl(tcon + 0x164),
			       readl(tcon + 0x168), readl(tcon + 0x16c),
			       readl(dsi + 0x00), readl(dsi + 0x04),
			       readl(dsi + 0x0c), readl(dsi + 0x10),
			       readl(dsi + 0x14), readl(dsi + 0x18),
			       readl(dsi + 0x1c), readl(dsi + 0x48),
			       readl(dsi + 0x4c), readl(dsi + 0x40),
			       readl(dsi + 0x60), readl(dsi + 0x7c),
			       readl(dsi + 0x200), readl(dsi + 0xf0),
			       readl(dsi + 0xf4), readl(dsi + 0x2e0),
			       readl(dsi + 0x2f0),
			       readl(ccu + 0x010), readl(ccu + 0x040),
			       readl(ccu + 0x118), readl(ccu + 0x168));
			printk(KERN_INFO "DBG SNAP@post X G08=%08x GINT1=%08x HSS=%08x HSE=%08x VSS=%08x VSE=%08x HSA0=%08x HSA1=%08x HBP0=%08x HBP1=%08x HFP0=%08x HFP1=%08x HBLK0=%08x HBLK1=%08x VBLK0=%08x VBLK1=%08x DFIFO=%08x DDATA=%08x V1=%08x\n",
			       readl(dsi + 0x08), readl(dsi + 0x04),
			       readl(dsi + 0xb0), readl(dsi + 0xb4),
			       readl(dsi + 0xb8), readl(dsi + 0xbc),
			       readl(dsi + 0xc0), readl(dsi + 0xc4),
			       readl(dsi + 0xc8), readl(dsi + 0xcc),
			       readl(dsi + 0xd0), readl(dsi + 0xd4),
			       readl(dsi + 0xe0), readl(dsi + 0xe4),
			       readl(dsi + 0xe8), readl(dsi + 0xec),
			       readl(dsi + 0x2f4), readl(dsi + 0x2f8),
			       readl(dsi + 0x2e4));
		} else {
			printk(KERN_INFO "DBG SNAP@post ioremap failed ccu=%p tcon=%p dsi=%p\n",
			       ccu, tcon, dsi);
		}
		if (tcon)
			iounmap(tcon);
		if (dsi)
			iounmap(dsi);
		if (ccu)
			iounmap(ccu);
		printk(KERN_INFO "DBG M9 done\n");
	}

	return 0;
}

int disp_al_lcd_disable(u32 screen_id, disp_panel_para *panel)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_NONE;

#if !defined(TCON1_DRIVE_PANEL)

	if (LCD_IF_LVDS == panel->lcd_if) {
		lvds_close(screen_id);
	} else if (LCD_IF_DSI == panel->lcd_if) {
#if defined(SUPPORT_DSI)
		dsi_close(screen_id);
		if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
		    screen_id + 1 < DEVICE_DSI_NUM)
			dsi_close(screen_id + 1);

#endif
	}
	tcon0_close(screen_id);
#else
	/* There is no tcon0 on platform sun50iw2,
	 * on fpga period, we can use tcon1 to driver lcd pnael,
	 * so, here we need to close tcon1.
	 */
	tcon1_close(screen_id);
#endif
	tcon_exit(screen_id);

	return 0;
}

/* query lcd irq, clear it when the irq queried exist
 */
int disp_al_lcd_query_irq(u32 screen_id, enum __lcd_irq_id_t irq_id,
			  disp_panel_para *panel)
{
	int ret = 0;

#if defined(SUPPORT_DSI) && defined(DSI_VERSION_40)
	if (LCD_IF_DSI == panel->lcd_if) {
		enum __dsi_irq_id_t dsi_irq =
		    (LCD_IRQ_TCON0_LINE == irq_id) ?
		    DSI_IRQ_VIDEO_LINE : DSI_IRQ_VIDEO_VBLK;

		return dsi_irq_query(screen_id, dsi_irq);
	} else
#endif
		return tcon_irq_query(screen_id,
				(al_priv.tcon_type[screen_id] == 0) ?
				irq_id : LCD_IRQ_TCON1_VBLK);

	return ret;
}

int disp_al_lcd_enable_irq(u32 screen_id, enum __lcd_irq_id_t irq_id,
			   disp_panel_para *panel)
{
	int ret = 0;

#if defined(SUPPORT_DSI) && defined(DSI_VERSION_40)
	if (LCD_IF_DSI == panel->lcd_if) {
		enum __dsi_irq_id_t dsi_irq =
		    (LCD_IRQ_TCON0_VBLK == irq_id) ?
		    DSI_IRQ_VIDEO_VBLK : DSI_IRQ_VIDEO_LINE;

		ret = dsi_irq_enable(screen_id, dsi_irq);
	} else
#endif
		ret =
		    tcon_irq_enable(screen_id,
				    (al_priv.tcon_type[screen_id] ==
				     0) ? irq_id : LCD_IRQ_TCON1_VBLK);

	return ret;
}

int disp_al_lcd_disable_irq(u32 screen_id, enum __lcd_irq_id_t irq_id,
			    disp_panel_para *panel)
{
	int ret = 0;

#if defined(SUPPORT_DSI) && defined(DSI_VERSION_40)
	if (LCD_IF_DSI == panel->lcd_if) {
		enum __dsi_irq_id_t dsi_irq =
		    (LCD_IRQ_TCON0_VBLK == irq_id) ?
		    DSI_IRQ_VIDEO_VBLK : DSI_IRQ_VIDEO_LINE;

		ret = dsi_irq_disable(screen_id, dsi_irq);
	} else
#endif
		ret =
		    tcon_irq_disable(screen_id,
				     (al_priv.tcon_type[screen_id] ==
				      0) ? irq_id : LCD_IRQ_TCON1_VBLK);

	return ret;
}

int disp_al_lcd_tri_busy(u32 screen_id, disp_panel_para *panel)
{
	int busy = 0;
	int ret = 0;

	busy |= tcon0_tri_busy(screen_id);
#if defined(SUPPORT_DSI)
	if (LCD_IF_DSI == panel->lcd_if)
		busy |= dsi_inst_busy(screen_id);
#endif
	ret = (busy == 0) ? 0 : 1;

	return ret;
}

/* take dsi irq s32o account, todo? */
int disp_al_lcd_tri_start(u32 screen_id, disp_panel_para *panel)
{
	/* Tina/BSP sun8iw11: trigger DSI HSTX then TCON each frame (video/burst).
	 * W1C VBLK handling prevents IRQ storm that previously occurred here. */
#if defined(SUPPORT_DSI)
	if (LCD_IF_DSI == panel->lcd_if)
		dsi_tri_start(screen_id);
#endif
	return tcon0_tri_start(screen_id);
}

int disp_al_lcd_io_cfg(u32 screen_id, u32 enable, disp_panel_para *panel)
{
#if defined(SUPPORT_DSI)
	if (panel->lcd_if == LCD_IF_DSI) {
		if (enable == 1) {
			dsi_io_open(screen_id, panel);
			if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
			    screen_id + 1 < DEVICE_DSI_NUM)
				dsi_io_open(screen_id + 1, panel);
		} else {
			dsi_io_close(screen_id);
			if (panel->lcd_tcon_mode == DISP_TCON_DUAL_DSI &&
			    screen_id + 1 < DEVICE_DSI_NUM)
				dsi_io_close(screen_id + 1);
		}
	}
#endif
	return 0;
}

int disp_al_lcd_get_cur_line(u32 screen_id, disp_panel_para *panel)
{
#if defined(SUPPORT_DSI) && defined(DSI_VERSION_40)
	if (LCD_IF_DSI == panel->lcd_if) {
		int r;
		DBGU("[gcl dsi begin]\n");
		r = dsi_get_cur_line(screen_id);
		DBGU("[gcl dsi done]\n");
		return r;
	} else
#endif
		return tcon_get_cur_line(screen_id,
					 al_priv.tcon_type[screen_id]);
}

int disp_al_lcd_get_start_delay(u32 screen_id, disp_panel_para *panel)
{
#if defined(SUPPORT_DSI) && defined(DSI_VERSION_40)
	if (LCD_IF_DSI == panel->lcd_if)
		return dsi_get_start_delay(screen_id);
	else
#endif
		return tcon_get_start_delay(screen_id,
					    al_priv.tcon_type[screen_id]);
}

/* hdmi */
int disp_al_hdmi_enable(u32 screen_id)
{
	tcon1_hdmi_clk_enable(screen_id, 1);

	tcon1_open(screen_id);
	return 0;
}

int disp_al_hdmi_disable(u32 screen_id)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_NONE;

	tcon1_close(screen_id);
	tcon_exit(screen_id);
	tcon1_hdmi_clk_enable(screen_id, 0);

	return 0;
}

int disp_al_hdmi_cfg(u32 screen_id, struct disp_video_timings *video_info)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_HDMI;
	al_priv.output_mode[screen_id] = (u32) video_info->vic;
	al_priv.output_fps[screen_id] =
	    video_info->pixel_clk / video_info->hor_total_time /
	    video_info->ver_total_time * (video_info->b_interlace +
					  1) / (video_info->trd_mode + 1);
	al_priv.tcon_type[screen_id] = 1;

	de_update_device_fps(al_priv.de_id[screen_id],
			     al_priv.output_fps[screen_id]);

	tcon_init(screen_id);
	tcon1_set_timming(screen_id, video_info);
	/*
	 * If yuv output(cs != 0), remap yuv plane to (v y u) sequency
	 * else disable color remap function
	 */
	if (al_priv.output_cs[screen_id] != 0)
		tcon1_hdmi_color_remap(screen_id, 1);
	else
		tcon1_hdmi_color_remap(screen_id, 0);
	tcon1_src_select(screen_id, LCD_SRC_DE, al_priv.de_id[screen_id]);

	return 0;
}

/* tv */
int disp_al_tv_enable(u32 screen_id)
{
	tcon1_tv_clk_enable(screen_id, 1);
	tcon1_open(screen_id);

	return 0;
}

int disp_al_tv_disable(u32 screen_id)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_NONE;

	tcon1_close(screen_id);
	tcon_exit(screen_id);
	tcon1_tv_clk_enable(screen_id, 0);

	return 0;
}

int disp_al_tv_cfg(u32 screen_id, struct disp_video_timings *video_info)
{
	unsigned int pixel_clk;

	pixel_clk = video_info->pixel_clk;
#if defined(TV_UGLY_CLK_RATE)
	pixel_clk = (pixel_clk == TV_UGLY_CLK_RATE) ?
	    TV_COMPOSITE_CLK_RATE : pixel_clk;
#endif
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_TV;
	al_priv.output_mode[screen_id] = (u32) video_info->tv_mode;
	al_priv.output_fps[screen_id] =
	    pixel_clk / video_info->hor_total_time
	    / video_info->ver_total_time;
	al_priv.tcon_type[screen_id] = 1;

	de_update_device_fps(al_priv.de_id[screen_id],
			     al_priv.output_fps[screen_id]);

	tcon_init(screen_id);
	tcon1_set_timming(screen_id, video_info);
	tcon1_yuv_range(screen_id, 1);
	tcon1_src_select(screen_id, LCD_SRC_DE, al_priv.de_id[screen_id]);

	return 0;
}

#if defined(SUPPORT_VGA)
/* vga interface
 */
int disp_al_vga_enable(u32 screen_id)
{
	tcon1_tv_clk_enable(screen_id, 1);
	tcon1_open(screen_id);
	tcon1_out_to_gpio(screen_id);
	return 0;
}

int disp_al_vga_disable(u32 screen_id)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_NONE;

	tcon1_close(screen_id);
	tcon_exit(screen_id);
	tcon1_tv_clk_enable(screen_id, 0);
	return 0;
}

int disp_al_vga_cfg(u32 screen_id, struct disp_video_timings *video_info)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_VGA;
	al_priv.output_mode[screen_id] = (u32) video_info->tv_mode;
	al_priv.output_fps[screen_id] =
	    video_info->pixel_clk / video_info->hor_total_time
	    / video_info->ver_total_time;
	al_priv.tcon_type[screen_id] = 1;

	de_update_device_fps(al_priv.de_id[screen_id],
			     al_priv.output_fps[screen_id]);

	tcon_init(screen_id);
	tcon1_set_timming(screen_id, video_info);
	tcon1_src_select(screen_id, LCD_SRC_DE, al_priv.de_id[screen_id]);

	return 0;
}
#endif

int disp_al_vdevice_cfg(u32 screen_id, struct disp_video_timings *video_info,
			struct disp_vdevice_interface_para *para,
			u8 config_tcon_only)
{
	struct lcd_clk_info clk_info;
	disp_panel_para info;

	if (para->sub_intf == LCD_HV_IF_CCIR656_2CYC)
		al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_TV;
	else
		al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_LCD;
	al_priv.output_mode[screen_id] = (u32) para->intf;
	al_priv.output_fps[screen_id] =
	    video_info->pixel_clk / video_info->hor_total_time
	    / video_info->ver_total_time;
	al_priv.tcon_type[screen_id] = 0;

	de_update_device_fps(al_priv.de_id[screen_id],
			     al_priv.output_fps[screen_id]);

	memset(&info, 0, sizeof(disp_panel_para));
	info.lcd_if = para->intf;
	info.lcd_x = video_info->x_res;
	info.lcd_y = video_info->y_res;
	info.lcd_hv_if = (disp_lcd_hv_if) para->sub_intf;
	info.lcd_dclk_freq = video_info->pixel_clk;
	info.lcd_ht = video_info->hor_total_time;
	info.lcd_hbp = video_info->hor_back_porch + video_info->hor_sync_time;
	info.lcd_hspw = video_info->hor_sync_time;
	info.lcd_vt = video_info->ver_total_time;
	info.lcd_vbp = video_info->ver_back_porch + video_info->ver_sync_time;
	info.lcd_vspw = video_info->ver_sync_time;
	info.lcd_interlace = video_info->b_interlace;
	info.lcd_hv_syuv_fdly = para->fdelay;
	info.lcd_hv_clk_phase = para->clk_phase;
	info.lcd_hv_sync_polarity = para->sync_polarity;

	if (LCD_HV_IF_CCIR656_2CYC == info.lcd_hv_if)
		info.lcd_hv_syuv_seq = para->sequence;
	else
		info.lcd_hv_srgb_seq = para->sequence;
	tcon_init(screen_id);
	disp_al_lcd_get_clk_info(screen_id, &clk_info, &info);
	/* need to FIX */
	clk_info.tcon_div = 11;
	tcon0_set_dclk_div(screen_id, clk_info.tcon_div);

	if (para->sub_intf == LCD_HV_IF_CCIR656_2CYC)
		tcon1_yuv_range(screen_id, 1);
	if (0 != tcon0_cfg(screen_id, &info))
		DE_WRN("lcd cfg fail!\n");
	else
		DE_INF("lcd cfg ok!\n");

	if (!config_tcon_only)
		tcon0_src_select(screen_id, LCD_SRC_DE,
				 al_priv.de_id[screen_id]);
	else
		DE_INF("%s:config_tcon_only is %d\n", __func__,
		       config_tcon_only);

	return 0;
}

int disp_al_vdevice_enable(u32 screen_id)
{
	disp_panel_para panel;

	memset(&panel, 0, sizeof(disp_panel_para));
	panel.lcd_if = LCD_IF_HV;
	tcon0_open(screen_id, &panel);

	return 0;
}

int disp_al_vdevice_disable(u32 screen_id)
{
	al_priv.output_type[screen_id] = (u32) DISP_OUTPUT_TYPE_NONE;

	tcon0_close(screen_id);
	tcon_exit(screen_id);

	return 0;
}

/* screen_id: used for index of manager */
int disp_al_device_get_cur_line(u32 screen_id)
{
	u32 tcon_type = al_priv.tcon_type[screen_id];

	return tcon_get_cur_line(screen_id, tcon_type);
}

int disp_al_device_get_start_delay(u32 screen_id)
{
	u32 tcon_type = al_priv.tcon_type[screen_id];

	tcon_type = (al_priv.tcon_type[screen_id] == 0) ? 0 : 1;
	return tcon_get_start_delay(screen_id, tcon_type);
}

int disp_al_device_query_irq(u32 screen_id)
{
	int ret = 0;
	int irq_id = 0;

	irq_id = (al_priv.tcon_type[screen_id] == 0) ?
	    LCD_IRQ_TCON0_VBLK : LCD_IRQ_TCON1_VBLK;
	ret = tcon_irq_query(screen_id, irq_id);

	return ret;
}

int disp_al_device_enable_irq(u32 screen_id)
{
	int ret = 0;
	int irq_id = 0;

	irq_id = (al_priv.tcon_type[screen_id] == 0) ?
	    LCD_IRQ_TCON0_VBLK : LCD_IRQ_TCON1_VBLK;
	ret = tcon_irq_enable(screen_id, irq_id);

	return ret;
}

int disp_al_device_disable_irq(u32 screen_id)
{
	int ret = 0;
	int irq_id = 0;

	irq_id = (al_priv.tcon_type[screen_id] == 0) ?
	    LCD_IRQ_TCON0_VBLK : LCD_IRQ_TCON1_VBLK;
	ret = tcon_irq_disable(screen_id, irq_id);

	return ret;
}

int disp_al_device_get_status(u32 screen_id)
{
	int ret = 0;

	ret = tcon_get_status(screen_id, al_priv.tcon_type[screen_id]);

	return ret;
}

int disp_al_device_src_select(u32 screen_id, u32 src)
{
	int ret = 0;

	return ret;
}

int disp_init_al(disp_bsp_init_para *para)
{
	int i;

	memset(&al_priv, 0, sizeof(struct disp_al_private_data));
	de_al_init(para);
	de_enhance_init(para);
	de_ccsc_init(para);
	de_dcsc_init(para);
	wb_ebios_init(para);
	de_clk_set_reg_base(para->reg_base[DISP_MOD_DE]);

	for (i = 0; i < DEVICE_NUM; i++)
		tcon_set_reg_base(i, para->reg_base[DISP_MOD_LCD0 + i]);

	for (i = 0; i < DE_NUM; i++) {
		if (de_feat_is_support_smbl(i))
			de_smbl_init(i, para->reg_base[DISP_MOD_DE]);
	}

#if defined(HAVE_DEVICE_COMMON_MODULE)
	tcon_top_set_reg_base(0, para->reg_base[DISP_MOD_DEVICE]);
#endif
#if defined(SUPPORT_DSI)
	for (i = 0; i < DEVICE_DSI_NUM; ++i)
		dsi_set_reg_base(i, para->reg_base[DISP_MOD_DSI0 + i]);
#endif

	/*
	 * The stock loader's boot logo leaves the whole display path - the DE2 mixer, the
	 * TCON scan, the DSI instruction engine and the DPHY lanes - RUNNING mid-frame. The
	 * driver then programs its configuration over live state machines and the video
	 * freezes at a random line with no VBLK interrupt ever again (the FEL path, where our
	 * U-Boot shows no logo, starts from a powered-off pipeline and works). Force the
	 * control registers to the power-on values the FEL path shows at this very moment:
	 * engines stopped, IRQ flags cleared - exactly the state this driver was validated
	 * against.
	 */
	{
		void __iomem *detop = ioremap(0x01000000, 0x1000);
		void __iomem *de = ioremap(0x01100000, 0x1000);
		void __iomem *tcon = ioremap(0x01c71000, 0x1000);
		void __iomem *dsi = ioremap(0x01ca0000, 0x1000);
		void __iomem *dphy = ioremap(0x01ca1000, 0x1000);

		if (detop) {
			writel(0, detop + 0x00);	/* MOD */
			writel(0, detop + 0x04);	/* GATE */
			writel(0, detop + 0x08);	/* RESET */
			iounmap(detop);
		}
		if (de) {
			writel(0, de + 0x00);	/* GLB_CTL: mixer off */
			iounmap(de);
		}
		if (tcon) {
			writel(0, tcon + 0x00);	/* GCTL: scan off */
			writel(0, tcon + 0x40);	/* CTL */
			writel(0, tcon + 0x44);	/* DCLK */
			iounmap(tcon);
		}
		if (dsi) {
			writel(0, dsi + 0x00);	/* CTL: instruction engine off */
			writel(0xffff0000, dsi + 0x04);	/* GINT0: W1C flags, enables off */
			writel(0, dsi + 0x10);	/* BASIC_CTL0 */
			iounmap(dsi);
		}
		if (dphy) {
			writel(0, dphy + 0x00);	/* GCTL: lanes off */
			iounmap(dphy);
		}
	}

	if (1 == para->boot_info.sync) {
		u32 disp = para->boot_info.disp;
		u32 tcon_id;
		struct disp_video_timings tt;

		memset(&tt, 0, sizeof(struct disp_video_timings));
#if defined(HAVE_DEVICE_COMMON_MODULE)
		al_priv.tcon_id[disp] = tcon_get_attach_by_de_index(disp);
#else
		al_priv.tcon_id[disp] = de_rtmx_get_mux(disp);
#endif
		tcon_id = al_priv.tcon_id[disp];

		/*
		 * should take care about this,
		 * extend display treated as a LCD OUTPUT
		 */
		al_priv.output_type[tcon_id] = para->boot_info.type;
		al_priv.output_mode[tcon_id] = para->boot_info.mode;
		al_priv.tcon_type[tcon_id] = 0;
#if defined(SUPPORT_HDMI)
		al_priv.tcon_type[tcon_id] =
		    (DISP_OUTPUT_TYPE_HDMI == para->boot_info.type) ?
		    1 : al_priv.tcon_type[tcon_id];
#endif
#if defined(SUPPORT_TV)
		al_priv.tcon_type[tcon_id] =
		    (DISP_OUTPUT_TYPE_TV == para->boot_info.type) ?
		    1 : al_priv.tcon_type[tcon_id];
#endif

#if defined(SUPPORT_VGA)
		al_priv.tcon_type[tcon_id] =
		    (DISP_OUTPUT_TYPE_VGA == para->boot_info.type) ?
		    1 : al_priv.tcon_type[tcon_id];
#endif

		de_rtmx_sync_hw(disp);
		de_rtmx_get_display_size(disp, &al_priv.disp_size[disp].width,
					 &al_priv.disp_size[disp].height);

		al_priv.output_fps[tcon_id] = 60;
		de_update_device_fps(disp, al_priv.output_fps[tcon_id]);
	}

	return 0;
}

int disp_al_get_fb_info(unsigned int sel, struct disp_layer_info *info)
{
	return 0;
}

int disp_al_get_display_size(unsigned int screen_id, unsigned int *width,
			     unsigned int *height)
{
	*width = al_priv.disp_size[screen_id].width;
	*height = al_priv.disp_size[screen_id].height;

	return 0;
}
