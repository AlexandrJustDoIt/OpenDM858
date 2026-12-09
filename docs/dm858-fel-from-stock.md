# Запуск и загрузка OpenDM858 через FEL из стока (DM858)

Инструкция для репозитория OpenDM858: сборка userspace/initramfs и загрузка Linux 6.12 + `opendm858` в RAM через Allwinner FEL **из стокового Android** на Rigol DM858 (A40i/R40).

**Важно:** FEL-загрузка ничего не пишет в eMMC; питание/перезагрузка возвращает стоковую систему. Все действия — на свой риск, с учётом аппаратных ограничений (актуирование 595 по умолчанию выключено, диапазоны **10A / current range 6** и **Ω 2WR range 6** всегда запрещены).

## 1. Что нужно на хосте
- Linux-хост с USB-доступом к прибору.
- Репозиторий OpenDM858 (актуальная ветка `main`).
- Инструменты:
  - `adb` (Android platform-tools) — для входа в FEL из стока (`reboot efex`).
  - `lsusb`, `python3`, `docker` — для `kernel/sunxi/fel-boot.sh` / `kernel/sunxi/fel-cycle.sh` (при первом запуске подготавливается/собирается `sunxi-fel`; в репозитории может быть готовый `kernel/sunxi/.fel-tool/sunxi-fel`).
  - UART-адаптер на консоль SoC (обычно `/dev/ttyUSB0`, CH340, 115200 8N1) — для лога/отладки (`kernel/sunxi/uart-capture.sh`).
  - Для пересборки userspace/initramfs: Rust target `armv7-unknown-linux-musleabihf`, `arm-linux-gnueabihf-gcc`, `python3` (см. `kernel/sunxi/initramfs.sh`).
  - Для пересборки ядра/модулей: `docker` и скрипты `kernel/sunxi/build.sh` / `kernel/sunxi/build-fast.sh`.
- Права на USB/UART (udev или запуск с нужными правами). FEL использует USB-устройство `1f3a:efe8`.

## 2. Состояния USB-устройства (как отличать)

Проверка:
```bash
lsusb | grep -E '1ab1|1f3a'
```

| USB ID | Состояние | Что делать |
|---|---|---|
| `1ab1:210a` Rigol Technologies DM858 | Стоковый Android работает | Подключиться по ADB и отправить в FEL (`reboot efex`) или войти в FEL аппаратно |
| `1f3a:efe8` Allwinner FEL | Режим FEL (загрузчик SoC по USB) | Можно сразу выполнять `fel-boot.sh` |
| Нет обоих | Нет связи/выключен/перезагружается/проблема с кабелем | Проверить кабель, питание, UART, повторить |

Power-cycle из FEL/кастомной загрузки возвращает прибор в сток.

## 3. Сборка (перед загрузкой)

### 3.1 Userspace (`opendm858`, `opendm858-dmmd`) для ARM
Из корня репозитория:
```bash
cd meter && cargo build --release --target armv7-unknown-linux-musleabihf
cd ../dmmd && cargo build --release --target armv7-unknown-linux-musleabihf
```
Артефакты:
- `meter/target/armv7-unknown-linux-musleabihf/release/opendm858`
- `dmmd/target/armv7-unknown-linux-musleabihf/release/opendm858-dmmd`

### 3.2 Initramfs (обязательно после изменения `opendm858`/rcS)
`fel-boot.sh` загружает initramfs, в котором лежат `opendm858` и модули дисплея (из `out/base/modules.tar.gz`). Если initramfs старее собранных модулей, `fel-boot.sh` (по умолчанию) откажется запускаться.
```bash
kernel/sunxi/initramfs.sh
# результат: kernel/sunxi/initramfs.cpio.zst (его грузит fel-boot.sh и несёт образ установки) и .cpio.gz
```
Текущий `rcS` в initramfs: поднимает окружение, выставляет PE5 (analog_power), делает passive HY3131-probe, ждёт `/dev/fb0`, затем запускает  
`/opendm858 --live --fb /dev/fb0 --device /dev/spidev0.0 --actuate-hy3131 --actuate-595` (актуирование 595 **on** по умолчанию, аппаратно проверено), если найден spidev. Переопределение/доп. аргументы: `OPEN_DM_EXTRA_ARGS`.

### 3.3 Ядро/DTB/модули (если менялись kernel/patches/dts)
- Первый полный билд (один раз, заполняет docker volume): `kernel/sunxi/build.sh`
- Инкрементальный цикл (пересобирает и обновляет initramfs): `kernel/sunxi/build-fast.sh`

Артефакты по умолчанию: `kernel/sunxi/out/base/zImage`, `kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb`, `kernel/sunxi/out/base/System.map`, модули в `kernel/sunxi/out/base/modules/`.

## 4. Вход в FEL из стока (основной способ — ADB)

### 4.1 Подключение ADB
1. Подключите DM858 по USB к хосту; убедитесь, что прибор в стоке: `lsusb` показывает `1ab1:210a`.
2. Подключите ADB (в скриптах проекта используется сетевой ADB):  
   ```bash
   adb connect 192.168.50.147:55555
   adb devices
   ```  
   Ожидается: `192.168.50.147:55555    device`.
3. Если ADB не поднимается: проверьте, что прибор в стоке, адрес/сеть доступны, ADB-сервер в порядке (`adb kill-server && adb start-server`), и что на приборе включён сетевой ADB. Адрес может отличаться от указанного в `kernel/sunxi/fel-cycle.sh`.

> Примечание: `kernel/sunxi/fel-cycle.sh` жёстко использует `192.168.50.147:55555`. Если IP другой — выполните шаги вручную (см. ниже) или временно адаптируйте скрипт.

### 4.2 Перевод стока в FEL
Из стока по ADB:
```bash
adb -s 192.168.50.147:55555 shell reboot efex
```
Через несколько секунд USB должен смениться на FEL:
```bash
lsusb | grep -E '1ab1|1f3a'
# ожидаемо: 1f3a:efe8 Allwinner ...
```
При необходимости убедитесь, что `sunxi-fel` видит устройство:
```bash
LD_LIBRARY_PATH=kernel/sunxi/.fel-tool kernel/sunxi/.fel-tool/sunxi-fel version
```

### 4.3 Альтернативы (если ADB недоступен)
- Аппаратный вход в FEL/bootloader при включении (если на плате есть соответствующая кнопка/площадка) — зависит от ревизии; без ADB это основной ручной путь. После появления `1f3a:efe8` используйте `fel-boot.sh`.
- Если SoC застрял в «грязной» FEL-сессии после зависшего бута, `fel-cycle.sh` умеет делать USB reset FEL-устройства (через `lsusb`/`USBDEVFS_RESET`) и ждать возврата в Android — но для автоматического повторного `reboot efex` всё равно нужен ADB.

## 5. Загрузка образов по FEL

Необходимые файлы (пути по умолчанию, см. `fel-boot.sh`):  
- `kernel/sunxi/uboot/out/u-boot-sunxi-with-spl.bin`
- `kernel/sunxi/out/base/zImage` (без DTB в хвосте)
- `kernel/sunxi/out/base/sun8i-r40-rigol-dm858.dtb`
- `kernel/sunxi/initramfs.cpio.zst`

Адреса загрузки - стандартная раскладка U-Boot для sunxi, из `kernel/sunxi/layout.env`: U-Boot `0x4a000000`, kernel `0x42000000`, DTB `0x43000000`, uEnv `0x43100000`, initrd `0x43400000`. U-Boot ничего не копирует (`initrd_high`, `fdt_high`): ядро распаковывает архив там, куда его загрузили, как на установленном приборе. `IMG=out/opendm858-boot.img kernel/sunxi/fel-boot.sh` грузит образ установки по адресам из его заголовка.

### 5.1 Вариант A — автоматический цикл (рекомендуется): `fel-cycle.sh`
Делает: ожидание устройства (Android/FEL), при необходимости recovery из stale FEL, `adb connect` + `reboot efex`, ожидание готового FEL, запуск захвата UART, `fel-boot.sh`, стрим/сводка лога.
```bash
# из корня репозитория
kernel/sunxi/fel-cycle.sh /tmp/opencode/uart.log
```
- Требует доступный ADB по `192.168.50.147:55555`, когда устройство в стоке.
- По завершении/простою выведет хвост лога с маркерами (`opendm858 init`, `disp_init finish`, panic/trace и т.д.).

### 5.2 Вариант B — только FEL-загрузка (устройство уже в `1f3a:efe8`)
```bash
kernel/sunxi/fel-boot.sh
```
- Проверит наличие файлов; откажется, если дефолтный initramfs старее `out/base/modules.tar.gz` (защита от загрузки старого драйвера). Переопределения путей: `UBOOT=... ZIMAGE=... DTB=... INITRAMFS=...`.
- Передача выполняется одной сессией `sunxi-fel`: `spl` → `write` kernel/dtb/initrd → `exe` U-Boot.

### 5.3 Подключение по UART

Консоль ядра/пользовательского окружения — **UART0** SoC (на целевой системе `ttyS0`), **115200 8N1**, без аппаратного/программного управления потоком.

#### Аппаратное подключение
- Подключите USB-UART адаптер (например CH340/CP2102/FTDI в режиме **3.3V TTL**) к выводам UART0 консоли на плате DM858: **GND–GND**, RX адаптера → TX платы, TX адаптера → RX платы (перекрестно).
- Уровни — **3.3V TTL**. Не используйте интерфейсы с уровнями RS-232 (±12 В) и не подавайте 5V на входы, если адаптер/плата не рассчитаны на это.
- Точное расположение контактов/тестпойнтов UART0 зависит от ревизии платы; уточняйте по маркировке/схеме/измерениям. Не замыкайте соседние выводы.

#### Устройство на хосте и права
- После подключения адаптер обычно появляется как `/dev/ttyUSB0` (иногда `/dev/ttyUSB1`, `/dev/ttyACM0` и т.д.). Проверка: `dmesg | tail`, `ls /dev/ttyUSB* /dev/ttyACM* 2>/dev/null`.
- Нужны права на последовательный порт (группа `dialout`/`uucp` или правила udev; либо запуск с повышенными правами).

#### Неинтерактивный захват лога
Для записи лога в файл (без интерактивного ввода) используйте скрипт:
```bash
# [секунды] [файл], устройство по умолчанию /dev/ttyUSB0
kernel/sunxi/uart-capture.sh 120 /tmp/opendm858-uart.log
# или с другим портом
UART=/dev/ttyUSB1 kernel/sunxi/uart-capture.sh 120 /tmp/opendm858-uart.log
```
Не запускайте захват и интерактивный терминал одновременно на одном и том же порту.

### 5.4 Интерактивный доступ к shell после загрузки нашего ядра

Для интерактивной работы подключитесь терминальной программой к тому же UART-порту (115200 8N1), **до** или во время загрузки:

```bash
# примеры (выберите установленную утилиту, порт при необходимости замените)
picocom -b 115200 /dev/ttyUSB0          # выход: Ctrl-A, затем Ctrl-X
screen /dev/ttyUSB0 115200              # выход: Ctrl-A, затем k (y)
tio /dev/ttyUSB0 -b 115200
minicom -D /dev/ttyUSB0 -b 115200
python3 -m serial.tools.miniterm /dev/ttyUSB0 115200  # требует pyserial
```

Что ожидать после успешной FEL-загрузки:
- В консоли видны сообщения U-Boot, ядра Linux 6.12 (`console` на UART0) и initramfs (`opendm858 init: ...`).
- В нашем initramfs busybox init запускает `/etc/init.d/rcS`, а затем постоянно перезапускает оболочку на последовательной консоли: `ttyS0::respawn:/bin/sh`.
- После завершения инициализации выводится маркер `opendm858 init: shell available on ttyS0` — на `ttyS0` доступен интерактивный shell (busybox `sh`) для отладки.

Практические замечания:
- `opendm858` (UI на `/dev/fb0`) запускается в фоне, его stdout/stderr направлены в `/dev/ttyS0`, поэтому вывод UI может перемежаться с приглашением/командами. Нажмите Enter, чтобы увидеть приглашение, и вводите команды как обычно.
- Для привычного окружения можно выполнить `. /etc/profile` (PATH, приглашение `dm858#`).
- Полезные команды: `dmesg`, `ls /dev/spidev*`, `lsmod`, `cat /proc/fb`, `ps`, `mount`, а также имеющиеся в initramfs утилиты (`devmem`, `hy3131_tool`, `hy3131_rd`, `opendm858`, `reboot-efex` и т.д.). Учитывайте, что основной экземпляр `opendm858` уже может быть запущен.
- Для перехода в FEL из нашего Linux можно выполнить `reboot efex` (или `reboot fel`): ядро записывает FEL-magic в RTC и перезагружается в режим FEL.
- `fel-cycle.sh` сам открывает UART-лог на время цикла; для ручной интерактивной сессии удобнее использовать `fel-boot.sh` отдельно и держать терминал подключённым к UART.

### 5.5 Подключение по SSH (Ethernet)

После загрузки initramfs поднимает сеть и, если SSH включён в конфигурации OpenDM858, запускает `dropbear` на порту 22 (`opendm858 init: dropbear SSH started (port 22)` в UART-логе).

Параметры по умолчанию (см. `kernel/sunxi/initramfs.sh` / `meter/src/net.rs`):
- **IP:** `192.168.50.147/24` (статика по умолчанию; можно изменить в UI `Utility -> NET`)
- **Порт:** `22`
- **Пользователь:** `root`
- **Пароль:** пустой (dropbear запускается с `-B`, blank-password login разрешён)

Подключение с хоста:
```bash
ssh root@192.168.50.147
```

Если SSH-клиент отказывается от пустого пароля или сначала пробует ключи:
```bash
ssh -o PreferredAuthentications=password -o PubkeyAuthentication=no root@192.168.50.147
```

Примечания:
- Хост должен иметь маршрут в сеть `192.168.50.0/24` (например, IP `192.168.50.x/24` на интерфейсе хоста).
- Host key ed25519 генерируется при загрузке, если его нет в `/etc/dropbear`; при FEL/RAM-загрузке без сохранённого состояния ключ может меняться между загрузками, поэтому SSH-клиент может предупредить о смене ключа.
- SSH можно отключить/включить и настроить сеть в UI `Utility -> NET`; настройки сохраняются в state-файл OpenDM858, если он доступен.

## 6. Что должно произойти после загрузки
- Грузятся U-Boot → kernel (6.12, `-opendm858`) → initramfs `/init` (busybox).
- `rcS`: mount proc/sys/dev(/devtmpfs/debugfs), сброс дисплейного тракта и modprobe модулей дисплея (mainline DRM), `devmem` PE5=HIGH, passive HY3131 probe/scan (если есть `/dev/spidev*`), ожидание `/dev/fb0`, `kdgraphics`, запуск UI.
- На UART: сообщения загрузки, логи `opendm858 init: ...`, маркер `opendm858 init: shell available on ttyS0` и доступный интерактивный shell на `ttyS0` (см. 5.4). На экране (при рабочем display) запускается UI.
- При наличии spidev UI стартует с аппаратным фронтендом (`/dev/spidev0.0`, `actuate-hy3131`, `actuate-595`).
- `opendm858` применяет stock-конфигурации HY3131+595 (по реализованной логике) при выборе режимов/диапазонов. Кнопка **Utility → Read AD** читает сырые AD1/AD2/RAW.
- Декодированные измерения (`read`/`:READ?`) могут быть недоступны (`NotImplemented`) — это ожидаемое ограничение текущей реализации; конфиг-применение и raw AD при этом работают.

## 7. Типовые проблемы
- **`adb devices` пусто / `Connection refused` к `192.168.50.147:55555`**: нет связи с ADB прибора; `fel-cycle.sh` не сможет сделать `reboot efex`. Подключите ADB к правильному адресу/транспорту или войдите в FEL аппаратно, затем `fel-boot.sh`.
- **`no usable FEL` / stale FEL**: устройство в `1f3a:efe8`, но `sunxi-fel version` не проходит — нужен USB reset/переподключение (см. логику `fel-cycle.sh`), затем повтор.
- **`error: initramfs.cpio.zst is older than .../modules.tar.gz`**: пересоберите initramfs (`kernel/sunxi/initramfs.sh` или `kernel/sunxi/build-fast.sh`).
- **`missing .../u-boot-sunxi-with-spl.bin` / `zImage` / `dtb` / `initramfs`**: соберите недостающие артефакты (см. раздел 3 и `kernel/sunxi/README.md`).
- **Нет `/dev/ttyUSB0` или пустой UART-лог**: укажите `UART=/dev/ttyUSBx`, проверьте права/кабель/скорость 115200.
- **Панель чёрная, но UART живой**: проблема display/backlight/init — смотрите UART и `docs/dm858-display.md`.
- **Запись в 595**: по умолчанию включена в initramfs (`--actuate-595`), так как аппаратно проверена пользователем. При необходимости можно изменить запуск через `OPEN_DM_EXTRA_ARGS` или пересобрать initramfs. Диапазоны **10A / current range 6** и **Ω 2WR range 6** по-прежнему программно запрещены.

## 8. Безопасность
- Только RAM/FEL, eMMC не модифицируется; возврат в сток — перезагрузкой/питанием.
- Не актуируйте 595 без подтверждённой раскладки/безопасного состояния (начальное состояние latch неизвестно). Конфигурации HY3131 и выбор режимов применяются согласно реализованной stock-логике с действующими ограничениями.
- Запрещённые диапазоны (**10A/r6**, **Ω 2WR r6**) блокируются программно. Не пытайтесь обходить защиту.
