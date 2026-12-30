#!/usr/bin/env python3
"""Builds icons.ttf from Compound, the icons of Element (AGPL-3.0-or-later).

    python3 icons.py <folder "icons" of the npm package @vector-im/compound-design-tokens> icons.ttf

It needs fontTools and prints the letter of each icon, for src/ui/icon.rs.
"""
import glob
import os
import re
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.basePen import BasePen
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.reverseContourPen import ReverseContourPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import SVGPath

EM = 2048


class Outline(BasePen):
    """The corners of a contour, with curves in a few steps."""

    def __init__(self):
        super().__init__(None)
        self.points = []

    def _moveTo(self, p):
        self.points.append(p)

    _lineTo = _moveTo

    def _curveToOne(self, a, b, c):
        o = self._getCurrentPoint()
        for i in range(1, 9):
            t, s = i / 8, 1 - i / 8
            self.points.append(tuple(s**3 * o[k] + 3 * s * s * t * a[k] + 3 * s * t * t * b[k] + t**3 * c[k] for k in (0, 1)))


def contours(recording):
    parts = []
    for step in recording.value:
        if step[0] == "moveTo":
            parts.append([])
        parts[-1].append(step)
    return parts


def outline(part):
    pen = Outline()
    for name, args in part:
        getattr(pen, name)(*args)
    return pen.points


def area(points):
    return sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1])) / 2


def inside(p, points):
    hit = False
    for a, b in zip(points, points[1:] + points[:1]):
        if (a[1] > p[1]) != (b[1] > p[1]) and p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]:
            hit = not hit
    return hit


def main(source, target):
    glyphs, letters = {".notdef": TTGlyphPen(None).glyph()}, {}
    names = sorted(os.path.basename(f)[:-4] for f in glob.glob(source + "/*.svg"))
    for i, name in enumerate(names):
        text = open(f"{source}/{name}.svg").read()
        if "clipPath" in text:
            continue
        scale = EM / float(re.search(r'viewBox="0 0 (\S+)', text)[1])
        drawn = RecordingPen()
        SVGPath.fromstring(text.encode()).draw(TransformPen(drawn, (scale, 0, 0, -scale, 0, EM)))
        parts = contours(drawn)
        shapes = [outline(p) for p in parts]
        pen = TTGlyphPen(None)
        to = Cu2QuPen(pen, 1.0)
        for n, part in enumerate(parts):
            pen_for = to
            # Fonts only know the rule "nonzero", so holes have to run the other way.
            if "evenodd" in text:
                depth = sum(inside(shapes[n][0], s) for m, s in enumerate(shapes) if m != n)
                if (area(shapes[n]) > 0) == (depth % 2 == 0):
                    pen_for = ReverseContourPen(to)
            for step, args in part:
                getattr(pen_for, step)(*args)
        glyph = f"i{i}"
        glyphs[glyph] = pen.glyph()
        letters[0xE000 + i] = glyph
        print(f"{0xE000 + i:x} {name}")
    font = FontBuilder(EM, isTTF=True)
    font.setupGlyphOrder(list(glyphs))
    font.setupCharacterMap(letters)
    font.setupGlyf(glyphs)
    table = font.font["glyf"]
    font.setupHorizontalMetrics({g: (EM, getattr(table[g], "xMin", 0)) for g in glyphs})
    font.setupHorizontalHeader(ascent=EM, descent=0)
    font.setupNameTable({"familyName": "Compound Icons", "styleName": "Regular"})
    font.setupOS2(sTypoAscender=EM, sTypoDescender=0, usWinAscent=EM, usWinDescent=0)
    font.setupPost(keepGlyphNames=False)
    font.save(target)


main(*sys.argv[1:3])
