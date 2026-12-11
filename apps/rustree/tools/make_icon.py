"""Generate resources/app.ico: a dark tile holding a mini treemap in the app's accent gradient.

Run from the repo root:  python tools/make_icon.py   (needs Pillow)
Small sizes get a simpler three-block layout so they stay crisp.
"""

from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPERSAMPLE = 4
TILE = (14, 14, 18)
TILE_BORDER = (42, 42, 52)
ACCENT, ACCENT_2 = (0x63, 0x5B, 0xFF), (0x00, 0xD4, 0xFF)


def blocks(simple: bool) -> list[tuple[float, float, float, float]]:
    """Treemap blocks as (x0, y0, x1, y1) in unit coordinates."""
    pad, gap = (0.17, 0.08) if simple else (0.19, 0.045)
    lo, hi = pad, 1 - pad
    split_x = lo + (hi - lo) * 0.52
    split_y = lo + (hi - lo) * 0.56
    left = (lo, lo, split_x - gap / 2, hi)
    top = (split_x + gap / 2, lo, hi, split_y - gap / 2)
    if simple:
        return [left, top, (split_x + gap / 2, split_y + gap / 2, hi, hi)]
    split_x2 = split_x + gap / 2 + (hi - split_x) * 0.5
    split_y2 = split_y + gap / 2 + (hi - split_y) * 0.5
    return [
        left,
        top,
        (split_x + gap / 2, split_y + gap / 2, split_x2 - gap / 2, hi),
        (split_x2 + gap / 2, split_y + gap / 2, hi, split_y2 - gap / 2),
        (split_x2 + gap / 2, split_y2 + gap / 2, hi, hi),
    ]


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

    # Diagonal gradient stretched over the blocks only, so both ends of it show.
    lo, hi = 0.17 * s, 0.83 * s
    gradient = Image.new("RGBA", (s, s))
    pixels = gradient.load()
    for y in range(s):
        for x in range(s):
            t = min(max(((x + y) / 2 - lo) / (hi - lo), 0.0), 1.0)
            pixels[x, y] = tuple(round(a + (b - a) * t) for a, b in zip(ACCENT, ACCENT_2)) + (255,)

    mask = Image.new("L", (s, s), 0)
    mask_draw = ImageDraw.Draw(mask)
    radius = round(s * (0.05 if size <= 32 else 0.035))
    for x0, y0, x1, y1 in blocks(simple=size <= 32):
        mask_draw.rounded_rectangle((x0 * s, y0 * s, x1 * s, y1 * s), radius=radius, fill=255)
    img.paste(gradient, (0, 0), mask)

    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    images = [render(size) for size in SIZES]
    images[-1].save("resources/app.ico", format="ICO", sizes=[(n, n) for n in SIZES], append_images=images[:-1])
    print("wrote resources/app.ico")
