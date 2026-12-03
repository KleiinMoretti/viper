#!/usr/bin/env python3
"""Draws the K&M keycap icons as `Main_Button_<id>.png` (see `src/keycap_art.rs` for the ids).

The style follows the game's own button glyphs: a flat white face, a dark legend, a thin dark
outline that keeps the icon readable on bright scenes, and a short skirt under the face so it
reads as a key. Sizes are in icon units (the game's icons are 64 units tall); the PNGs are drawn
at ART_SCALE pixels per unit, supersampled, so they stay sharp on large screens.

usage: keycaps.py <out dir>
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFont

ART_SCALE = 2  # PNG pixels per icon unit (assemble.py maps them back)
SS = 4  # supersampling on top of ART_SCALE
K = ART_SCALE * SS  # drawing pixels per icon unit

HERE = os.path.dirname(os.path.abspath(__file__))
FONTS = os.path.join(HERE, "fonts")

INK = (23, 24, 29, 255)  # legend and outline
FACE_TOP = (255, 255, 255, 255)
FACE_BOTTOM = (226, 229, 236, 255)
SKIRT = (138, 144, 157, 255)
HILITE = (255, 255, 255, 255)

OUTLINE = 2.0  # units
RADIUS = 11.0
SKIRT_H = 3.5


def font(name, size):
    return ImageFont.truetype(os.path.join(FONTS, name), max(1, round(size * K)))


def u(v):
    return round(v * K)


class Canvas:
    def __init__(self, w, h=64):
        self.w, self.h = w, h
        self.im = Image.new("RGBA", (u(w), u(h)), (0, 0, 0, 0))
        self.d = ImageDraw.Draw(self.im)

    def rrect(self, x0, y0, x1, y1, r, fill):
        self.d.rounded_rectangle([u(x0), u(y0), u(x1), u(y1)], radius=u(r), fill=fill)

    def poly(self, pts, fill):
        self.d.polygon([(u(x), u(y)) for x, y in pts], fill=fill)

    def ellipse(self, x0, y0, x1, y1, fill):
        self.d.ellipse([u(x0), u(y0), u(x1), u(y1)], fill=fill)

    def gradient_rrect(self, x0, y0, x1, y1, r, top, bottom):
        """A rounded rectangle filled with a vertical gradient."""
        mask = Image.new("L", self.im.size, 0)
        ImageDraw.Draw(mask).rounded_rectangle([u(x0), u(y0), u(x1), u(y1)], radius=u(r), fill=255)
        grad = Image.new("RGBA", self.im.size)
        gd = ImageDraw.Draw(grad)
        a, b = u(y0), u(y1)
        for y in range(a, b + 1):
            t = (y - a) / max(1, b - a)
            gd.line([(0, y), (self.im.size[0], y)], fill=tuple(round(top[i] + (bottom[i] - top[i]) * t) for i in range(4)))
        self.im.paste(grad, (0, 0), mask)

    def text(self, cx, cy, s, fnt, fill=INK, tracking=0.0):
        """Draws `s` centred on (cx, cy) by its cap height (letters sit optically centred)."""
        cap = fnt.getbbox("H")
        widths = [fnt.getlength(c) for c in s]
        total = sum(widths) + u(tracking) * (len(s) - 1)
        x = u(cx) - total / 2
        y = u(cy) - (cap[1] + cap[3]) / 2
        for c, w in zip(s, widths):
            self.d.text((x, y), c, font=fnt, fill=fill)
            x += w + u(tracking)

    def done(self):
        im = self.im.convert("RGBa")
        im = im.resize((self.w * ART_SCALE, self.h * ART_SCALE), Image.LANCZOS)
        return im.convert("RGBA")


def key(c, x0, y0, x1, y1, r=RADIUS):
    """One keycap: outline, skirt, face. Returns the face's centre."""
    o = OUTLINE
    c.rrect(x0 - o, y0 - o, x1 + o, y1 + o, r + o, INK)
    c.rrect(x0, y0, x1, y1, r, SKIRT)
    c.gradient_rrect(x0, y0, x1, y1 - SKIRT_H, r, FACE_TOP, FACE_BOTTOM)
    # A hairline highlight along the top edge.
    c.rrect(x0 + r * 0.6, y0 + 0.6, x1 - r * 0.6, y0 + 1.4, 0.4, HILITE)
    return (x0 + x1) / 2, (y0 + y1 - SKIRT_H) / 2


# --- Legends ---------------------------------------------------------------------------------------

def letter(c, cx, cy, s, size):
    c.text(cx, cy, s, font("Barlow-ExtraBold.ttf", size))


def word(c, cx, cy, s, size, tracking=0.4):
    c.text(cx, cy, s, font("BarlowSemiCondensed-Bold.ttf", size), tracking=tracking)


def arrow(c, cx, cy, direction, size, fill=INK):
    """A solid arrow pointing `direction` (up/down/left/right), `size` units long."""
    L, head, shaft = size, size * 0.52, size * 0.2
    pts = [(0, -L / 2), (head / 1.05, -L / 2 + head * 0.95), (shaft / 2, -L / 2 + head * 0.95),
           (shaft / 2, L / 2), (-shaft / 2, L / 2), (-shaft / 2, -L / 2 + head * 0.95),
           (-head / 1.05, -L / 2 + head * 0.95)]
    rot = {"up": lambda x, y: (x, y), "down": lambda x, y: (-x, -y),
           "left": lambda x, y: (y, -x), "right": lambda x, y: (-y, x)}[direction]
    c.poly([(cx + rot(x, y)[0], cy + rot(x, y)[1]) for x, y in pts], fill)


def backspace(c, cx, cy):
    w, h = 28, 16
    x0, x1, y0, y1 = cx - w / 2, cx + w / 2, cy - h / 2, cy + h / 2
    c.poly([(x0, cy), (x0 + 7.5, y0), (x1, y0), (x1, y1), (x0 + 7.5, y1)], INK)
    s = 3.7  # the x, knocked out of the shape
    mx = cx + 3.2
    for a, b in (((mx - s, cy - s), (mx + s, cy + s)), ((mx - s, cy + s), (mx + s, cy - s))):
        c.d.line([(u(a[0]), u(a[1])), (u(b[0]), u(b[1]))], fill=FACE_TOP, width=u(2.5))


# --- Mice ------------------------------------------------------------------------------------------

def mouse(c, kind):
    cx, w, h, top = 32, 38, 53, 5.5
    x0, x1, y0, y1 = cx - w / 2, cx + w / 2, top, top + h
    r = w / 2
    split = y0 + 24
    o = OUTLINE
    c.rrect(x0 - o, y0 - o, x1 + o, y1 + o, r + o, INK)
    c.gradient_rrect(x0, y0, x1, y1, r, FACE_TOP, FACE_BOTTOM)
    pressed = {"lmb": "left", "rmb": "right"}.get(kind)
    if pressed:
        # Fill the pressed button: the top part of the body on that side.
        mask = Image.new("L", c.im.size, 0)
        md = ImageDraw.Draw(mask)
        md.rounded_rectangle([u(x0), u(y0), u(x1), u(y1)], radius=u(r), fill=255)
        md.rectangle([0, u(split), c.im.size[0], c.im.size[1]], fill=0)
        if pressed == "left":
            md.rectangle([u(cx), 0, c.im.size[0], c.im.size[1]], fill=0)
        else:
            md.rectangle([0, 0, u(cx), c.im.size[1]], fill=0)
        c.im.paste(Image.new("RGBA", c.im.size, INK), (0, 0), mask)
    # Seams: across under the buttons, and between them.
    c.rrect(x0, split - 0.9, x1, split + 0.9, 0.5, INK)
    c.rrect(cx - 0.9, y0, cx + 0.9, split, 0.5, INK)
    # The wheel.
    wheel_fill = INK if kind in ("mmb", "scroll") else FACE_TOP
    c.rrect(cx - 4.4, y0 + 6.5, cx + 4.4, y0 + 18.5, 4.4, INK)
    if wheel_fill != INK:
        c.rrect(cx - 2.5, y0 + 8.4, cx + 2.5, y0 + 16.6, 2.5, FACE_TOP)
    if kind == "scroll":
        arrow(c, cx, y0 + 32, "up", 9)
        arrow(c, cx, y0 + 44, "down", 9)
    if kind in ("m4", "m5"):
        # Side buttons on the left flank; the one meant is filled.
        for n, yy in (("m4", y0 + 29), ("m5", y0 + 38)):
            c.rrect(x0 - 3.2, yy, x0 + 2.0, yy + 7, 1.8, INK)
            if n != kind:
                c.rrect(x0 - 1.7, yy + 1.4, x0 + 0.6, yy + 5.6, 0.9, FACE_TOP)
        word(c, cx + 3, y0 + 38, kind[1], 15)
    if kind == "mouse":
        # Movement: small chevrons around the lower body.
        for d, (ax, ay) in (("left", (cx - 8.5, y0 + 38)), ("right", (cx + 8.5, y0 + 38)),
                            ("up", (cx, y0 + 31)), ("down", (cx, y0 + 45))):
            arrow(c, ax, ay, d, 7)


# --- The set ---------------------------------------------------------------------------------------

LETTERS = [chr(ord("A") + i) for i in range(26)]
WORDS = {136: "SPACE", 137: "SHIFT", 138: "TAB", 139: "CTRL", 140: "ALT", 141: "ESC", 142: "ENTER",
         144: "CAPS", 145: "DEL", 162: "PG UP", 163: "PG DN", 164: "HOME", 165: "END"}
# Compact wide-key widths (around 74–82u vs the 64u Xbox slot) so right-side HUD labels keep even spacing.
WIDTHS = {136: 90, 137: 82, 142: 82, 143: 80, 138: 76, 139: 78, 141: 74, 144: 80, 162: 84, 163: 84,
          164: 82, 140: 74, 145: 74, 165: 74}
WORD_SIZES = {136: (21, 0.2), 137: (21, 0.2), 142: (21, 0.2), 162: (19, 0.1), 163: (19, 0.1),
              164: (20, 0.2), 144: (21, 0.2), 139: (21, 0.2)}
ARROWS = {146: "up", 147: "down", 148: "left", 149: "right"}
MICE = {150: "lmb", 151: "rmb", 152: "mmb", 153: "scroll", 154: "m4", 155: "m5", 156: "mouse"}


def single(legend_fn):
    c = Canvas(64)
    cx, cy = key(c, 4, 4, 60, 60)
    legend_fn(c, cx, cy)
    return c.done()


def wide(w, legend_fn):
    c = Canvas(w)
    cx, cy = key(c, 4, 4, w - 4, 60)
    legend_fn(c, cx, cy)
    return c.done()


def cluster(keys, w=108):
    """Small keys: [(x0, y0, x1, y1, legend_fn)]."""
    c = Canvas(w)
    for x0, y0, x1, y1, fn in keys:
        cx, cy = key(c, x0, y0, x1, y1, r=6.5)
        fn(c, cx, cy)
    return c.done()


def build():
    art = {}
    for i, ch in enumerate(LETTERS):
        art[100 + i] = single(lambda c, x, y, ch=ch: letter(c, x, y, ch, 37))
    for n in range(10):
        art[126 + n] = single(lambda c, x, y, n=n: letter(c, x, y, str(n), 37))
    for kid, s in WORDS.items():
        sz, tr = WORD_SIZES.get(kid, (22, 0.3))
        art[kid] = wide(WIDTHS[kid], lambda c, x, y, s=s, sz=sz, tr=tr: word(c, x, y, s, sz, tr))
    art[143] = wide(WIDTHS[143], lambda c, x, y: backspace(c, x, y))
    for kid, d in ARROWS.items():
        art[kid] = single(lambda c, x, y, d=d: arrow(c, x, y, d, 25))
    for kid, kind in MICE.items():
        c = Canvas(64)
        mouse(c, kind)
        art[kid] = c.done()

    def small(s):
        return lambda c, x, y: letter(c, x, y, s, 17)

    def small_arrow(d):
        return lambda c, x, y: arrow(c, x, y, d, 13)

    top, bottom, half = (4, 30), (34, 60), 13
    def row4(fns):
        return [(54 - half, top[0], 54 + half, top[1], fns[0])] + [
            (x - half, bottom[0], x + half, bottom[1], f) for x, f in zip((25, 54, 83), fns[1:])]
    art[157] = cluster(row4([small("W"), small("A"), small("S"), small("D")]))
    art[158] = cluster(row4([small_arrow("up"), small_arrow("left"), small_arrow("down"), small_arrow("right")]))

    def pair(f1, f2):
        return cluster([(9, 9, 51, 57, f1), (57, 9, 99, 57, f2)])
    art[159] = pair(lambda c, x, y: letter(c, x, y, "Q", 27), lambda c, x, y: letter(c, x, y, "E", 27))
    art[160] = pair(lambda c, x, y: arrow(c, x, y, "up", 19), lambda c, x, y: arrow(c, x, y, "down", 19))
    art[161] = pair(lambda c, x, y: arrow(c, x, y, "left", 19), lambda c, x, y: arrow(c, x, y, "right", 19))
    return art


def main(out):
    os.makedirs(out, exist_ok=True)
    for kid, im in sorted(build().items()):
        im.save(os.path.join(out, f"Main_Button_{kid}.png"), optimize=True)


if __name__ == "__main__":
    main(sys.argv[1])
