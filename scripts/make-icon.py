# The app icon in the Ctrl style: TubeCtrl's glyph (a red rounded screen with a play triangle, and
# a small SponsorBlock-green segment under it) on the dark Ctrl tile (#3A3C42 to #232428), rounded.
#   python3 -I scripts/make-icon.py data/icons/com.vknxworks.TubeCtrl.png
import sys
from PIL import Image, ImageDraw
out = sys.argv[1]
S = 4 * 256
top, bot = (0x3A, 0x3C, 0x42), (0x23, 0x24, 0x28)
tile = Image.new('RGBA', (S, S))
d = ImageDraw.Draw(tile)
for y in range(S):
    f = y / (S - 1)
    d.line([(0, y), (S, y)], fill=tuple(round(top[i] + (bot[i] - top[i]) * f) for i in range(3)) + (255,))
glyph = Image.new('RGBA', (S, S), (0, 0, 0, 0))
g = ImageDraw.Draw(glyph)
red_top, red_bot = (0xFB, 0x8A, 0x8A), (0xEF, 0x4E, 0x4E)
# The screen: 0.62 wide, 16:11, centred a little above the middle.
w, h = int(S * 0.62), int(S * 0.43)
x0, y0 = (S - w) // 2, int(S * 0.25)
grad = Image.new('RGBA', (w, h))
gd = ImageDraw.Draw(grad)
for y in range(h):
    f = y / (h - 1)
    gd.line([(0, y), (w, y)], fill=tuple(round(red_top[i] + (red_bot[i] - red_top[i]) * f) for i in range(3)) + (255,))
m = Image.new('L', (w, h), 0)
ImageDraw.Draw(m).rounded_rectangle([0, 0, w - 1, h - 1], radius=int(h * 0.28), fill=255)
glyph.paste(grad, (x0, y0), m)
# The play triangle in the dark tone.
cx, cy, r = S // 2 + int(S * 0.015), y0 + h // 2, int(h * 0.26)
g.polygon([(cx - r * 0.8, cy - r), (cx - r * 0.8, cy + r), (cx + r, cy)], fill=(0x23, 0x24, 0x28, 255))
# The seek bar under it: grey with a green (SponsorBlock) segment and a red played part.
by, bh = y0 + h + int(S * 0.075), int(S * 0.035)
g.rounded_rectangle([x0, by, x0 + w, by + bh], radius=bh // 2, fill=(0x5A, 0x5C, 0x63, 255))
g.rounded_rectangle([x0, by, x0 + int(w * 0.38), by + bh], radius=bh // 2, fill=(0xF8, 0x71, 0x71, 255))
g.rectangle([x0 + int(w * 0.55), by, x0 + int(w * 0.72), by + bh], fill=(0x34, 0xD3, 0x99, 255))
tile.alpha_composite(glyph)
mask = Image.new('L', (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, S - 1, S - 1], radius=58 * 4, fill=255)
tile.putalpha(mask)
tile.resize((256, 256), Image.LANCZOS).save(out)
