"""Geometry of the SlothBar mark. Every brand asset is generated from this file."""
import math
import pathops

FOREST, IVORY, MOSS = "#17352B", "#F4EFE2", "#4E8573"
TEAL, AMBER = "#3F8F86", "#E0A030"

HEAD = "M512 96C780 96 948 272 948 532C948 782 762 928 512 928C262 928 76 782 76 532C76 272 244 96 512 96Z"
FACE = "M512 212C722 212 868 344 868 548C868 740 712 844 512 844C312 844 156 740 156 548C156 344 302 212 512 212Z"
NOSE = "M452 660C452 630 572 630 572 660C572 700 542 718 512 718C482 718 452 700 452 660Z"
SMILE = "M446 756C478 780 546 780 578 756"

# Each eye is a gauge: centre x, share of the scale that is filled, tilt. The tilt gives the sloth's droop.
EYE_Y, EYE_R, EYE_W, HUB, NEEDLE = 514, 112, 58, 34, 24
LID_W, SMILE_W = 56, 19
START, SWEEP = 165, 210
EYES = ((348, .32, -16), (676, .66, 16))


def svg(body, w=1024, h=1024, title=None):
    t = f"<title>{title}</title>" if title else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:g} {h:g}">{t}{body}</svg>\n'


def rect(x, y, w, h, r, fill):
    return f'<rect x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" rx="{r:g}" fill="{fill}"/>'


def polar(cx, cy, r, deg):
    a = math.radians(deg)
    return cx + r * math.cos(a), cy + r * math.sin(a)


def arc(cx, cy, r, a0, a1):
    (x0, y0), (x1, y1) = polar(cx, cy, r, a0), polar(cx, cy, r, a1)
    return f"M{x0:.2f} {y0:.2f}A{r:g} {r:g} 0 {int(a1 - a0 > 180)} 1 {x1:.2f} {y1:.2f}"


def stroke(d, w, c):
    return f'<path d="{d}" fill="none" stroke="{c}" stroke-width="{w:g}" stroke-linecap="round"/>'


def stripe(side):
    """The dark stripe from the eye to the fur. It is what makes the face a sloth."""
    x = lambda v: f"{512 + side * (v - 512):g}"
    d = (f"M{x(806)} 486C{x(818)} 530 {x(850)} 556 {x(900)} 560V680H{x(858)}V700"
            f"C{x(812)} 694 {x(766)} 660 {x(748)} 590L{x(770)} 560Z")
    return _d(pathops.op(_path(d), _grown(FACE, 6), pathops.PathOp.INTERSECTION, fix_winding=True))


def gauge_parts(cx, v, tilt):
    a0, a1 = START + tilt, START + tilt + SWEEP
    a = a0 + SWEEP * v
    x, y = polar(cx, EYE_Y, EYE_R - EYE_W / 2 - 16, a)
    return a0, a, a1, f"M{cx} {EYE_Y}L{x:.2f} {y:.2f}"


def lid(cx):
    """A closed eye."""
    return arc(cx, EYE_Y - 26, 110, 6, 174)


def face(mask=IVORY, ink=FOREST, fills=(TEAL, AMBER), asleep=False):
    b = f'<path d="{FACE}" fill="{mask}"/><path d="{stripe(-1)}" fill="{ink}"/><path d="{stripe(1)}" fill="{ink}"/>'
    for (cx, v, tilt), fill in zip(EYES, fills):
        if asleep:  # closed lids sit where the lower rim of the gauge would be
            b += stroke(lid(cx), LID_W, ink)
            continue
        a0, a, a1, needle = gauge_parts(cx, v, tilt)
        b += stroke(arc(cx, EYE_Y, EYE_R, a0, a1), EYE_W, ink) + stroke(arc(cx, EYE_Y, EYE_R, a0, a), EYE_W, fill)
        b += stroke(needle, NEEDLE, ink) + f'<circle cx="{cx}" cy="{EYE_Y}" r="{HUB}" fill="{ink}"/>'
    return b + f'<path d="{NOSE}" fill="{ink}"/>' + stroke(SMILE, SMILE_W, ink)


def mark(fur=FOREST, asleep=False):
    """Free-standing mark, for use without a tile."""
    return f'<path d="{HEAD}" fill="{fur}"/>' + face(asleep=asleep)


def bare_face(asleep=False):
    """The face alone, for forest backgrounds, where the background becomes the fur."""
    return face(asleep=asleep)


def tile(radius=228, inset=0):
    """App icon. The tile itself is the fur."""
    b = rect(0, 0, 1024, 1024, radius, FOREST) + f'<g transform="translate(-61.4 -78) scale(1.12)">{face()}</g>'
    if inset:
        b = f'<g transform="translate({inset} {inset}) scale({(1024 - 2 * inset) / 1024:.6g})">{b}</g>'
    return b


# --- one-color marks --------------------------------------------------------

def _path(d):
    from fontTools.svgLib.path import parse_path
    p = pathops.Path()
    parse_path(d, p.getPen())
    return p


def _stroked(d, w):
    p = _path(d)
    p.stroke(w, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    p.convertConicsToQuads()
    return p


def _grown(d, w):
    return pathops.op(_path(d), _stroked(d, w), pathops.PathOp.UNION, fix_winding=True)


def _d(path):
    from fontTools.pens.svgPathPen import SVGPathPen
    pen = SVGPathPen(None, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
    path.draw(pen)
    return pen.getCommands()


def one_color(reversed_=False):
    """Single path. The face is always the lighter area, so the two polarities are built differently.
    The needles alone show the reading, because there is no color to fill the gauge."""
    U, X = pathops.PathOp.UNION, pathops.PathOp.DIFFERENCE
    op = lambda a, b, k: pathops.op(a, b, k, fix_winding=True)
    ink = op(_path(NOSE), _stroked(SMILE, SMILE_W), U)
    for side in (-1, 1):
        ink = op(ink, _path(stripe(side)), U)
    for cx, v, tilt in EYES:
        a0, _, a1, needle = gauge_parts(cx, v, tilt)
        ink = op(ink, _stroked(arc(cx, EYE_Y, EYE_R, a0, a1), EYE_W), U)
        ink = op(ink, _stroked(needle, NEEDLE), U)
        ink = op(ink, _path(f"M{cx-HUB} {EYE_Y}A{HUB} {HUB} 0 1 1 {cx+HUB} {EYE_Y}A{HUB} {HUB} 0 1 1 {cx-HUB} {EYE_Y}Z"), U)
    if reversed_:
        return _d(op(op(_path(HEAD), _grown(FACE, 44), X), op(_path(FACE), ink, X), U))
    return _d(op(op(_path(HEAD), _path(FACE), X), ink, U))


# --- small sizes: redrawn on the pixel grid, not scaled ----------------------
# face: centre and half-size. eye: x offset from centre, y, radius, line width, pupil radius. nose: y, half-size

SMALL = {
    16: dict(face=(8, 8.5, 7, 6), eye=(3.3, 8, 2, 1.5, .75), nose=(11.4, 1.1, .8), rad=3.5),
    20: dict(face=(10, 10.5, 8.7, 7.5), eye=(4, 10, 2.5, 1.7, .95), nose=(14.1, 1.3, .95), rad=4.5),
    24: dict(face=(12, 12.6, 10.4, 9), eye=(4.7, 12, 3, 1.9, 1.1), nose=(16.9, 1.6, 1.1), rad=5.5),
    32: dict(face=(16, 16.8, 13.8, 12), eye=(6.1, 16, 4, 2.3, 1.4), nose=(22.4, 2, 1.4), rad=7),
}


def small_face(n, mask, ink, fills, lids=False, shares=(.4, .6), scale=1.0):
    g = SMALL[n]
    cx, cy, hw, hh = g["face"]
    dx, ey, r, w, pupil = g["eye"]
    b = f'<ellipse cx="{cx}" cy="{cy}" rx="{hw}" ry="{hh}" fill="{mask}"/>'
    for i, s in enumerate((-1, 1)):
        x, tilt = cx + s * dx, 16 * s
        # stripe from the outer end of the eye to the edge of the face
        b += stroke(f"M{x + s*r*.9:.2f} {ey + r*.55:.2f}L{cx + s*(hw - .4):.2f} {ey + r*1.15:.2f}", w * 1.15, ink)
        if lids:
            b += stroke(f"M{x-r:.2f} {ey:.2f}Q{x:.2f} {ey+r*.9:.2f} {x+r:.2f} {ey:.2f}", w, ink)
            continue
        a0, a1 = START + tilt, START + tilt + SWEEP
        b += stroke(arc(round(x, 2), ey, r, a0, a1), w, ink)
        if fills[i]:
            b += stroke(arc(round(x, 2), ey, r, a0, a0 + SWEEP * shares[i]), w, fills[i])
        b += f'<circle cx="{x:.2f}" cy="{ey + r*.12:.2f}" r="{pupil}" fill="{ink}"/>'
    y, nw, nh = g["nose"]
    return b + f'<ellipse cx="{cx}" cy="{y}" rx="{nw}" ry="{nh}" fill="{ink}"/>'


def small_tile(n):
    return svg(rect(0, 0, n, n, SMALL[n]["rad"], FOREST) + small_face(n, IVORY, FOREST, (TEAL, AMBER)), n, n)


# theme name = the taskbar it sits on. The face stays light in both, so the eye colors do not change.
TRAY_COLOR = {
    "light": dict(fur=FOREST, mask="#F8F5EC", ink=FOREST, down="#1F63D6", up="#D8502F", alert="#B3261E", off="#7E8179", ring="#ECEDE8"),
    "dark": dict(fur="#6FA892", mask=IVORY, ink=FOREST, down="#1F63D6", up="#D8502F", alert="#FF8A7A", off="#7A8581", ring="#1C2120"),
    "contrast-white": dict(fur="#FFFFFF", mask="#FFFFFF", ink="#000000", down="#000000", up="#000000", alert="#FFFFFF", off="#FFFFFF", ring="#000000"),
    "contrast-black": dict(fur="#000000", mask="#FFFFFF", ink="#000000", down="#000000", up="#000000", alert="#000000", off="#000000", ring="#FFFFFF"),
}
TRAY_STATES = ("idle", "down", "up", "both", "paused", "alert")


def tray(n, theme, state):
    """No tile. Each eye is a lamp: left for download, right for upload.
    A busy eye is a solid colored dome instead of an open arc, so the state survives without color."""
    c = TRAY_COLOR[theme]
    m = n / 2
    b = f'<ellipse cx="{m}" cy="{m}" rx="{m}" ry="{m * .96:.2f}" fill="{c["off"] if state == "paused" else c["fur"]}"/>'
    ink = c["off"] if state == "paused" and theme in ("light", "dark") else c["ink"]
    s = .9  # leave a visible ring of fur
    inner = small_face(n, c["mask"], ink, (None, None), lids=state == "paused")
    cx, cy = SMALL[n]["face"][:2]
    dx, ey, r, w, _ = SMALL[n]["eye"]
    for side, on, key in ((-1, state in ("down", "both"), "down"), (1, state in ("up", "both"), "up")):
        if on:
            x, q = cx + side * dx, r + w / 2
            inner += (f'<path d="M{x-q:.2f} {ey+r*.7:.2f}V{ey:.2f}A{q:.2f} {q:.2f} 0 0 1 {x+q:.2f} {ey:.2f}V{ey+r*.7:.2f}Z" fill="{c[key]}"/>')
    b += f'<g transform="translate({cx*(1-s):.3f} {cy*(1-s):.3f}) scale({s})">{inner}</g>'
    if state == "alert":
        q, step = n * .19, max(1, n // 16)
        x = n - q - .2
        b += f'<circle cx="{x:.2f}" cy="{x:.2f}" r="{q+step:.2f}" fill="{c["ring"]}"/><circle cx="{x:.2f}" cy="{x:.2f}" r="{q:.2f}" fill="{c["alert"]}"/>'
    return svg(b, n, n)


# --- wordmark: original lettering, one 54-unit stroke ------------------------

GLYPHS = [  # path on centre lines (cap 300, x-height 204), advance, gap to next
    ("M172 52C158 18 128 0 92 0C40 0 4 30 4 74C4 116 34 134 92 148C152 162 184 182 184 226C184 272 146 300 92 300C48 300 14 280 0 244", 184, 98),
    ("M0 0V300", 0, 96),
    ("M102 96A102 102 0 1 1 101.9 96Z", 204, 74),
    ("M44 22V246C44 284 62 300 98 300H112M0 100H108", 112, 94),
    ("M0 0V300M0 194C0 134 36 96 90 96C144 96 174 132 174 190V300", 174, 108),
    ("M0 0V300H112C164 300 196 270 196 222C196 174 164 144 112 144H0M0 0H100C148 0 178 28 178 72C178 116 148 144 100 144", 196, 90),
    ("M204 96V300M102 96A102 102 0 1 1 101.9 96Z", 204, 102),
    ("M0 96V300M0 196C0 134 32 96 92 98", 92, 0),
]
WORD_W = sum(a + g for _, a, g in GLYPHS)  # centre-line width


def word(ink):
    x, out = 0, ""
    for d, a, g in GLYPHS:
        out += f'<path transform="translate({x} 0)" d="{d}"/>'
        x += a + g
    return f'<g fill="none" stroke="{ink}" stroke-width="54" stroke-linecap="round" stroke-linejoin="round">{out}</g>'
