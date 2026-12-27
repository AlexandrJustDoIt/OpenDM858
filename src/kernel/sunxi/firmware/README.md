# WiFi dongle and USB Ethernet adapter firmware

What the USB WiFi dongles and Ethernet adapters ask for at probe, packed into the initramfs at `/lib/firmware` by
`initramfs.sh` (the kernel config: `src/kernel/sunxi/config.fragment`, the WiFi block).

| File | Chipset / who asks | From |
|---|---|---|
| `htc_9271.fw`, `htc_7010.fw` | Atheros AR9271 / AR7010 (`ath9k_htc`) | Debian `firmware-atheros` |
| `mediatek/mt7601u.bin` | MediaTek MT7601U (`mt7601u`) | Debian `firmware-mediatek` |
| `mediatek/WIFI_MT7961_patch_mcu_1_2_hdr.bin`, `WIFI_RAM_CODE_MT7961_1.bin` | MediaTek MT7921AU (`mt7921u`): its ROM patch and its firmware | Debian `firmware-mediatek`; their licence is `mediatek/LICENCE.mediatek.txt` |
| `rtlwifi/rtl8188eufw.bin`, `rtl8192cufw.bin`, `rtl8723befw.bin` | Realtek RTL8188EU/8192CU/8723BE (`rtl8xxxu`) | Debian `firmware-realtek` |
| `rtw88/rtw8821a_fw.bin`, `rtw89/rtw8851b_fw.bin` | Realtek RTL8821AU/8811AU (`rtw88`) and RTL8851BU (`rtw89`), the drivers in `src/kernel/sunxi/modules/` | `linux-firmware`; their licence is `LICENCE.rtlwifi_firmware.txt` beside each |
| `regulatory.db` | cfg80211's regulatory database | Debian `wireless-regdb` |
| `rtl_nic/rtl8153*.fw`, `rtl8156*.fw` | Realtek RTL8153/RTL8156 USB Ethernet adapters (`r8152`): the patches the driver loads into the chip when it finds them (it runs without) | Debian `firmware-realtek`; their licence is `rtl_nic/LICENCE.rtlwifi_firmware.txt` |

These are binary firmware blobs: redistributable, but not free (the usual firmware licence terms
apply - see the Debian packages). They are here so a dongle works out of the box; drop any of them
if you only use one chipset, or add more from your distribution's `firmware-*` packages. Nothing
here is built from this repository.
