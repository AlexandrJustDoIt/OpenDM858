#!/usr/bin/env python3
# Copyright (C) 2026 OpenDM858
# SPDX-License-Identifier: GPL-2.0-or-later
"""Calibrates the DM858's panel with a webcam in front of it, and writes gamma-cal.txt for the meter.

The panel (JD9365 with Rigol's register table) is far from sRGB and not even monotonic: codes ~124..200 are darker
than 124. The measurement does not trust the camera's own curve: it shows patterns of full and black lines (an exact
fraction of white's light) and solid codes, and the solid code the camera sees as bright as a line pattern is the
code of that much light. Two exposures: the dark codes resolved at one, the bright ones unclipped at the other.

    python gamma-cal.py --ip 192.168.178.41 --camera 1 all

needs opencv-python and numpy, SSH as root to the meter. The meter app is stopped while it measures (the script
writes the patterns to /dev/fb0) and the TCON's gamma unit switched off; `install` copies gamma-cal.txt to
/data/opendm858 and the meter is rebooted to use it (Menu > Display > Gamma, curve on). Steps: setup (find the
screen), run (measure), build (tables), verify (load the table, compare again), install; `all` does them in order.
"""
import argparse, json, subprocess, time
import cv2
import numpy as np

W, H = 1024, 600
KS = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 40, 48, 56]  # line fractions, k of 64 lines lit
CODES = list(range(0, 256, 4)) + [255]
EXPOSURES = (-8, -6)  # the bright codes unclipped, the dark ones resolved


class Meter:
    def __init__(self, ip):
        self.ssh = ["ssh", "-o", "ConnectTimeout=5", f"root@{ip}"]

    def sh(self, cmd, data=None):
        return subprocess.run(self.ssh + [cmd], input=data, capture_output=True, check=False).stdout.decode()

    def show(self, tile):
        """`tile` (rows, W, 3) RGB, repeated down the screen."""
        raw = np.zeros((tile.shape[0], W, 4), np.uint8)
        raw[..., 0], raw[..., 1], raw[..., 2] = tile[..., 2], tile[..., 1], tile[..., 0]
        n = (H + tile.shape[0] - 1) // tile.shape[0]
        self.sh(f"cat > /tmp/t; i=0; while [ $i -lt {n} ]; do cat /tmp/t; i=$((i+1)); done | head -c {W*H*4} > /dev/fb0",
                raw.tobytes())

    def stop_app(self):
        self.sh("kill $(pidof opendm858) 2>/dev/null; sleep 1; devmem 0x01c71000 32 0x80000000")

    def load(self, words):
        script = "devmem 0x01c71000 32 0x80000000\n" + "".join(
            "devmem 0x%08x 32 0x%06x\n" % (0x01c71400 + 4 * i, w) for i, w in enumerate(words)) + \
            "devmem 0x01c71000 32 0xC0000000\n"
        self.sh("sh -s", script.encode())


def solid(rgb):
    t = np.zeros((1, W, 3), np.uint8)
    t[:] = rgb
    return t


def lines(k, n, rgb):
    t = np.zeros((n, W, 3), np.uint8)
    for i in range(k):
        t[(i * n) // k] = rgb
    return t


class Camera:
    def __init__(self, index):
        self.c = cv2.VideoCapture(index, cv2.CAP_DSHOW)
        self.c.set(cv2.CAP_PROP_FRAME_WIDTH, 2560)
        self.c.set(cv2.CAP_PROP_FRAME_HEIGHT, 1440)
        self.c.set(cv2.CAP_PROP_AUTOFOCUS, 0)

    def grab(self, n=4):
        for _ in range(3):
            self.c.read()
        return np.mean([self.c.read()[1].astype(np.float32) for _ in range(n)], axis=0)

    def auto(self):
        self.c.set(cv2.CAP_PROP_AUTO_EXPOSURE, 0.75)
        self.c.set(cv2.CAP_PROP_AUTO_WB, 1)

    def lock(self, exp, wb=5000):
        self.c.set(cv2.CAP_PROP_AUTO_EXPOSURE, 0.25)
        self.c.set(cv2.CAP_PROP_EXPOSURE, exp)
        self.c.set(cv2.CAP_PROP_AUTO_WB, 0)
        self.c.set(cv2.CAP_PROP_WB_TEMPERATURE, wb)
        self.c.set(cv2.CAP_PROP_GAIN, 0)
        for _ in range(15):
            self.c.read()


def mask(geo, shape):
    """The camera pixels of panel rows 44..556 (8 x 64 lines, whole periods) and columns 112..912."""
    q = np.array(geo["corners"], np.float32)  # TL, BL, BR, TR
    M = cv2.getPerspectiveTransform(np.array([[0, 0], [0, H], [W, H], [W, 0]], np.float32), q)
    poly = cv2.perspectiveTransform(np.array([[[112, 44], [112, 556], [912, 556], [912, 44]]], np.float32), M)
    m = np.zeros(shape[:2], np.uint8)
    cv2.fillPoly(m, poly.astype(np.int32), 1)
    return m.astype(bool)


def roi(f, m):
    return f[m].mean(axis=0)[::-1]  # R, G, B


def corners_of(frame):
    g = cv2.cvtColor(frame.astype(np.uint8), cv2.COLOR_BGR2GRAY)
    _, th = cv2.threshold(g, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
    cs, _ = cv2.findContours(th, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
    c = max(cs, key=cv2.contourArea)
    ap = cv2.approxPolyDP(c, 0.02 * cv2.arcLength(c, True), True).reshape(-1, 2)
    if len(ap) != 4:
        raise SystemExit(f"the screen is not a quadrilateral in the camera ({len(ap)} corners): aim it square on")
    # order TL, BL, BR, TR
    s, d = ap.sum(1), ap[:, 0] - ap[:, 1]
    return [ap[np.argmin(s)].tolist(), ap[np.argmin(d)].tolist(), ap[np.argmax(s)].tolist(), ap[np.argmax(d)].tolist()]


def setup(meter, cam):
    meter.stop_app()
    cam.auto()
    meter.show(solid((255, 255, 255)))
    time.sleep(1.5)
    for _ in range(30):
        cam.c.read()
    f = cam.grab()
    geo = {"corners": corners_of(f)}
    json.dump(geo, open("gamma-geo.json", "w"))
    print("screen corners", geo["corners"])


def run(meter, cam):
    geo = json.load(open("gamma-geo.json"))
    out = {}
    for exp in EXPOSURES:
        cam.lock(exp)
        m = None
        r = {"solid": {}, "lines": {}}
        for v in CODES:
            meter.show(solid((v, v, v)))
            f = cam.grab()
            m = mask(geo, f.shape) if m is None else m
            r["solid"][v] = roi(f, m).tolist()
        for k in KS:
            meter.show(lines(k, 64, (255, 255, 255)))
            r["lines"][k] = roi(cam.grab(), m).tolist()
        out[str(exp)] = r
        print("exposure", exp, "white", np.round(r["solid"][255], 1), flush=True)
    json.dump(out, open("gamma-meas.json", "w"))


def srgb_l(x):
    x = np.asarray(x, float) / 255.0
    return np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def srgb_code(l):
    v = 12.92 * l if l <= 0.0031308 else 1.055 * l ** (1 / 2.4) - 0.055
    return int(round(v * 255))


def panel_l(r):
    """The panel's light at each solid code: the camera value mapped through the line patterns' known fractions."""
    codes = np.array(sorted(int(k) for k in r["solid"]))
    c = np.array([np.mean(r["solid"][str(v)]) for v in codes])
    pts = sorted([(c[0], 0.0)] + [(np.mean(v), int(k) / 64) for k, v in r["lines"].items()] + [(c[-1], 1.0)])
    return codes, np.interp(c, [p[0] for p in pts], [p[1] for p in pts])


def build():
    meas = json.load(open("gamma-meas.json"))
    codes, l_dark = panel_l(meas[str(EXPOSURES[1])])
    _, l_bright = panel_l(meas[str(EXPOSURES[0])])
    # the dark branch up to the fold's peak, the bright branch from where it is brighter than that peak
    peak = int(np.argmax(np.where(codes <= 160, l_dark, -1)))
    lo_c, lo_l = codes[:peak + 1], np.maximum.accumulate(l_dark[:peak + 1])
    first = int(np.argmax((codes > codes[peak]) & (l_bright > lo_l[-1])))
    hi_c, hi_l = codes[first:], np.maximum.accumulate(l_bright[first:])
    bc = np.concatenate([lo_c, hi_c]).astype(float)
    bl = np.concatenate([lo_l, hi_l])
    for i in range(1, len(bl)):
        bl[i] = max(bl[i], bl[i - 1] + 1e-6)
    t = srgb_l(np.arange(256))
    tab = np.interp(t, bl, bc)
    # a light inside the fold's gap goes to the nearer end of it, never into the fold
    gap = (t > lo_l[-1]) & (tab < hi_c[0])
    tab[gap] = np.where(t[gap] - lo_l[-1] < hi_l[0] - t[gap], codes[peak], hi_c[0])
    tab = np.clip(np.round(tab), 0, 255).astype(int)
    print(f"fold {codes[peak]}..{hi_c[0]}; table every 16:", " ".join(str(tab[i]) for i in range(0, 256, 16)), tab[255])
    with open("gamma-cal.txt", "w", newline="\n") as f:
        f.write(f"# OpenDM858 panel calibration (camera, {time.strftime('%Y-%m-%d')}): R, G, B; the code the panel "
                "needs for each sRGB code\n")
        for _ in range(3):  # one grey table for all three: neutral greys (the channels share the panel's curve)
            f.write(" ".join(map(str, tab)) + "\n")
    return tab


def verify(meter, cam, tab):
    geo = json.load(open("gamma-geo.json"))
    meter.load([(v << 16) | (v << 8) | v for v in tab])
    m = None
    for exp, ks in ((EXPOSURES[1], (1, 2, 4, 8)), (EXPOSURES[0], (16, 24, 32, 40, 48, 56))):
        cam.lock(exp)
        for k in ks:
            s = srgb_code(k / 64)
            meter.show(lines(k, 64, (255, 255, 255)))
            f = cam.grab()
            m = mask(geo, f.shape) if m is None else m
            d = roi(f, m).mean()
            meter.show(solid((s, s, s)))
            c = roi(cam.grab(), m).mean()
            print(f"{k:2d}/64 = sRGB {s:3d}: solid/lines {c / d:.3f}  (1.000 is right)", flush=True)


def install(meter):
    meter.sh("cat > /data/opendm858/gamma-cal.txt", open("gamma-cal.txt", "rb").read())
    print("gamma-cal.txt installed; reboot the meter, then Menu > Display > Gamma: curve on")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--ip", default="192.168.178.41")
    ap.add_argument("--camera", type=int, default=0)
    ap.add_argument("step", choices=["setup", "run", "build", "verify", "install", "all"])
    a = ap.parse_args()
    meter = Meter(a.ip)
    cam = Camera(a.camera) if a.step in ("setup", "run", "verify", "all") else None
    if a.step in ("setup", "all"):
        setup(meter, cam)
    if a.step in ("run", "all"):
        run(meter, cam)
    tab = build() if a.step in ("build", "verify", "all") else None
    if a.step in ("verify", "all"):
        verify(meter, cam, tab)
    if a.step in ("install", "all"):
        install(meter)


if __name__ == "__main__":
    main()
