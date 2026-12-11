"""Generates resources/app.ico: a cyan->pink gradient tile with a lightning bolt."""
from PIL import Image, ImageDraw, ImageFont

S = 256
grad = Image.new("RGBA", (S, S))
c1, c2 = (0x22, 0xD3, 0xEE), (0xF4, 0x72, 0xB6)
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
try:
    font = ImageFont.truetype("C:/Windows/Fonts/SegoeIcons.ttf", 150)
    d.text((S / 2, S / 2), "\ue945", font=font, fill="white", anchor="mm")
except OSError:
    d.polygon([(150, 30), (70, 140), (125, 140), (100, 226), (186, 110), (130, 110)], fill="white")

icon.save("resources/app.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print("wrote resources/app.ico")
