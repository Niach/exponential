"""#EXP-2223: Inter's Medium, SemiBold and Bold slanted by Inter-Italic's own
angle (post.italicAngle, -9.4°): the real heavier face slanted, as iOS draws a
heavier italic (a CoreText matrix) and the web (no Inter italic loaded) slants
the bold face. Android has no arbitrary-angle slant, so Compose bundles these
derived faces (a Modified Version under the SIL OFL 1.1; Inter has no Reserved
Font Name). Outlines are sheared about the baseline (a composite of plain offsets keeps its components, moved by y·shear; any other is decomposed); advances,
kerning and metrics are the upright face's; hinting is dropped.

    uvx --from 'fonttools==4.69.1' python -I packages/exponential-ui-compose/fonts/slant.py
"""

import math
import os

from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", ".."))
SRC = os.path.join(REPO, "apps/desktop/assets/fonts")
OUT = os.path.join(REPO, "packages/exponential-ui-compose/ui-compose/src/main/res/font")
WEIGHTS = ["Medium", "SemiBold", "Bold"]


def main() -> None:
    angle = TTFont(os.path.join(SRC, "Inter-Italic.ttf"))["post"].italicAngle
    shear = math.tan(math.radians(-angle))
    for weight in WEIGHTS:
        font = TTFont(os.path.join(SRC, f"Inter-{weight}.ttf"))
        glyph_set = font.getGlyphSet()
        glyf = font["glyf"]
        new = {}
        kept = []
        for name in font.getGlyphOrder():
            g = glyf[name]
            # A composite of plain offsets stays one: its sheared components
            # sit at x + y·shear (smaller files); any other is decomposed.
            # Every outline is drawn from the untouched font first.
            if g.isComposite() and all(not hasattr(c, "transform") for c in g.components):
                kept.append(g)
                continue
            rec = DecomposingRecordingPen(glyph_set)
            glyph_set[name].draw(rec)
            pen = TTGlyphPen(None)
            rec.replay(TransformPen(pen, (1, 0, shear, 1, 0, 0)))
            new[name] = pen.glyph()
        for g in kept:
            for c in g.components:
                c.x = round(c.x + c.y * shear)
        for name, g in new.items():
            glyf[name] = g
        hmtx = font["hmtx"]
        for name in font.getGlyphOrder():
            g = glyf[name]
            g.recalcBounds(glyf)
            adv, _ = hmtx[name]
            hmtx[name] = (adv, getattr(g, "xMin", 0))
        for tag in ("fpgm", "prep", "cvt ", "hdmx", "LTSH", "VDMX"):
            if tag in font:
                del font[tag]
        font["post"].italicAngle = angle
        font["head"].macStyle |= 0x02
        os2 = font["OS/2"]
        os2.fsSelection = (os2.fsSelection | 0x01) & ~0x40
        name_table = font["name"]
        style = f"{weight} Italic"
        for rec in name_table.names:
            if rec.nameID == 2:
                rec.string = "Italic" if weight == "Regular" else style
            elif rec.nameID == 17:
                rec.string = style
            elif rec.nameID in (3, 4):
                rec.string = f"Inter {style}"
            elif rec.nameID == 6:
                rec.string = f"Inter-{weight}Italic"
        out = os.path.join(OUT, f"inter_{weight.lower()}_italic.ttf")
        font.save(out)
        print(out, os.path.getsize(out))


if __name__ == "__main__":
    main()
