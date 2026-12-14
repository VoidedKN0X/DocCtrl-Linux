#!/usr/bin/env python3
"""Draws DocCtrl's app icon: a slate document page with a folded corner and lines of text, on
the dark Ctrl launcher tile.
   python3 -I scripts/make-icon.py data/icons/com.vknxworks.DocCtrl.png"""
import sys
from PIL import Image, ImageDraw, ImageFilter
S = 1024
out = sys.argv[1]
top, bot = (0x3A, 0x3C, 0x42), (0x23, 0x24, 0x28)
tile = Image.new('RGBA', (S, S))
d = ImageDraw.Draw(tile)
for y in range(S):
    f = y / (S - 1)
    d.line([(0, y), (S, y)], fill=tuple(round(top[i] + (bot[i] - top[i]) * f) for i in range(3)) + (255,))

x0, y0, x1, y1, fold = 0.27 * S, 0.19 * S, 0.73 * S, 0.81 * S, 0.15 * S
def page_mask(dx=0, dy=0):
    m = Image.new('L', (S, S), 0)
    ImageDraw.Draw(m).rounded_rectangle([x0 + dx, y0 + dy, x1 + dx, y1 + dy], radius=0.045 * S, fill=255)
    # The folded corner is cut off the page.
    ImageDraw.Draw(m).polygon([(x1 - fold + dx, y0 + dy - 2), (x1 + dx + 2, y0 + dy - 2), (x1 + dx + 2, y0 + fold + dy)], fill=0)
    return m

shadow = Image.new('RGBA', (S, S), (0, 0, 0, 0))
shadow.putalpha(page_mask(16, 26).point(lambda v: v * 120 // 255))
tile.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(28)))
# Slate gradient (#E2E8F0 to #94A3B8, the seed, to #64748B at the bottom).
grad = Image.new('RGBA', (S, S))
gd = ImageDraw.Draw(grad)
stops = [(0.0, (0xE2, 0xE8, 0xF0)), (0.55, (0x94, 0xA3, 0xB8)), (1.0, (0x64, 0x74, 0x8B))]
for y in range(S):
    f = min(1, max(0, (y - y0) / (y1 - y0)))
    for (fa, ca), (fb, cb) in zip(stops, stops[1:]):
        if fa <= f <= fb:
            k = (f - fa) / (fb - fa)
            c = tuple(round(ca[i] + (cb[i] - ca[i]) * k) for i in range(3))
    gd.line([(0, y), (S, y)], fill=c + (255,))
page = Image.new('RGBA', (S, S), (0, 0, 0, 0))
page.paste(grad, (0, 0), page_mask())
pd = ImageDraw.Draw(page)
# The fold: a lighter triangle.
pd.polygon([(x1 - fold, y0), (x1 - fold, y0 + fold * 0.82), (x1 - fold * 0.18, y0 + fold)], fill=(0xF1, 0xF5, 0xF9, 255))
# Text lines in the deep slate, the first one a heading.
ink = (0x33, 0x41, 0x55, 255)
lx = x0 + 0.07 * S
pd.rounded_rectangle([lx, 0.36 * S, lx + 0.22 * S, 0.36 * S + 0.045 * S], radius=0.022 * S, fill=ink)
for k, w in enumerate([0.32, 0.29, 0.32, 0.22, 0.30, 0.26]):
    yy = 0.45 * S + k * 0.058 * S
    pd.rounded_rectangle([lx, yy, lx + w * S, yy + 0.026 * S], radius=0.013 * S, fill=ink[:3] + (200,))
tile.alpha_composite(page)
m = Image.new('L', (S, S), 0)
ImageDraw.Draw(m).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(m)
tile.resize((256, 256), Image.LANCZOS).save(out)
