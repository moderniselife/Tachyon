#!/usr/bin/env python3
"""Makes the nine-patch pictures the Roku app draws rounded shapes with (images/ui/*.9.png).

Roku has no rounded rectangle, so pills, cards and focus rings are white nine-patch pictures that the
app tints with blendColor. Run this only to change them; the results are committed.
  fill_rN.9.png   a filled rounded rectangle with corner radius N
  ring_rN.9.png   a 3 px outline with outer corner radius N (the focus ring)
  mask_r12.9.png  the opposite: opaque outside the rounded corners, to round a picture's corners
  spinner.png     the loading ring
Pure Python, no packages. Anti-aliased by drawing at 4x and averaging.
"""
import os, struct, zlib

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "images", "ui")
SS = 4


def png(path, w, h, px):
    raw = b"".join(b"\x00" + b"".join(bytes(p) for p in row) for row in px)
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)


def inside_rrect(x, y, size, r):
    # point (x, y) in a size x size square with corner radius r
    cx = min(max(x, r), size - r)
    cy = min(max(y, r), size - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def make(name, r, stroke=None, mask=False):
    size = 2 * r + 1  # a one pixel stretchable middle
    inner = None if stroke is None else r - stroke
    body = []
    for j in range(size):
        row = []
        for i in range(size):
            hit = 0
            for sj in range(SS):
                for si in range(SS):
                    x = i + (si + 0.5) / SS
                    y = j + (sj + 0.5) / SS
                    on = inside_rrect(x, y, size, r)
                    if on and stroke is not None:
                        # inside the inner rounded rect -> hole (inner rect inset by `stroke`)
                        ix, iy = x - stroke, y - stroke
                        isz = size - 2 * stroke
                        if 0 <= ix <= isz and 0 <= iy <= isz and inside_rrect(ix, iy, isz, inner):
                            on = False
                    hit += on
            a = round(255 * hit / (SS * SS))
            row.append((255, 255, 255, 255 - a if mask else a))
        body.append(row)
    w = size + 2
    px = [[(0, 0, 0, 0)] * w for _ in range(w)]
    for j in range(size):
        for i in range(size):
            px[j + 1][i + 1] = body[j][i]
    mid = r + 1
    px[0][mid] = (0, 0, 0, 255)  # stretchable columns (top edge)
    px[mid][0] = (0, 0, 0, 255)  # stretchable rows (left edge)
    png(os.path.join(OUT, name), w, w, px)


def spinner(size=96, thick=8):
    """A ring that fades round (BusySpinner turns it): white, alpha from 0 to 255 along the arc."""
    import math
    px = []
    c = size / 2
    for j in range(size):
        row = []
        for i in range(size):
            hit = 0
            for sj in range(SS):
                for si in range(SS):
                    x = i + (si + 0.5) / SS - c
                    y = j + (sj + 0.5) / SS - c
                    d = math.hypot(x, y)
                    if c - thick <= d <= c - 1:
                        ang = (math.atan2(y, x) + math.pi) / (2 * math.pi)
                        hit += ang
            row.append((255, 255, 255, round(255 * hit / (SS * SS))))
        px.append(row)
    png(os.path.join(OUT, "spinner.png"), size, size, px)


os.makedirs(OUT, exist_ok=True)
for r in (12, 32):
    make("fill_r%d.9.png" % r, r)
for r in (18, 32, 36):
    make("ring_r%d.9.png" % r, r, stroke=3)
make("mask_r12.9.png", 12, mask=True)
spinner()
print("wrote", sorted(os.listdir(OUT)))
