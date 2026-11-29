# Draws the app icon (falling glowing notes onto a keyboard) at 1024 px, then writes
# assets/icon.png (256) and assets/icon.ico (16..256).
from PIL import Image, ImageDraw, ImageFilter
import sys
S = 1024
out = sys.argv[1] if len(sys.argv) > 1 else 'assets'

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(len(a)))

bg = Image.new('RGBA', (S, S))
d = ImageDraw.Draw(bg)
for y in range(S):
    d.line([(0, y), (S, y)], fill=lerp((22, 14, 52, 255), (8, 6, 20, 255), y / S))
mask = Image.new('L', (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle([0, 0, S - 1, S - 1], radius=220, fill=255)

# notes
notes = Image.new('RGBA', (S, S), (0, 0, 0, 0))
nd = ImageDraw.Draw(notes)
key_top = 690
bars = [(250, 360, 690, (93, 100, 243)), (430, 150, 690, (150, 110, 255)), (610, 290, 600, (210, 178, 255)), (790, 420, 690, (120, 150, 255))]
w = 120
for x, top, bot, col in bars:
    nd.rounded_rectangle([x - w // 2, top, x + w // 2, bot], radius=34, fill=col + (255,))
glow = notes.filter(ImageFilter.GaussianBlur(40))
img = Image.alpha_composite(bg, glow)
img = Image.alpha_composite(img, glow)
img = Image.alpha_composite(img, notes)
# highlight on each bar
hl = Image.new('RGBA', (S, S), (0, 0, 0, 0))
hd = ImageDraw.Draw(hl)
for x, top, bot, col in bars:
    hd.rounded_rectangle([x - w // 2 + 18, top + 18, x - w // 2 + 40, bot - 40], radius=11, fill=(255, 255, 255, 90))
img = Image.alpha_composite(img, hl)

# keyboard
kb = Image.new('RGBA', (S, S), (0, 0, 0, 0))
kd = ImageDraw.Draw(kb)
kd.rectangle([0, key_top, S, S], fill=(222, 220, 232, 255))
n = 7
kw = S / n
for i in range(1, n):
    kd.line([(i * kw, key_top), (i * kw, S)], fill=(150, 146, 170, 255), width=8)
for i in [1, 2, 4, 5, 6]:
    cx = i * kw
    kd.rectangle([cx - 44, key_top, cx + 44, key_top + 170], fill=(40, 38, 54, 255))
# pressed key glow on two keys
for x, top, bot, col in bars:
    if bot == 690:
        i = int(x // kw)
        g = Image.new('RGBA', (S, S), (0, 0, 0, 0))
        ImageDraw.Draw(g).rectangle([i * kw + 6, key_top, (i + 1) * kw - 6, S], fill=col + (150,))
        kb = Image.alpha_composite(kb, g)
img = Image.alpha_composite(img, kb)
# hit line glow
line = Image.new('RGBA', (S, S), (0, 0, 0, 0))
ImageDraw.Draw(line).rectangle([0, key_top - 8, S, key_top + 8], fill=(200, 180, 255, 255))
img = Image.alpha_composite(img, line.filter(ImageFilter.GaussianBlur(14)))
img = Image.alpha_composite(img, line)

final = Image.new('RGBA', (S, S), (0, 0, 0, 0))
final.paste(img, (0, 0), mask)
final.resize((256, 256), Image.LANCZOS).save(f'{out}/icon.png')
final.resize((1024, 1024)).save(f'{out}/icon-1024.png')
final.save(f'{out}/icon.ico', sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
