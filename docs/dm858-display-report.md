# DM858: вывод на MIPI-DSI панель (mainline Linux 6.12 через FEL)

## Objective
- Довести вывод на MIPI-DSI панель DM858 (Allwinner A40i/R40, 7" 1024×600, контроллер Jadard JD9365) в mainline Linux 6.12.115 через FEL/UART, ведя изменения в git.
- Изображение появлялось на ~1 с и пропадало — **устранено** (см. ниже).
- Пользователь хочет видеть лог загрузки ядра на экране (как в OOS) и запускать UI счётчика (`meter`/`opendm858`) вместо Android.

## Requirements
- Загрузка только через FEL, eMMC не прошивать; чтение разделов/регистров eMMC через adb разрешено.
- Диагностика через UART0 (`/dev/ttyUSB0`, 115200); UART-лог читать сразу по мере поступления.
- Не фейковать измерения/оборудование; U-Boot 2026.10, ARMv7.
- В `OpenDM858` держать только нужное для сборки, без мусора.
- Разрешено самостоятельно подключаться к UART/FEL (включая `adb reboot efex`) и возвращать Android (USB-reset).
- Периодически коммитить в git; комментарии/пояснения и ответы — по-русски.
- Разрешено параллельно подключаться к живому мультиметру.

## Decisions
- Основной путь — портированный Allwinner **disp2 fbdev** (`disp.ko`); mainline DRM/sun4i отключён в DTS (патч 0002 оставлен как альтернатива). В OOS для сравнения — mainline DRM (`ui/src/drm.rs`), но это другой SoC (RK3399).
- Панель — **JD9365 1024×600** (та же, что DHO900 в OOS); `lt070me05000` — не наша панель.
- Подсветка — PWM0 (`0x01c23400`, канал 0, PB2 mux=3), mainline `pwm-backlight`; disp2-путь PWM даёт `pwm device hdl is NULL` (норма). Подсветка яркая — тусклость/размытие её НЕ причина.
- DSI-режим: **burst** (`lcd_dsi_if=2`), как в OOS (`MIPI_DSI_MODE_VIDEO_BURST`). Был non-burst (`0`) — на нём DSI вставал на HSC.
- Kernel cmdline задаёт U-Boot `CONFIG_BOOTARGS` (не DTB `chosen/bootargs`); `console=tty0` включён (лог на панели через fbcon).
- `meter`/`opendm858` рисует во fb через **mmap** (у disp2 нет `fb_write`), запускается как PID 1 вместо ребута в Android.

## Work State

### Completed (ключевые фиксы)
1. **Резкость (была размытость/мутность) — ВЫЛЕЧЕНА.** Корень: `lcd_clk_config` (disp_lcd.c:880) запрашивал `pll-mipi = lcd_dclk_freq(68) × dsi_div(6) = 408 МГц`, а панели нужно **198 МГц** (сток `0x80c00a1f`). В формуле `dsi_div` (24бит/4 lane = 6) использовался как множитель, хотя делитель пиксельного такта другой (`dclk_div=4`) → частота вдвое выше. Фикс: `disp_al_lcd_enable` принудительно пишет **`pll-video0 = 0x83006207` (297 МГц) и `pll-mipi = 0x80c00a1f` (198 МГц)** — ровно как стоковый загрузчик. Подтверждено: `PLL_MIPI` держится стоковым, картинка чёткая.
2. **Гашение через ~1 с — УСТРАНЕНО.** Корень: TCON в **tri-режиме** требует запуска каждого кадра (`tcon0_tri_start`) по VBLK-прерыванию; этот триггер был выключен (иначе вис). Без него TCON отдаёт один кадр и встаёт → панель гаснет (DSI при этом работает, fb цел — гасит именно вывод). Фикс: **по-кадровый `tcon0_tri_start`** (только TCON, **без** `dsi_tri_start` — перезапуск DSI даёт обратную связь `dsi_start→VBLK→триггер` и штормит IRQ → зависание); VBLK-IRQ включается **после** настройки DSI (иначе гонка и зависание); `dsi_irq_query` корректно **очищает** флаг (был `|=` вместо `&=~`). Подтверждено: meter остаётся на экране, не гаснет.
3. **DSI переведён в burst** (`lcd_dsi_if=2`, как OOS). Раньше на non-burst DSI застревал на HSC (`DEBUG_INST=0x2`); теперь держит HSD-цикл (`DEBUG_INST=0x3`).
4. **`display-on` (0x29) перенесён после старта видео** (init → видео → display-on → подсветка) — штатный DSI-порядок (как в OOS через mainline DRM).
5. **`meter` (opendm858) запускается** как PID 1, рисует на `/dev/fb0` через mmap, пишет в **оба** буфера двойного буфера. Показания/меню отрисовываются чётко.
6. **`loader`** запускает meter вместо ребута в Android; диагностический monitor (счёт ненулевых байтов fb) подтвердил: **память fb не очищается** (гасит вывод, не контент).
7. Гипотеза «fbcon затирает текст» подтверждена; `console=tty0` включён (лог на панели).

### Active (осталось — вывод неверный)
- **Meter показывается в 4 вертикальных полосах (4 UI).** Картинка чёткая и не гаснет, но тайлится. Корень найден: **размер слоя DE (`UI0 SIZE0`) вычисляется в 0** → DE тайлит кадр вместо 1:1. Цепочка: `de_rtmx_calc_chnrect` кладёт `layer[i].w/h = crop[i].w/h`; `crop` считает `de_gsu_calc_scaler_para` из `crop64` как `crop.w >> 32` (целая часть 64-бит fixed-point). А путь `sunxi_fb_set_par` (dev_fb.c:677) ставил crop **обычным целым** (`var->xres`), без `<< 32` → `crop.w >> 32 = 0` → слой 0. Путь `pan_display` (dev_fb.c:591) ставил корректно (`<< 32`). **Сделано (не проверено):** привёл `set_par` к формату `<< 32` (как `pan_display`).

### Blocked
- После FEL-загрузки прибор остаётся в нашем ядре; adb недоступен до ручной перезагрузки. `fel-cycle.sh` не возвращает Android автоматически (loader теперь сам ребутится, частично решено).

## Next Move
1. **Проверить фикс 4 полос** (crop `<< 32` в `set_par`) — загрузить, meter должен быть одним UI на весь экран. Это финальный шаг к готовому экрану счётчика.
2. Если полосы ушли — закоммитить/запушить, обновить `docs/`.
3. Добить: авто-возврат Android в `fel-cycle.sh`; ранний вывод лога (решить, оставлять ли `console=tty0` для UI — сейчас fbcon делит fb с meter).
4. Причина долгого старта подсветки — в разделах eMMC (boot), не в BSP (отдельный вопрос).

## Relevant Files
- `kernel/sunxi/disp2-src/disp/de/lowlevel_v2x/disp_al.c` — PLL-фикс (`disp_al_lcd_enable`), триггер кадра (`disp_al_lcd_tri_start` → только `tcon0_tri_start`), маппинг IRQ (CNTR/TRIF→VBLK).
- `kernel/sunxi/disp2-src/disp/de/lowlevel_v2x/de_dsi.c` — `dsi_irq_query` (очистка флага `&=~`), `dsi_open` (VBLK-IRQ после настройки).
- `kernel/sunxi/disp2-src/disp/de/disp_lcd.c` — `lcd_clk_config` (источник 408 МГц; формула `dclk_rate × dsi_div`).
- `kernel/sunxi/disp2-src/disp/dev_fb.c` — crop кадра (fixed-point `<< 32`), `display_fb_request`, `sunxi_fb_set_par`, `sunxi_fb_pan_display`.
- `kernel/sunxi/disp2-src/disp/lcd/jd9365_dm858.c` — init-последовательность JD9365, `LCD_open_flow` (display-on после видео).
- `kernel/sunxi/disp2-src/disp/de/lowlevel_v2x/de_rtmx.c` — `de_rtmx_calc_chnrect` (размер слоя = crop), `de_rtmx_set_lay_cfg` (lay_size = w-1,h-1).
- `kernel/sunxi/disp2-src/disp/de/lowlevel_v2x/de_gsu.c` — `de_gsu_calc_scaler_para` (crop_fix = `crop.w >> 32`).
- `kernel/sunxi/loader.c` — `/init`: загрузка модулей + exec `opendm858`.
- `meter/src/main.rs` — `present()` через mmap (оба буфера); `meter/.cargo/config.toml` — ARM-линкер.
- `kernel/sunxi/dts/sun8i-r40-rigol-dm858.dts` — `lcd_dsi_if=2` (burst), timing, backlight.
- `kernel/sunxi/patches/0008-dm858-regdump.patch` — точечный дампер регистров (DM858REG).

## Important Context
- Регистры: DE_TOP=0x01000000, DE_GLB=0x01100000, DE_APB=0x01101000, UI ch0/1/2=0x01103000/4000/5000, TCON0 0x01c71000, DSI 0x01ca0000, DPHY 0x01ca1000, CCU 0x01c20000.
- UI-слой DE2 (0x20 байт/слой): +0x00 attr, **+0x04 size (lay_size=w-1,h-1)**, +0x08 coor, +0x0c pitch, +0x10 laddr, +0x18 fcolor; канал: +0x88 ovl_size. `ATTR0=0xff000903` (en=1,fmt=8), `CH_SIZE=0x025703ff` (1024×600), `PITCH0=0xc00`, `LADDR0=0xbf100000`.
- **Ключевые расхождения со стоком (все починены):** `PLL_MIPI` 0x90c00b16 (544 МГц) vs сток 0x80c00a1f (198 МГц) — источник размытости; `DSI DEBUG_INST` застревал 0x2 (HSC) vs работает 0x3 (HSD) — источник гашения; `dsi_irq_query` не очищал флаг.
- **Такты (сток):** `pll-video0=0x83006207` (297 МГц, frac), `pll-mipi=0x80c00a1f` (N10·K1/M15 = 198 МГц от pll-video0), `DCLK=0xf0000004`, `tcon_div=6`, `dclk_div=4`. Формула disp2 (`lcd_dclk_freq=68 × dsi_div=6 = 408`) даёт pll-mipi вдвое больше нужного (198).
- **OOS (референс):** `dsi,flags = MIPI_DSI_MODE_VIDEO_BURST | VIDEO_NO_HBP | NO_EOT_PACKET | LPM`, `clock-frequency=68MHz`, init через `panel-init-sequence`; вывод через mainline DRM (`ui/src/drm.rs`). Наши расхождения: у нас был non-burst, есть HBP=160 (у OOS NO_HBP) — но timing DM858 (hbp=160,ht=1344) взят из стока и корректен для DM858.
- **Мутность Android = НЕ панель.** meter рисуется чётким → панель/гамма в порядке; «выцветлость» была особенностью контента/рендера Android. Полное обесточивание снимало «залипшее» состояние панели (наш вывод оставлял её мутной до power-off).
- Сборка: `build-fast.sh` (Docker `opendm858-kbuild-sunxi`, RESET + `patches/*.patch` + копия `disp2-src`, затем `initramfs.sh`). Метер: `cargo build --release --target armv7-unknown-linux-musleabihf` (`.cargo/config.toml` → `arm-linux-gnueabihf-gcc`). U-Boot: `uboot/build.sh`.
- Git: автор `AlexandrJustDoIt <AlexandrJustDoIt@users.noreply.github.com>`, remote `origin=git@github.com:AlexandrJustDoIt/OpenDM858.git`, всё запушено.
- Устройство: adb TCP `192.168.50.147:55555` (offline лечится `adb disconnect + kill-server + start-server + connect`), FEL `1f3a:efe8`, Android `1ab1:210a`; `sunxi-fel` в `kernel/sunxi/.fel-tool/`.
- Внимание: `pkill -f "fel-cycle.sh"` убивает собственную команду — использовать `pkill -f "[f]el-cycle"`.
- HEIC-фото читаются через `pillow-heif` (поставлен) — `/tmp/opencode/img2414.png`.
