# disp2 (BSP) driver for the R40 (sun8iw11), LCD/DSI only.
obj-$(CONFIG_DISP2_SUNXI) += disp.o

disp-objs :=  dev_disp.o dev_fb.o dev_disp_debugfs.o
disp-objs += disp_sys_intf.o
disp-objs += de/disp_display.o de/disp_features.o de/disp_device.o de/disp_lcd.o de/disp_manager.o de/disp_private.o
disp-objs += de/disp_smart_backlight.o de/disp_enhance.o de/disp_capture.o
disp-objs += lcd/panels.o lcd/lcd_source.o lcd/default_panel.o lcd/jd9365_dm858.o

# lowlevel_v2x (R40/sun8iw11 DE2.x display engine lowlevel)
mydir = de/lowlevel_v2x
disp-objs += $(mydir)/de_fcc.o $(mydir)/de_gsu.o $(mydir)/de_hal.o $(mydir)/disp_al.o \
		$(mydir)/de_peak.o $(mydir)/de_rtmx.o $(mydir)/de_scaler_table.o \
		$(mydir)/de_vep_table.o $(mydir)/de_vsu.o $(mydir)/de_feat.o \
		$(mydir)/de_lcd.o $(mydir)/de_lti.o $(mydir)/de_fce.o \
		$(mydir)/de_ase.o $(mydir)/de_bws.o $(mydir)/de_enhance.o \
		$(mydir)/de_smbl.o $(mydir)/de_ccsc.o $(mydir)/de_dcsc.o \
		$(mydir)/de_wb.o $(mydir)/de_dsi.o $(mydir)/de_clock.o

# fbcon calls fb_fillrect/fb_copyarea/fb_imageblit unconditionally (bit_clear,
# bit_bmove, bit_putcs, bit_clear_margins and the software cursor in
# soft_cursor).  The BSP guards those ops behind CONFIG_FB_CONSOLE_SUNXI, but
# the port has no Kconfig entry for it, so dispfb_ops ended up with NULL blit
# ops and fbcon crashed the moment it took over the console.  Enable the cfb
# software helpers; they are built as modules and loaded before disp.ko.
ccflags-y += -DCONFIG_FB_CONSOLE_SUNXI
ccflags-y += -DCONFIG_ARCH_SUN8IW11
ccflags-y += -I$(srctree)/drivers/video/fbdev/sunxi/disp
ccflags-y += -I$(srctree)/drivers/video/fbdev/sunxi/disp/de
ccflags-y += -I$(srctree)/drivers/video/fbdev/sunxi/disp/de/lowlevel_v2x
