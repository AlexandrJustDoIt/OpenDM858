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
lcd_driver_name = "default_lcd";      // DCS-init НЕ нужен, init пустой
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

Вывод: панель — стоковый `default_lcd`, тайминги уже совпадают с нашими. Не хватает
драйва линий PA16/PA17/PI5 (у стока они в 1).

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

**Критично:** disp2-драйвер ставит только *частоту* родителя tcon-lcd0 (`clk_set_rate(parent, 408МГц)`),
а не самого родителя. Если родитель = pll-video0 (mux 0, дефолт mainline), драйвер загонит pll-video0
в 408 МГц и сломает общий pll-video0, нужный DSI/tcon_top на 297 МГц. Поэтому в DTS родитель
tcon-lcd0 переключён на pll-mipi (`assigned-clock-parents`), как в стоке.

## Подсветка

- Только PWM0/PB2 (25 кГц, полярность 0). `lcd_bl_en` пуст → enable подсветки прошит аппаратно.
- В стоке тоже `pwm device hdl is NULL` (legacy `pwm_request` не работает и там), подсветка идёт
  отдельным путём. У нас — mainline `pwm-backlight` на PWM0 (без enable-gpios).
