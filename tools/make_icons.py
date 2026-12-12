"""Draw every winvski app icon: a dark tile holding the app's mark in its gradient.

The marks match crates/ui/src/mark.rs (same 16-unit grid):
  rustree         a treemap (three blocks)
  portkilla       a lightning bolt
  depsterminator  three bars, each shorter than the last
  winvski         a 2x2 grid, one tile per sibling's gradient

Run from the repo root:  python tools/make_icons.py [--preview out.png]   (needs Pillow)
Writes apps/<app>/resources/app.ico for all four apps.
"""

import sys
from PIL import Image, ImageDraw

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPERSAMPLE = 4
TILE = (20, 20, 20)
TILE_BORDER = (42, 42, 42)
MARK_SCALE = 0.62  # share of the tile the 16-unit mark grid covers

GRADIENTS = {
    "rustree": ((0x63, 0x5B, 0xFF), (0x00, 0xD4, 0xFF)),
    "portkilla": ((0x22, 0xD3, 0xEE), (0xF4, 0x72, 0xB6)),
    "depsterminator": ((0xFF, 0x7A, 0x1A), (0xFF, 0xC2, 0x47)),
    "winvski": ((0xED, 0xED, 0xED), (0x8F, 0x8F, 0x8F)),
}

# (x, y, w, h, radius) in grid units
BLOCKS = {
    "rustree": [(1, 1, 8, 14, 1.4), (10, 1, 5, 8, 1.4), (10, 10, 5, 5, 1.4)],
    "depsterminator": [(1, 1.5, 14, 3.2, 1.6), (1, 6.4, 9.5, 3.2, 1.6), (1, 11.3, 5, 3.2, 1.6)],
    "winvski": [(1, 1, 6, 6, 1.6), (9, 1, 6, 6, 1.6), (1, 9, 6, 6, 1.6), (9, 9, 6, 6, 1.6)],
}
BOLT = [(9.6, 0.8), (2.6, 9.2), (7.2, 9.2), (6.0, 15.2), (13.4, 6.6), (8.6, 6.6)]
WINVSKI_TILES = ["rustree", "portkilla", "depsterminator", "winvski"]


def diagonal(s: int, a, b, box=None) -> Image.Image:
    """An s x s image running from colour a (top-left of box) to b (bottom-right of box)."""
    x0, y0, x1, y1 = box or (0, 0, s, s)
    ramp = Image.linear_gradient("L").rotate(45, expand=True)  # 0 at top-left corner, 255 at bottom-right
    w, h = ramp.size
    ramp = ramp.crop((w // 2 - 128 // 1.42, h // 2 - 128 // 1.42, w // 2 + 128 // 1.42, h // 2 + 128 // 1.42))
    ramp = ramp.resize((max(1, x1 - x0), max(1, y1 - y0)))
    full = Image.new("L", (s, s), 0)
    full.paste(ramp, (x0, y0))
    return Image.composite(Image.new("RGBA", (s, s), b + (255,)), Image.new("RGBA", (s, s), a + (255,)), full)


def render(app: str, size: int) -> Image.Image:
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

    # Small sizes give the mark more of the tile so it stays legible.
    scale = MARK_SCALE + (0.12 if size <= 24 else 0.06 if size <= 32 else 0)
    unit = s * scale / 16
    off = (s - 16 * unit) / 2
    px = lambda v: off + v * unit  # noqa: E731
    mark_box = (round(px(0)), round(px(0)), round(px(16)), round(px(16)))

    if app == "portkilla":
        mask = Image.new("L", (s, s), 0)
        ImageDraw.Draw(mask).polygon([(px(x), px(y)) for x, y in BOLT], fill=255)
        img.paste(diagonal(s, *GRADIENTS[app], mark_box), (0, 0), mask)
    elif app == "winvski":
        for (x, y, w, h, r), tile in zip(BLOCKS[app], WINVSKI_TILES):
            mask = Image.new("L", (s, s), 0)
            box = (px(x), px(y), px(x + w), px(y + h))
            ImageDraw.Draw(mask).rounded_rectangle(box, radius=r * unit, fill=255)
            img.paste(diagonal(s, *GRADIENTS[tile], tuple(round(v) for v in box)), (0, 0), mask)
    else:
        mask = Image.new("L", (s, s), 0)
        md = ImageDraw.Draw(mask)
        for x, y, w, h, r in BLOCKS[app]:
            md.rounded_rectangle((px(x), px(y), px(x + w), px(y + h)), radius=r * unit, fill=255)
        img.paste(diagonal(s, *GRADIENTS[app], mark_box), (0, 0), mask)

    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    previews = []
    for app in GRADIENTS:
        images = [render(app, n) for n in SIZES]
        path = f"apps/{app}/resources/app.ico"
        images[-1].save(path, format="ICO", sizes=[(n, n) for n in SIZES], append_images=images[:-1])
        previews.append(images)
        print("wrote", path)
    if len(sys.argv) == 3 and sys.argv[1] == "--preview":
        sheet = Image.new("RGBA", (sum(SIZES) + 10 * len(SIZES), 270 * len(previews)), (10, 10, 10, 255))
        for row, images in enumerate(previews):
            x = 0
            for im in images:
                sheet.paste(im, (x, row * 270), im)
                x += im.width + 10
        sheet.save(sys.argv[2])
        print("preview", sys.argv[2])
