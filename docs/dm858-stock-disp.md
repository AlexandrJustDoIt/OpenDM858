# Stock DM858 display configuration (from the live DTB)

The source of truth for the panel, clocks and GPIO is the live DTB of the stock Android kernel (BSP 3.10).
Below are the extracted facts and the method used to get them.

## How to extract the live DTB

The BSP kernel does not export `/proc/device-tree` (CONFIG_PROC_DEVICETREE=n), but the DTB itself
stays in DRAM. U-Boot generates it from the fex on the fly (`update dtb dram`), places it at
`CONFIG_SUNXI_FDT_ADDR`, and the kernel reserves the region via memblock.

1. DTB address: `cat /d/memblock/reserved` - a region like `0x44000000..0x44018eff` (~100 KB),
   with the FDT magic `0xd00dfeed` at its start.
2. `/dev/mem` is closed (STRICT_DEVMEM), so read through the BSP dumper `/sys/class/sunxi_dump/dump`:
   - `echo "0x<addr>,0x<end>" > /sys/class/sunxi_dump/dump; cat /sys/class/sunxi_dump/dump`
   - the output is text, 4 words per line, at most PAGE_SIZE per read (~1 KB of useful data).
   - **Important:** in the stock mksh `printf "%x"` is broken and makes the dumper fail - generate
     the `echo '0x..,0x..'` commands on the host and feed them in a single `adb shell` line.
3. Join the words into a binary, then run `dtc -I dtb -O dts`. Ready-made script: `/tmp/opencode/collect-live.sh`
   (pulls the DTB + CCU/PIO/PWM/TCON0/DSI/DPHY + debugfs).

## Stock lcd0 node (exact values)

```
lcd_driver_name = "default_lcd";      // the kernel's LCD_panel_init is EMPTY -> the kernel sends no DCS init
lcd_if          = 4 (DSI);  lcd_dsi_if = 0 (video mode);  lcd_dsi_lane = 4;  lcd_dsi_format = 0 (RGB888)
lcd_x/y         = 1024 x 600
lcd_dclk_freq   = 68 MHz
lcd_hbp=160 lcd_ht=1344 lcd_hspw=10
lcd_vbp=23  lcd_vt=635  lcd_vspw=1
lcd_pwm_used=1 lcd_pwm_ch=0 lcd_pwm_freq=25000 lcd_pwm_pol=0 lcd_pwm_max_limit=100
lcd_bl_en   = EMPTY            // no separate backlight enable line
lcd_power   = EMPTY            // no separate panel power line
lcd_gpio_0  = PA16, out, data=1
lcd_gpio_1  = PA17, out, data=1
lcd_switch  = PI5,  out, data=1
boot_disp = 0x10a;  screen0_output_type=1 (LCD), screen0_output_mode=4 (DSI)
fb0_format=9, fb0 1024x600
```

Conclusion: the timings already match ours. What is missing is driving the PA16/PA17/PI5 lines (the stock sets them to 1).

**Important (clarified):** `default_lcd` is a stub with an EMPTY `LCD_panel_init`, i.e. the kernel
does NOT send the panel init sequence. In the stock system the bootloader (boot0/U-Boot) brings up the panel
before handing control to the kernel - that is why BOOTLOGO.BMP is visible. With chain loading via FEL
the bootloader does not run, and the panel stays in sleep (the backlight is on, there is no image). So the
sequence must be sent from Linux: the panel driver (`patches/0002-panel-jd9365.patch`) sends it - the same
register table as the stock bootloader (Rigol U-Boot), see [dm858-display.md](dm858-display.md).

## GPIO (live PIO dump)

- `PA_CFG2 = 0x00000011` -> PA16/PA17 = outputs; `PA_DAT = 0x00034000` -> PA14/PA16/PA17 = 1.
- `PB_CFG0 = 0x77777322` -> PB2 mux=3 = PWM0 (backlight).
- `PI5` is an input in the live system and reads 1 (external pull-up); lcd_switch is not used by the BSP code.

## Clock tree (live)

```
pll_video0 297 MHz ─┬─ mipidsi 148.5 MHz (= /2)   <- DSI
                    ├─ tcon_top 297 MHz
                    └─ pll_mipi 408.375 MHz ─ tcon0 408.375 MHz
```

Live CCU:
- `0x040 (pll-mipi)  = 0x80C00A1F` (ON, 408.375 MHz)
- `0x110 (tcon-lcd0) = 0x84000000` (enable, mux=4 = pll-mipi)
- `0x104 (de)        = 0x81000000`; `0x60/0x64 gates = 0xFEA24462 / 0x44101000`
- `0x2c0/0x2c4 resets= 0xFEA24462 / 0x44101000`

**Critical:** if the parent of tcon-lcd0 is pll-video0 (mux 0, the mainline default), a 408 MHz request for TCON
drives pll-video0 to 408 MHz and breaks the shared pll-video0, which DSI/tcon_top need at 297 MHz. So in the DTS
the parent of tcon-lcd0 is switched to pll-mipi (`assigned-clock-parents`), as in the stock, and
`patches/0016-r40-tcon-lcd-keep-parent.patch` stops the clock driver from switching it back.

## Live registers (reference for diff, captured 2026-11-18)

DE2 (mixer0 glb = DE base 0x01000000 + 0x100000):
```
0x01100000 GLB_CTL    0x00001001   rt_en=1, rtwb_port=1
0x01100004 GLB_STATUS 0x00000010   busy_status=1  <- the mixer is scanning
0x01100008 GLB_DBUFF  0x00000000
0x0110000c GLB_SIZE   0x025703ff   1024x600
```

TCON0 (0x01c71000):
```
0x00 GCTL      0x80000000
0x04 GINT0     0x00000a00   IRQ flags 9/11 (VSYNC/TRIF)
0x40 CTL       0x81000000   tcon0_en=1, tcon0_if=1 (CPU/tri)
0x44 DCLK      0xf0000004
0x48 BASIC0    0x03ff0257
0x4c BASIC1    0
0x50 BASIC2    0
0x54 BASIC3    0
0x60 CPU_IF    0x10000005
0x8c IO_TRI    0xe0000000
0xb0           0x00010001
0xf4           0xffffffff
0xf8           0x00000008
0xfc           0x20004000
0x160 TRI0     0x03b803ff
0x164 TRI1     0x01080257   block_current_num=0x108=264  <- the counter IS RUNNING
0x168 TRI2     0x4a85000a   start_delay=0x4a85=19077
```
BASIC1/2/3 = 0 => the stock is also in `tcon0_cfg_mode_tri` mode, not `auto`.

DPHY (0x01ca1000):
```
0x00 GCTL      0x00000031
0x04 TX_CTL    0x10000000
0x10 TX_TIME0  0x0a06000e
0x14           0x0a033207
0x18           0x0000001e
0x4c ANA0      0x9f007f00
0x50           0x97000000
0x54           0x0f000012
0x58           0xff040000
0x5c ANA4      0x01f01555
```

TCON-TOP (0x01c70000): everything is 0, except `0x20 GATE_SRC = 0x00010000`.

CCU:
```
0x040 pll-mipi    0x80c00a1f
0x048 pll-de      0x83006207   gate=1, frac_en=1, frac_sel=1 -> 297 MHz
0x04c pll-ddr1    0x80002700
0x060 bus gate0   0xfea24462
0x064 bus gate1   0x44101000
0x104 DE          0x81000000   mux=1 (pll-de), div=0
0x110 tcon-lcd0   0x84000000   mux=4 (pll-mipi)
0x168 dsi-dphy    0x00008001
0x2c0/0x2c4 reset 0xfea24462 / 0x44101000
```

## Backlight

- Only PWM0/PB2 (25 kHz, polarity 0). `lcd_bl_en` is empty -> the backlight enable is hardwired.
- In the stock, `pwm device hdl is NULL` also appears (legacy `pwm_request` does not work there either); the backlight goes
  through a separate path. Ours uses the mainline `pwm-backlight` on PWM0 (without enable-gpios).
