"""Generates resources/app.ico: a cyan->violet gradient tile with the "all apps" grid glyph."""
from PIL import Image, ImageDraw, ImageFont

S = 256
grad = Image.new("RGBA", (S, S))
c1, c2 = (0x22, 0xD3, 0xEE), (0xA7, 0x8B, 0xFA)
px = grad.load()
for y in range(S):
    for x in range(S):
        t = (x + y) / (2 * (S - 1))
        px[x, y] = tuple(int(a + (b - a) * t) for a, b in zip(c1, c2)) + (255,)

mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle((8, 8, S - 8, S - 8), radius=64, fill=255)
icon = Image.new("RGBA", (S, S), (0, 0, 0, 0))
icon.paste(grad, (0, 0), mask)

d = ImageDraw.Draw(icon)
# Four rounded tiles: the family of tools.
t, gap = 62, 18
x0 = (S - (2 * t + gap)) // 2
for i in range(2):
    for j in range(2):
        x, y = x0 + i * (t + gap), x0 + j * (t + gap)
        d.rounded_rectangle((x, y, x + t, y + t), radius=16, fill="white")

icon.save("resources/app.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print("wrote resources/app.ico")
