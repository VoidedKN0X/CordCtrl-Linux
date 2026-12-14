#!/usr/bin/env python3
"""Draws CordCtrl's app icon in the Ctrl style: a stone-coloured chat bubble with two eyes (a
friendly face for chatting) on the dark Ctrl launcher tile.
   python3 -I scripts/make-icon.py data/icons/com.vknxworks.CordCtrl.png"""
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
def P(x, y):
    return (int(x * S), int(y * S))
mask = Image.new('L', (S, S), 0)
m = ImageDraw.Draw(mask)
m.rounded_rectangle([P(0.17, 0.22), P(0.83, 0.70)], radius=int(0.16 * S), fill=255)
m.polygon([P(0.30, 0.64), P(0.46, 0.66), P(0.28, 0.82)], fill=255)
shadow = Image.new('RGBA', (S, S), (0, 0, 0, 0))
shadow.paste((0, 0, 0, 120), (16, 24), mask)
tile.alpha_composite(shadow.filter(ImageFilter.GaussianBlur(28)))
grad = Image.new('RGBA', (S, S))
gd = ImageDraw.Draw(grad)
a, b = (0xD6, 0xD3, 0xD1), (0xA8, 0xA2, 0x9E)
for y in range(S):
    f = min(1, max(0, (y - 0.22 * S) / (0.6 * S)))
    gd.line([(0, y), (S, y)], fill=tuple(round(a[i] + (b[i] - a[i]) * f) for i in range(3)) + (255,))
layer = Image.new('RGBA', (S, S), (0, 0, 0, 0))
layer.paste(grad, (0, 0), mask)
ld = ImageDraw.Draw(layer)
ink = (0x23, 0x24, 0x28, 255)
ld.ellipse([P(0.33, 0.38), P(0.43, 0.50)], fill=ink)
ld.ellipse([P(0.57, 0.38), P(0.67, 0.50)], fill=ink)
tile.alpha_composite(layer)
r = Image.new('L', (S, S), 0)
ImageDraw.Draw(r).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(r)
tile.resize((256, 256), Image.LANCZOS).save(out)
