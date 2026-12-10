# WiFi dongle firmware

What the USB WiFi dongles ask for at probe, packed into the initramfs at `/lib/firmware` by
`initramfs.sh` (the kernel config: `kernel/sunxi/config.fragment`, the WiFi block).

| File | Chipset / who asks | From |
|---|---|---|
| `htc_9271.fw`, `htc_7010.fw` | Atheros AR9271 / AR7010 (`ath9k_htc`) | Debian `firmware-atheros` |
| `mediatek/mt7601u.bin` | MediaTek MT7601U (`mt7601u`) | Debian `firmware-mediatek` |
| `rtlwifi/rtl8188eufw.bin`, `rtl8192cufw.bin`, `rtl8723befw.bin` | Realtek RTL8188EU/8192CU/8723BE (`rtl8xxxu`) | Debian `firmware-realtek` |
| `rtlwifi/rtl8192cufw_TMSC.bin`, `_A.bin`, `_B.bin` | Realtek RTL8188CUS/8192CU by chip version (`rtl8xxxu`: the Edimax EW-7811Un) | linux-firmware |
| `regulatory.db` | cfg80211's regulatory database | Debian `wireless-regdb` |

These are binary firmware blobs: redistributable, but not free (the usual firmware licence terms
apply - see the Debian packages). They are here so a dongle works out of the box; drop any of them
if you only use one chipset, or add more from your distribution's `firmware-*` packages. Nothing
here is built from this repository.
