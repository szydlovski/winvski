"""Generate resources/app.ico: a dark tile holding a stack of three bars (folders
piled up), the top two in the accent gradient and the bottom one in danger red.

Run from apps/depsterminator:  python tools/make_icon.py   (needs Pillow)
"""

from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPERSAMPLE = 4
TILE = (14, 14, 18)
TILE_BORDER = (42, 42, 52)
ACCENT, ACCENT_2 = (0x63, 0x5B, 0xFF), (0x00, 0xD4, 0xFF)
DANGER = (0xF2, 0x55, 0x5A)


def bars(simple: bool) -> list[tuple[float, float, float, float, bool]]:
    """Bars as (x0, y0, x1, y1, red) in unit coordinates, matching the in-app logo."""
    lo, hi = (0.2, 0.8) if simple else (0.22, 0.78)
    gap = 0.07 if simple else 0.055
    h = (hi - lo - 2 * gap) / 3
    widths = [0.93, 0.71, 1.0]
    out = []
    for i, w in enumerate(widths):
        y0 = lo + i * (h + gap)
        out.append((lo, y0, lo + (hi - lo) * w, y0 + h, i == 2))
    return out


def render(size: int) -> Image.Image:
    s = size * SUPERSAMPLE
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)

    inset = round(s * 0.02)
    border = max(SUPERSAMPLE, round(s * 0.012)) if size >= 32 else 0
    draw.rounded_rectangle(
        (inset, inset, s - 1 - inset, s - 1 - inset),
        radius=round(s * 0.22),
        fill=TILE,
        outline=TILE_BORDER if border else None,
        width=border,
    )

    # Horizontal gradient for the accent bars.
    lo, hi = 0.2 * s, 0.8 * s
    gradient = Image.new("RGBA", (s, s))
    pixels = gradient.load()
    for y in range(s):
        for x in range(s):
            t = min(max((x - lo) / (hi - lo), 0.0), 1.0)
            pixels[x, y] = tuple(round(a + (b - a) * t) for a, b in zip(ACCENT, ACCENT_2)) + (255,)

    mask = Image.new("L", (s, s), 0)
    mask_draw = ImageDraw.Draw(mask)
    radius = round(s * (0.04 if size <= 32 else 0.03))
    for x0, y0, x1, y1, red in bars(simple=size <= 32):
        box = (x0 * s, y0 * s, x1 * s, y1 * s)
        if red:
            draw.rounded_rectangle(box, radius=radius, fill=DANGER + (255,))
        else:
            mask_draw.rounded_rectangle(box, radius=radius, fill=255)
    img.paste(gradient, (0, 0), mask)

    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    images = [render(size) for size in SIZES]
    images[-1].save("resources/app.ico", format="ICO", sizes=[(n, n) for n in SIZES], append_images=images[:-1])
    print("wrote resources/app.ico")
