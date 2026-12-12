"""Draw the site's marks from the same geometry as crates/ui/src/mark.rs and tools/make_icons.py.

Run from the repo root:  python tools/site_marks.py
Writes site/assets/icons/<tool>.svg (favicons: the mark on a dark tile, like the app icons) and the
sprite between the MARKS markers in site/assets/site.js (pages use <svg><use href="#m-rustree"/></svg>).
"""

import re

G = {
    "rustree": ("#635BFF", "#00D4FF"),
    "portkilla": ("#22D3EE", "#F472B6"),
    "depsterminator": ("#FF7A1A", "#FFC247"),
    "winvski": ("#EDEDED", "#8F8F8F"),
}
BLOCKS = {
    "rustree": [(1, 1, 8, 14, 1.4), (10, 1, 5, 8, 1.4), (10, 10, 5, 5, 1.4)],
    "depsterminator": [(1, 1.5, 14, 3.2, 1.6), (1, 6.4, 9.5, 3.2, 1.6), (1, 11.3, 5, 3.2, 1.6)],
}
TILES = [(1, 1), (9, 1), (1, 9), (9, 9)]
BOLT = "M9.6 .8 2.6 9.2h4.6L6 15.2l7.4-8.6H8.6z"


def grad(gid, a, b, box=None):
    if box:  # user space: one gradient over a region of the 16-unit grid
        x1, y1, x2, y2 = box
        return (f'<linearGradient id="{gid}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">'
                f'<stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>')
    return (f'<linearGradient id="{gid}" x1="0" y1="0" x2="1" y2="1">'
            f'<stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>')


def body(tool, p=""):
    """Defs + shapes for one mark on the 16-unit grid; `p` prefixes gradient ids."""
    if tool == "portkilla":
        return grad(f"{p}g-portkilla", *G[tool], (2.6, 0.8, 13.4, 15.2)) + f'<path d="{BOLT}" fill="url(#{p}g-portkilla)"/>'
    if tool == "winvski":
        order = ["rustree", "portkilla", "depsterminator", "winvski"]
        defs = "".join(grad(f"{p}g-w{i}", *G[t]) for i, t in enumerate(order))
        rects = "".join(f'<rect x="{x}" y="{y}" width="6" height="6" rx="1.6" fill="url(#{p}g-w{i})"/>'
                        for i, (x, y) in enumerate(TILES))
        return defs + rects
    defs = grad(f"{p}g-{tool}", *G[tool], (0, 0, 16, 16))
    rects = "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}"/>' for x, y, w, h, r in BLOCKS[tool])
    return defs + f'<g fill="url(#{p}g-{tool})">{rects}</g>'


def favicon(tool):
    """The app icon: the mark on a dark rounded tile."""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">'
            f'<rect x=".5" y=".5" width="31" height="31" rx="7" fill="#141414" stroke="#2A2A2A"/>'
            f'<g transform="translate(5.5 5.5) scale(1.3125)">{body(tool)}</g></svg>\n')


if __name__ == "__main__":
    for t in G:
        with open(f"site/assets/icons/{t}.svg", "w", encoding="utf-8", newline="\n") as f:
            f.write(favicon(t))
    sprite = "".join(f'<symbol id="m-{t}" viewBox="0 0 16 16">{body(t, "s-")}</symbol>' for t in G)
    path = "site/assets/site.js"
    js = open(path, encoding="utf-8").read()
    js = re.sub(r"(// MARKS:start\n).*?(\n// MARKS:end)", lambda m: f"{m[1]}const MARKS = `{sprite}`;{m[2]}", js, flags=re.S)
    open(path, "w", encoding="utf-8", newline="\n").write(js)
    print("wrote site/assets/icons/*.svg and the sprite in", path)
