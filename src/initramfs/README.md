# The system around the program

An OpenDM858 meter runs from RAM: the kernel unpacks one archive, the initramfs, and starts its `/init`. `build.sh`
packs that archive, `out/initramfs.cpio.zst`, out of `files/`, the program (`opendm858`), the kernel's modules and two
small helpers; the install image and a FEL boot carry the same one.

## files/

The meter's file system as it lies there:

| File | What | From |
|---|---|---|
| `etc/init.d/rcS` | the start: mounts, the display's modules, the program, then the network, ssh and the clock | here |
| `etc/inittab`, `etc/profile` | what init runs; the shell's settings | here |
| `etc/udhcpc.script` | what a DHCP lease or a static address sets: the address, the route, the name and time servers | here |
| `etc/passwd`, `etc/shadow`, `etc/group`, `etc/shells` | the one user, `root`, without a password | here |
| `sbin/hotplug` | loads the module of a USB adapter that is plugged in later | here |
| `sbin/ssh-server` | starts and stops the ssh server, and keeps its key | here |
| `sbin/reboot`, `sbin/poweroff`, `sbin/meter-power` | the shutdown: init stops the program, releases the network and unmounts, then `meter-power` restarts or switches off the whole meter through the front-panel MCU, so the panel restarts too | here |
| `bin/busybox` | the shell and its tools, `init` among them | BusyBox 1.31.0, the ready-made `busybox-armv7l` of [busybox.net](https://busybox.net/downloads/binaries/1.31.0-defconfig-multiarch-musl/) |
| `usr/sbin/dropbear`, `usr/bin/dropbearkey` | the ssh server and its keys | Dropbear 2024.86, static |
| `usr/sbin/wpa_supplicant`, `usr/sbin/iw` | Wi-Fi: joining a network, listing those in range | `build-wpa-supplicant.sh` |
| `usr/sbin/chronyd`, `usr/bin/chronyc` | the clock from the network ([docs/components/RTC.md](../../docs/components/RTC.md)) | `build-chrony.sh` |
| `lib/firmware/` | what the USB adapters load, below | Debian, `linux-firmware` |

`build.sh` adds busybox's links, the modules out of `src/kernel/out/modules.tar.gz`, and the helpers: `kdgraphics.c`
stops the console from drawing on the panel, `reboot-efex.c` sends the meter into FEL. `test-meter-power.sh` checks the
frames that `meter-power` sends.

## Firmware of the USB adapters

What the Wi-Fi sticks and the Ethernet adapters ask for when they are found, at `/lib/firmware` on the meter. Their
drivers are in `src/kernel/dm858_defconfig` (the network's groups) and `src/kernel/modules/`.

| File | Chipset / who asks | From |
|---|---|---|
| `htc_9271.fw`, `htc_7010.fw` | Atheros AR9271 / AR7010 (`ath9k_htc`) | Debian `firmware-atheros` |
| `mediatek/mt7601u.bin` | MediaTek MT7601U (`mt7601u`) | Debian `firmware-mediatek` |
| `mediatek/WIFI_MT7961_patch_mcu_1_2_hdr.bin`, `WIFI_RAM_CODE_MT7961_1.bin` | MediaTek MT7921AU (`mt7921u`): its ROM patch and its firmware | Debian `firmware-mediatek`; their licence is `mediatek/LICENCE.mediatek.txt` |
| `rtlwifi/rtl8188eufw.bin`, `rtl8192cufw.bin`, `rtl8723befw.bin` | Realtek RTL8188EU/8192CU/8723BE (`rtl8xxxu`) | Debian `firmware-realtek` |
| `rtw88/rtw8821a_fw.bin`, `rtw89/rtw8851b_fw.bin` | Realtek RTL8821AU/8811AU (`rtw88`) and RTL8851BU (`rtw89`), the drivers in `src/kernel/modules/` | `linux-firmware`; their licence is `LICENCE.rtlwifi_firmware.txt` beside each |
| `regulatory.db` | cfg80211's regulatory database | Debian `wireless-regdb` |
| `rtl_nic/rtl8153*.fw`, `rtl8156*.fw` | Realtek RTL8153/RTL8156 USB Ethernet adapters (`r8152`): the patches the driver loads into the chip when it finds them (it runs without) | Debian `firmware-realtek`; their licence is `rtl_nic/LICENCE.rtlwifi_firmware.txt` |

These are binary firmware blobs: redistributable, but not free (the usual firmware licence terms apply - see the Debian
packages). They are here so a dongle works out of the box; drop any of them if you only use one chipset, or add more
from your distribution's `firmware-*` packages. Nothing here is built from this repository.
