"""Generate the tiny, original outlines used to test mixed-script font fallback."""
from pathlib import Path
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTCollection


def face(family, chars, triangle=False, bold=False):
    builder = FontBuilder(1000, isTTF=True)
    glyphs = {ord(c): f"uni{ord(c):04X}" for c in chars}
    names = [".notdef", *glyphs.values()]
    builder.setupGlyphOrder(names)
    builder.setupCharacterMap(glyphs)
    shapes = {}
    for name in names:
        pen = TTGlyphPen(None)
        if name != ".notdef":
            pen.moveTo((40, 0))
            pen.lineTo((340, 780))
            pen.lineTo((660, 0))
            if not triangle:
                pen.lineTo((410, 0))
                pen.lineTo((340, 320))
                pen.lineTo((270, 0))
            pen.closePath()
        shapes[name] = pen.glyph()
    builder.setupGlyf(shapes)
    builder.setupHorizontalMetrics({name: (700, 40) for name in names})
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    style = "Bold" if bold else "Regular"
    ps = f"{family}-{style}"
    builder.setupNameTable(dict(familyName=family, styleName=style, psName=ps,
                                fullName=f"{family} {style}", uniqueFontIdentifier=ps))
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800,
                     usWinDescent=200, usWeightClass=700 if bold else 400,
                     fsSelection=32 if bold else 64)
    builder.setupPost()
    builder.font["head"].macStyle = 1 if bold else 0
    builder.font["head"].created = builder.font["head"].modified = 3840000000
    builder.font.recalcTimestamp = False
    return builder.font


if __name__ == "__main__":
    if len(sys.argv) == 3:
        # Generate a uniquely named installation probe outside the repository.
        face(sys.argv[1], "A中，", True, True).save(sys.argv[2])
    else:
        face("BAEFixtureExact", "A中，", True, True).save(Path(__file__).with_name("exact.ttf"))
        collection = TTCollection()
        collection.fonts = [face("BAEFixtureLatin", "A"), face("BAEFixtureHan", "中，")]
        collection.save(Path(__file__).with_name("mixed.ttc"))
