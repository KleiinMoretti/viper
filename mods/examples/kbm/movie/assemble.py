"""Finishes the keycap icon movie: adds every icon as a timeline symbol, the way the game's own
input_icons.gfx holds its Xbox icons, and makes ViperIconsRoot the movie's root.

Each art/Main_Button_<id>.png becomes a lossless bitmap (DefineBitsLossless2, premultiplied ARGB),
a shape filled with it, centred on its origin (DefineShape), and a one-frame sprite holding that
shape (DefineSprite), bound by SymbolClass to the Haxe class platform_xbsx.input_icons.Main_Button_<id>
(an empty MovieClip). The UI art the game's movie exports is imported from it and exported again
(GAME_EXPORTS), as the game's menus import that art from whatever "input_icons.gfx" is. The root binding (id 0) is moved from Haxe's boot class, which waits for a
stage a movie loaded into another never has, to the given root class.

Usage: python3 assemble.py haxe.swf art_dir out.swf root.Class (needs Pillow)."""
import glob, os, re, sys, zlib
from PIL import Image

PKG = "platform_xbsx.input_icons."

# The UI art the game's input_icons.gfx exports (checkboxes, slider nubs, ...), which the game's menus
# import from "input_icons.gfx". This movie imports them from the game's own (served to it as
# "input_icons_game.gfx") and exports them again under the same names.
GAME_EXPORTS = [
    "headset_disabled", "tab_group_overflow", "meter_nub_fitness", "headset_on", "headset_off",
    "checkbox_tick", "checkbox_cross", "alert_halo", "slider_nub", "confirm_arrow", "star", "cross",
    "check", "arrow", "lock", "stepper",
]
REEXPORT_ID = 0x7000
# Bitmap pixels per icon unit (keycaps.py draws at this scale; the shapes are 64 units tall).
ART_SCALE = 2

def tag(code, body):
    if len(body) < 63:
        return (code << 6 | len(body)).to_bytes(2, "little") + body
    return (code << 6 | 63).to_bytes(2, "little") + len(body).to_bytes(4, "little") + body

class Bits:
    def __init__(self):
        self.out, self.acc, self.n = bytearray(), 0, 0
    def ub(self, nbits, v):
        for i in range(nbits - 1, -1, -1):
            self.acc = (self.acc << 1) | ((v >> i) & 1)
            self.n += 1
            if self.n == 8:
                self.out.append(self.acc)
                self.acc, self.n = 0, 0
    def sb(self, nbits, v):
        self.ub(nbits, v & ((1 << nbits) - 1))
    def align(self):
        if self.n:
            self.ub(8 - self.n, 0)
        return bytes(self.out)

def nbits_signed(*vals):
    return max(max(abs(v).bit_length() + 1 for v in vals), 1)

def rect(bits, x0, x1, y0, y1):
    n = nbits_signed(x0, x1, y0, y1)
    bits.ub(5, n)
    for v in (x0, x1, y0, y1):
        bits.sb(n, v)

def bitmap_tag(cid, path):
    im = Image.open(path).convert("RGBA")
    w, h = im.size
    px = bytearray()
    for r, g, b, a in im.getdata():
        px += bytes((a, r * a // 255, g * a // 255, b * a // 255))
    body = cid.to_bytes(2, "little") + bytes([5]) + w.to_bytes(2, "little") + h.to_bytes(2, "little") \
        + zlib.compress(bytes(px), 9)
    return tag(36, body), w, h

def shape_tag(cid, bmp_id, w, h):
    """`w` x `h`: the bitmap's pixels; the shape is that over ART_SCALE, in icon units."""
    tw, th = w * 20 // ART_SCALE, h * 20 // ART_SCALE
    # Centred on (32, 32) px: the game's Xbox icons span 0..64 and InputIconV2 moves them by
    # ICON_OFFSET (-32, -32), so their centre lands on the icon's origin. Wide keys stay centred.
    x0, y0 = 32 * 20 - tw // 2, 32 * 20 - th // 2
    b = Bits()
    rect(b, x0, x0 + tw, y0, y0 + th)
    body = cid.to_bytes(2, "little") + b.align()
    # One fill style: clipped bitmap (0x41), scaled to 20 / ART_SCALE twips per pixel, moved to (x0, y0).
    m = Bits()
    m.ub(1, 1)
    sbits = 24  # 20.0 in 16.16 fixed point needs 22 bits signed
    m.ub(5, sbits); m.sb(sbits, (20 << 16) // ART_SCALE); m.sb(sbits, (20 << 16) // ART_SCALE)
    m.ub(1, 0)
    tbits = nbits_signed(x0, y0)
    m.ub(5, tbits); m.sb(tbits, x0); m.sb(tbits, y0)
    body += bytes([1, 0x41]) + bmp_id.to_bytes(2, "little") + m.align()
    body += bytes([0])  # no line styles
    s = Bits()
    s.ub(4, 1); s.ub(4, 0)  # 1 fill bit, 0 line bits
    # Style change: move to (x0, y0), fill style 0 = 1.
    mb = nbits_signed(x0, y0)
    s.ub(1, 0); s.ub(5, 0b00011)
    s.ub(5, mb); s.sb(mb, x0); s.sb(mb, y0)
    s.ub(1, 1)  # fill style 0
    for dx, dy in ((tw, 0), (0, th), (-tw, 0), (0, -th)):
        n = nbits_signed(dx, dy) - 2 if nbits_signed(dx, dy) > 2 else 0
        s.ub(1, 1); s.ub(1, 1); s.ub(4, n)  # straight edge, numbits - 2
        s.ub(1, 0)  # not general: vertical or horizontal
        if dx:
            s.ub(1, 0); s.sb(n + 2, dx)
        else:
            s.ub(1, 1); s.sb(n + 2, dy)
    s.ub(6, 0)  # end
    return tag(2, body + s.align())

def sprite_tag(cid, shape_id):
    inner = tag(26, bytes([0x02]) + (1).to_bytes(2, "little") + shape_id.to_bytes(2, "little"))
    inner += tag(1, b"") + tag(0, b"")
    return tag(39, cid.to_bytes(2, "little") + (1).to_bytes(2, "little") + inner)

def main(src, art_dir, dst, root):
    d = open(src, "rb").read()
    if d[:3] != b"FWS":
        sys.exit("expected an uncompressed SWF (FWS)")
    nbits = d[8] >> 3
    o = 8 + (5 + 4 * nbits + 7) // 8 + 4
    defs, symbols = bytearray(), []
    cid = 1
    for path in sorted(glob.glob(os.path.join(art_dir, "Main_Button_*.png"))):
        name = os.path.basename(path)[:-4]
        bmp, w, h = bitmap_tag(cid, path)
        defs += bmp + shape_tag(cid + 1, cid, w, h) + sprite_tag(cid + 2, cid + 1)
        symbols.append((cid + 2, PKG + name))
        cid += 3
    out = [d[8:o]]
    while o < len(d):
        start = o
        h = int.from_bytes(d[o:o + 2], "little")
        code, length = h >> 6, h & 63
        o += 2
        if length == 63:
            length = int.from_bytes(d[o:o + 4], "little")
            o += 4
        body = d[o:o + length]
        o += length
        if code == 82:  # DoABC: the icon symbols and the re-exported game art go before it
            out.append(bytes(defs))
            imp = b"input_icons_game.gfx\0" + bytes([1, 0]) + len(GAME_EXPORTS).to_bytes(2, "little")
            exp = len(GAME_EXPORTS).to_bytes(2, "little")
            for i, n in enumerate(GAME_EXPORTS):
                entry = (REEXPORT_ID + i).to_bytes(2, "little") + n.encode() + b"\0"
                imp += entry
                exp += entry
            out.append(tag(71, imp) + tag(56, exp))
            out.append(d[start:o])
        elif code == 76:  # SymbolClass: root to our class, plus the icons
            entries = [(0, root)] + symbols
            sc = len(entries).to_bytes(2, "little")
            for i, n in entries:
                sc += i.to_bytes(2, "little") + n.encode() + b"\0"
            out.append(tag(76, sc))
        else:
            out.append(d[start:o])
        if code == 0:
            break
    body = b"".join(out)
    open(dst, "wb").write(b"FWS" + d[3:4] + (8 + len(body)).to_bytes(4, "little") + body)
    print(f"{len(symbols)} icon symbols")

if __name__ == "__main__":
    main(*sys.argv[1:5])
