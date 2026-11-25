#!/bin/sh
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
# build-fast.sh - incremental rebuild of the DM858 kernel for the debug loop.
#
# Unlike build.sh (full: extract + defconfig + zImage + modules), this reuses the
# volume's already-extracted source and build tree, resets only the files our
# patches touch, re-applies the patches and runs an incremental make (no modules).
# Run build.sh once first so the volume has the full tree + .config.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
src="$here/src"
out="$here/out/base"

# the image is tagged by the hash of its Dockerfile (docker.sh); it is built when missing
. "$here/docker.sh"
image=$(opendm858_kbuild_image) || exit 1
mkdir -p "$out"

docker run --rm -e OUT_OWNER="$(id -u):$(id -g)" -v opendm858-kbuild-sunxi:/w -v "$here:/k:ro" -v "$out:/out" "$image" sh -euc '
	W=/w/work; K=$W/linux-6.12.119; O=$W/kbuild-6.12-dm858
	[ -d "$K" ] || { echo "no source in volume, run build.sh first" >&2; exit 1; }
	[ -f "$O/.config" ] || { echo "no .config in volume, run build.sh first" >&2; exit 1; }

	# Reset the files our patches modify: re-extract the patched sources and
	# drop the files that the patches create.
	RESET="\
	  drivers/gpu/drm/sun4i/sun4i_tcon.c \
	  drivers/gpu/drm/sun4i/sun4i_tcon.h \
	  drivers/gpu/drm/sun4i/sun6i_mipi_dsi.c \
	  drivers/gpu/drm/sun4i/sun8i_tcon_top.c \
	  drivers/gpu/drm/sun4i/sun8i_mixer.c \
	  drivers/gpu/drm/sun4i/sun4i_tcon_dclk.c \
	  drivers/misc/Makefile \
	  drivers/gpu/drm/panel/Kconfig \
	  drivers/gpu/drm/panel/Makefile \
	  drivers/pwm/Kconfig \
	  drivers/pwm/Makefile \
	  drivers/phy/allwinner/phy-sun6i-mipi-dphy.c \
	  drivers/net/ethernet/allwinner/sun4i-emac.c \
	  drivers/net/mdio/mdio-sun4i.c \
	  drivers/input/touchscreen/edt-ft5x06.c \
	  drivers/power/reset/Kconfig \
	  drivers/power/reset/Makefile"
	for f in $RESET; do
		tar -xJf /k/src/linux-6.12.119.tar.xz -C "$K" "linux-6.12.119/$f" --strip-components=1
	done
	rm -f "$K/drivers/gpu/drm/panel/panel-rigol-jd9365.c" "$K/drivers/pwm/pwm-sun8i-r40.c" \
	      "$K/drivers/misc/rigol-dm858-regdump.c" \
	      "$K/drivers/power/reset/sunxi-fel-reboot.c"

	for p in /k/patches/*.patch; do
		(cd "$K" && patch -p1 -N < "$p") >/dev/null
	done
	cp /k/dts/*.dts "$K/arch/arm/boot/dts/allwinner/"
	grep -q "sun8i-r40-rigol-dm858" "$K/arch/arm/boot/dts/allwinner/Makefile" || \
		for d in /k/dts/*.dts; do printf "dtb-\$(CONFIG_ARCH_SUNXI) += %s.dtb\n" "$(basename "$d" .dts)" >> "$K/arch/arm/boot/dts/allwinner/Makefile"; done

	# disp2 (BSP) source, headers and Kbuild wiring
	rm -rf "$K/drivers/video/fbdev/sunxi"
	mkdir -p "$K/drivers/video/fbdev/sunxi"
	cp -r /k/disp2-src/disp "$K/drivers/video/fbdev/sunxi/disp"
	cp /k/disp2-src/sunxi/Kconfig /k/disp2-src/sunxi/Makefile "$K/drivers/video/fbdev/sunxi/"
	cp /k/disp2-src/sunxi_display2.h /k/disp2-src/sunxi_metadata.h "$K/include/video/"
	grep -q "fbdev/sunxi/Kconfig" "$K/drivers/video/fbdev/Kconfig" || \
		echo "source \"drivers/video/fbdev/sunxi/Kconfig\"" >> "$K/drivers/video/fbdev/Kconfig"
	grep -q "CONFIG_DISP2_SUNXI" "$K/drivers/video/fbdev/Makefile" || \
		echo "obj-\$(CONFIG_DISP2_SUNXI) += sunxi/" >> "$K/drivers/video/fbdev/Makefile"

	CROSS=arm-linux-gnueabihf-; JOBS=$(nproc)

	# merge the config fragment so option changes apply to incremental builds too
	cat /k/config.fragment >> "$O/.config"
	# ensure CONFIG_FB=y + CONFIG_DISP2_SUNXI=m and resolve dependencies
	grep -q "CONFIG_FB=y" "$O/.config" || echo "CONFIG_FB=y" >> "$O/.config"
	grep -q "CONFIG_FB_DEVICE=y" "$O/.config" || echo "CONFIG_FB_DEVICE=y" >> "$O/.config"
	grep -q "CONFIG_DISP2_SUNXI=m" "$O/.config" || echo "CONFIG_DISP2_SUNXI=m" >> "$O/.config"
	grep -q "CONFIG_POWER_RESET=y" "$O/.config" || echo "CONFIG_POWER_RESET=y" >> "$O/.config"
	grep -q "CONFIG_POWER_RESET_SUNXI_FEL=y" "$O/.config" || echo "CONFIG_POWER_RESET_SUNXI_FEL=y" >> "$O/.config"
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS olddefconfig >/dev/null 2>&1
	grep -q "CONFIG_POWER_RESET=y" "$O/.config" || echo "CONFIG_POWER_RESET=y" >> "$O/.config"
	grep -q "CONFIG_POWER_RESET_SUNXI_FEL=y" "$O/.config" || echo "CONFIG_POWER_RESET_SUNXI_FEL=y" >> "$O/.config"
	export KCFLAGS="-ffile-prefix-map=$W/=" KAFLAGS="-ffile-prefix-map=$W/="
	export KBUILD_BUILD_TIMESTAMP="Fri Oct 30 18:11:06 UTC 2026" KBUILD_BUILD_USER=opendm858 KBUILD_BUILD_HOST=opendm858
	export KBUILD_BUILD_VERSION=1 SOURCE_DATE_EPOCH=1793383866 LOCALVERSION=-opendm858
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS -j"$JOBS" zImage modules > "$W/make-fast.log" 2>&1 || { tail -n 40 "$W/make-fast.log"; exit 1; }
	make -C "$K" O="$O" ARCH=arm CROSS_COMPILE=$CROSS allwinner/sun8i-r40-rigol-dm858.dtb >> "$W/make-fast.log" 2>&1 || { tail -n 30 "$W/make-fast.log"; exit 1; }
	cp "$O/arch/arm/boot/zImage" /out/Image
	cp "$O/arch/arm/boot/dts/allwinner/sun8i-r40-rigol-dm858.dtb" /out
	# copy the disp2 module (and any other built modules) to /out/modules
	rm -rf /out/modules && mkdir -p /out/modules
	find "$O" -name "*.ko" -exec cp {} /out/modules/ \; 2>/dev/null || true
	chown -R "$OUT_OWNER" /out
'
echo "fast build done"
ls -l "$out/Image" "$out/sun8i-r40-rigol-dm858.dtb"

# The FEL boot loads the initramfs, and the initramfs packs disp.ko.  Rebuild it
# here so the freshly built module is what actually boots: a stale initramfs
# silently runs the previous driver (that is how a panel-driver change can look
# like it had no effect at all).  initramfs.sh needs the meter binary and the
# host ARM toolchain, so a failure here is only a warning.
if [ -x "$here/initramfs.sh" ]; then
	"$here/initramfs.sh" || echo "warning: initramfs rebuild failed; run kernel/sunxi/initramfs.sh" >&2
fi
