# OpenDM858 0.0.5

Release notes. The version lives in `meter/Cargo.toml` (CI checks the tag); *About* shows the version and
the build commit. 25 commits since `v0.0.4`. The display, the remote screen, the network identity and the
DMA findings are **FireDeveloper**'s work (PRs #33-#36, #38, #40, #44); the WLAN drivers, the hardware page
and the legibility pass are the rest of the project's.

## What's new since 0.0.4

**The display on mainline DRM** (FireDeveloper)
- The 1024x600 panel runs on mainline DRM (DE2 -> TCON -> DSI), the BSP display stack is gone (about
  107 000 lines out). The meter draws **straight into KMS buffers** and flips at the vblank: no tearing,
  the console can no longer draw over the meter, and the screen is paced by the display - the readings
  land every 4th vblank (19.9 a second), 599 of 600 flips exactly on time. `--display` replaces `--fb`.

**One remote screen** (FireDeveloper)
- The Remote UI runs from the start on **port 80** (fbserv is gone): anyone on the network may watch,
  and *System > Remote control* (the former Remote UI switch) lets the browser use the meter - touches,
  commands and uploads are refused while it is off. The page streams **the changed rectangles of every
  drawn frame** (RLE + deflate): 1.8 KB per change against the 69 KB PNG of 0.0.4, at ~20 fps, with the
  meter's CPU at 12-18% while a browser watches.

**The meter tells the router who it is** (FireDeveloper)
- The **factory MAC** from Rigol's `/rigol/data/mac.conf` (as the stock's `eth.sh` did), and the name
  `DM858-<serial>` / `DM858E-<serial>` from `productconfig.ini` - the router sees the meter as the stock
  saw it, and gives it the same address.

**WLAN sticks**
- The **rtw88/rtw89** drivers of a newer kernel for the faster Realtek sticks (RTL8821AU/8811AU and
  RTL8851BU - the same way the OOS project carries them for its scopes): about 20-30 Mbit/s through the
  RTL8811AU and up to ~80 through the RTL8851BU. The RTL8188EU stays on `rtl8xxxu`.
- A stick **plugged in after boot finds its driver** (the kernel's uevent helper answers a MODALIAS with
  a modprobe).
- The Motorcomm **YT8512 PHY** (the same one the DHO924S has) negotiates again after its set-up: the link
  no longer comes up at 10 Mbit/s until the cable is replugged (OOS's fix).

**The UI reads from across the room**
- The button names and the settings' values go **16 px Medium**: at 12-14 px every stroke was one pixel of
  half-covered antialiasing and read as torn on the panel. The small captions join in Medium, the 2 and 4
  of the ohm keys match their omega, and the top bar says **SINGLE** and **SLOW / MEDIUM / FAST**.
- The values take **the theme's colour**: green on the dark themes, the light theme's dark brown.

**System > Hardware**
- What the meter says about itself: the CPU load and the fastest core's clock, the SoC temperature, the
  memory in use (with the percent), the room left in `/data`, the uptime and the dongle's signal.

**The settings in one style**
- *Ethernet Config* becomes a menu page like *WiFi Config* (Mode, the addresses through the keyboard,
  SSH, Apply, the LAN IP); the Network menu reads Ethernet Config, WiFi Config, Refresh Status.

**Engineering** (FireDeveloper)
- `docs/components/DMA.md`: every DMA finding of this cycle - the request lines, why the EMAC's FIFO DMA
  modes do not work with this DMAC, the measured costs (there is no Ethernet ceiling: the CPU copy runs at
  87/91 Mbit/s and the 3.5 Mbit/s was the old remote screen's encoding), why SPI DMA never runs, and the
  `sun6i-dma` channel 8-15 bug. The Allwinner R40 User Manual joins the docs, the docs are English
  throughout, and `build-fast.sh` rebuilds what a dropped patch had changed.

## Installing

### 1. From a stock meter
1. Put `OpenDM858Update.GEL` from this release in the root of a USB stick (FAT32).
2. On the meter: *System/Utility -> Update*, pick the GEL - the stock updater flashes it itself.

### 2. From a meter with 0.0.4
Any way you like - they all work:
- *System -> Install Update* from a USB stick;
- *Remote UI -> Upload & install* at `http://<meter>:8080/`... the Remote UI now lives at
  **`http://<meter>/`** (port 80) - *System -> Remote control* lets the browser use the meter;
- over SSH: `ssh root@<ip> "cat > /tmp/OpenDM858Update.GEL" < OpenDM858Update.GEL` and then
  `echo install /tmp/OpenDM858Update.GEL > /tmp/opendm858-cmd`.

From 0.0.1 / 0.0.2 first bring the stock loader's backup into `/data/opendm858/` (those versions kept it
only on the stick) - see the 0.0.4 notes.

### 3. If the meter is stuck
`./restore-stock.sh root@<ip> --yes` (Windows: `restore-stock.bat root@<ip> --yes`), cold power cycle,
then install as in scenario 1.

## Verified on hardware for this release
- The KMS display: no tearing, the console stays out, the flips land on their vblanks.
- The remote screen: 197 frames in 10 s at 1814 B each, the meter's CPU 12-18%.
- TCP over the wire: 72 Mbit/s out and 35 in with the app drawing (87/91 stopped - the CPU copy is not
  the ceiling; see `docs/components/DMA.md`).
- The factory MAC and the `DM858-<serial>` name.
- WiFi: the RTL8188EU joins and rejoins the saved network after a power cycle; the hot-plug path brings
  a stick up when it is plugged in after boot.
- The legibility pass on the panel: the small text reads at working distance.

## Artifacts
`OpenDM858Update.GEL`, `opendm858-boot.img`, `u-boot-sunxi-with-spl.bin`, `emmc-install.sh`, and the
restore kit `restore-stock.sh` / `restore-stock.bat` / `dm858-stock-loader.img`.
