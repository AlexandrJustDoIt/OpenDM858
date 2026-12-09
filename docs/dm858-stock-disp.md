# Стоковая конфигурация дисплея DM858 (из живого DTB)

Источник истины по панели/тактам/GPIO — это живой DTB стокового Android-ядра (BSP 3.10).
Ниже — извлечённые факты и метод их получения.

## Как вытащить живой DTB

Ядро BSP не экспортирует `/proc/device-tree` (CONFIG_PROC_DEVICETREE=n), но само DTB
остаётся в DRAM. U-Boot генерирует его из fex на лету (`update dtb dram`), кладёт по
`CONFIG_SUNXI_FDT_ADDR`, а ядро резервирует регион через memblock.

1. Адрес DTB: `cat /d/memblock/reserved` — регион вида `0x44000000..0x44018eff` (~100 КБ),
   в начале лежит FDT magic `0xd00dfeed`.
2. `/dev/mem` закрыт (STRICT_DEVMEM), читаем через BSP-дампер `/sys/class/sunxi_dump/dump`:
   - `echo "0x<addr>,0x<end>" > /sys/class/sunxi_dump/dump; cat /sys/class/sunxi_dump/dump`
   - вывод текстовый, по 4 слова/строка, за раз ≤ PAGE_SIZE (~1 КБ полезных).
   - **Важно:** в стоковом mksh `printf "%x"` сломан и уводит дампер в ошибку — генерировать
     команды `echo '0x..,0x..'` надо на хосте и скармливать одной `adb shell`-строкой.
3. Склеить слова в бинарь, `dtc -I dtb -O dts`. Готовый скрипт: `/tmp/opencode/collect-live.sh`
   (выкачивает DTB + CCU/PIO/PWM/TCON0/DSI/DPHY + debugfs).

## Стоковый узел lcd0 (точные значения)

```
lcd_driver_name = "default_lcd";      // у ядра LCD_panel_init ПУСТ → DCS-init ядро не шлёт
lcd_if          = 4 (DSI);  lcd_dsi_if = 0 (video mode);  lcd_dsi_lane = 4;  lcd_dsi_format = 0 (RGB888)
lcd_x/y         = 1024 x 600
lcd_dclk_freq   = 68 MHz
lcd_hbp=160 lcd_ht=1344 lcd_hspw=10
lcd_vbp=23  lcd_vt=635  lcd_vspw=1
lcd_pwm_used=1 lcd_pwm_ch=0 lcd_pwm_freq=25000 lcd_pwm_pol=0 lcd_pwm_max_limit=100
lcd_bl_en   = ПУСТО            // нет отдельной линии enable подсветки
lcd_power   = ПУСТО            // нет отдельной линии питания панели
lcd_gpio_0  = PA16, out, data=1
lcd_gpio_1  = PA17, out, data=1
lcd_switch  = PI5,  out, data=1
boot_disp = 0x10a;  screen0_output_type=1 (LCD), screen0_output_mode=4 (DSI)
fb0_format=9, fb0 1024x600
```

Вывод: тайминги уже совпадают с нашими. Не хватает драйва линий PA16/PA17/PI5 (у стока они в 1).

**Важно (уточнено):** `default_lcd` — это заглушка с ПУСТОЙ `LCD_panel_init`, т.е. ядро
init-последовательность панели НЕ отправляет. В стоке панель поднимает загрузчик (boot0/U-Boot)
до передачи управления ядру — поэтому виден BOOTLOGO.BMP. При цепочной загрузке через FEL
загрузчик не выполняется, панель остаётся в sleep (подсветка горит, изображения нет). Значит
последовательность надо слать из Linux: её шлёт драйвер панели (`patches/0002-panel-jd9365.patch`) — та же
таблица регистров, что у стокового загрузчика (Rigol U-Boot), см. [dm858-display.md](dm858-display.md).

## GPIO (живой дамп PIO)

- `PA_CFG2 = 0x00000011` → PA16/PA17 = выходы; `PA_DAT = 0x00034000` → PA14/PA16/PA17 = 1.
- `PB_CFG0 = 0x77777322` → PB2 mux=3 = PWM0 (подсветка).
- `PI5` в живом — вход, читается 1 (внешняя подтяжка); lcd_switch не используется BSP-кодом.

## Тактовое дерево (живое)

```
pll_video0 297 MHz ─┬─ mipidsi 148.5 MHz (= /2)   <- DSI
                    ├─ tcon_top 297 MHz
                    └─ pll_mipi 408.375 MHz ─ tcon0 408.375 MHz
```

Живые CCU:
- `0x040 (pll-mipi)  = 0x80C00A1F` (ON, 408.375 MHz)
- `0x110 (tcon-lcd0) = 0x84000000` (enable, mux=4 = pll-mipi)
- `0x104 (de)        = 0x81000000`; `0x60/0x64 gates = 0xFEA24462 / 0x44101000`
- `0x2c0/0x2c4 resets= 0xFEA24462 / 0x44101000`

**Критично:** если родитель tcon-lcd0 = pll-video0 (mux 0, дефолт mainline), запрос 408 МГц для TCON
загонит pll-video0 в 408 МГц и сломает общий pll-video0, нужный DSI/tcon_top на 297 МГц. Поэтому в DTS
родитель tcon-lcd0 переключён на pll-mipi (`assigned-clock-parents`), как в стоке, а
`patches/0016-r40-tcon-lcd-keep-parent.patch` не даёт драйверу тактов сменить его обратно.

## Живые регистры (эталон для diff, снято 2026-11-18)

DE2 (glb микшера0 = база DE 0x01000000 + 0x100000):
```
0x01100000 GLB_CTL    0x00001001   rt_en=1, rtwb_port=1
0x01100004 GLB_STATUS 0x00000010   busy_status=1  <- микшер сканирует
0x01100008 GLB_DBUFF  0x00000000
0x0110000c GLB_SIZE   0x025703ff   1024x600
```

TCON0 (0x01c71000):
```
0x00 GCTL      0x80000000
0x04 GINT0     0x00000a00   IRQ-флаги 9/11 (VSYNC/TRIF)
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
0x164 TRI1     0x01080257   block_current_num=0x108=264  <- счётчик ИДЁТ
0x168 TRI2     0x4a85000a   start_delay=0x4a85=19077
```
BASIC1/2/3 = 0 ⇒ сток тоже в режиме `tcon0_cfg_mode_tri`, не `auto`.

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

TCON-TOP (0x01c70000): всё 0, кроме `0x20 GATE_SRC = 0x00010000`.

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

## Подсветка

- Только PWM0/PB2 (25 кГц, полярность 0). `lcd_bl_en` пуст → enable подсветки прошит аппаратно.
- В стоке тоже `pwm device hdl is NULL` (legacy `pwm_request` не работает и там), подсветка идёт
  отдельным путём. У нас — mainline `pwm-backlight` на PWM0 (без enable-gpios).
