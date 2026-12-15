# Builds cff-sample.otf: a few glyphs of Comic Shanns (MIT,
# assets/fonts/LICENSE-ComicShanns.txt) with CFF outlines, for SVG export's
# CFF path (allsorts). Needs fontTools (tested with 4.60.1):
#   python3 make-cff.py ../../../assets/fonts/ComicShanns-Regular.ttf cff-sample.otf
import sys
from fontTools.ttLib import TTFont
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen

CHARS = "ABCHabc xyz"
src = TTFont(sys.argv[1])
cmap = src.getBestCmap()
gs = src.getGlyphSet()
names = [".notdef"] + sorted({cmap[ord(c)] for c in CHARS})
upem = src["head"].unitsPerEm
charstrings, metrics = {}, {}
for n in names:
    adv, lsb = src["hmtx"][n]
    pen = T2CharStringPen(adv, gs)
    gs[n].draw(pen)
    charstrings[n] = pen.getCharString()
    metrics[n] = (adv, lsb)
fb = FontBuilder(upem, isTTF=False)
fb.setupGlyphOrder(names)
fb.setupCharacterMap({ord(c): cmap[ord(c)] for c in CHARS})
fb.setupCFF("CFFSample-Regular", {"FullName": "CFF Sample"}, charstrings, {})
fb.setupHorizontalMetrics(metrics)
hh = src["hhea"]
fb.setupHorizontalHeader(ascent=hh.ascent, descent=hh.descent)
fb.setupNameTable({"familyName": "CFF Sample", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=hh.ascent, sTypoDescender=hh.descent, usWinAscent=hh.ascent, usWinDescent=-hh.descent)
fb.setupPost()
fb.save(sys.argv[2])
