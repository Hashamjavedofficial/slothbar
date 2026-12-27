"""Geometry of the SlothBar mark. Every brand asset is generated from this file."""
import math
import pathops

FOREST, FUR, IVORY = "#17352B", "#2D5C4A", "#F4EFE2"
TEAL, TEAL_DEEP = "#5DB0A2", "#3F8F86"
AMBER, AMBER_DEEP = "#E9AE3C", "#E0A030"
MOSS = "#4E8573"

HEAD = "M0-150C95-150 190-105 190 10C190 105 105 160 0 160C-105 160-190 105-190 10C-190-105-95-150 0-150Z"
PATCH_L = "M-60-38C-20-30-22 28-62 46C-100 64-176 92-184 58C-190 20-118-50-60-38Z"
PATCH_R = "M60-38C20-30 22 28 62 46C100 64 176 92 184 58C190 20 118-50 60-38Z"
NOSE = "M-40 52C-40 34 40 34 40 52C40 76 18 88 0 88C-18 88-40 76-40 52Z"
SMILE = "M-46 112C-22 130 22 130 46 112"


def svg(body, w=1024, h=1024, title=None):
    t = f"<title>{title}</title>" if title else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:g} {h:g}">{t}{body}</svg>\n'


def rect(x, y, w, h, r, fill):
    return f'<rect x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" rx="{r:g}" fill="{fill}"/>'


def face(cx, cy, s, mask, ink, asleep=False):
    if asleep:
        eyes = "".join(
            f'<path d="M{x-19} 4Q{x} 22 {x+19} 4" fill="none" stroke="{mask}" stroke-width="11" stroke-linecap="round"/>'
            for x in (-72, 72))
    else:
        eyes = f'<circle cx="-72" cy="6" r="17" fill="{mask}"/><circle cx="72" cy="6" r="17" fill="{mask}"/>'
    return (f'<g transform="translate({cx} {cy}) scale({s})"><path d="{HEAD}" fill="{mask}"/>'
            f'<path d="{PATCH_L}" fill="{ink}"/><path d="{PATCH_R}" fill="{ink}"/>{eyes}'
            f'<path d="{NOSE}" fill="{ink}"/>'
            f'<path d="{SMILE}" fill="none" stroke="{ink}" stroke-width="13" stroke-linecap="round"/></g>')


def body_path(top):
    """Head and both arms. Outer edges drop straight from the bar; inner edges leave a notch beside the crown."""
    o, i = 136, 336
    m = lambda x: 1024 - x
    return (f"M{o} {top}V610C{o} 838 300 972 512 972C724 972 {m(o)} 838 {m(o)} 610V{top}H{m(i)}V392"
            f"C{m(i)} 414 {m(i)-22} 420 {m(i)-42} 412C604 386 560 376 512 376C464 376 420 386 {i+42} 412"
            f"C{i+22} 420 {i} 414 {i} 392V{top}Z")


def claws(xs, top, heights, below, w, fill):
    return "".join(rect(x - w / 2, top - h, w, h + below, w / 2, fill) for x, h in zip(xs, heights))


LEFT, RIGHT = (162, 236, 310), (714, 788, 862)


def mark(fur=FOREST, bar=TEAL_DEEP, claw=None, graph=AMBER_DEEP, mask=IVORY, ink=FOREST, asleep=False):
    """Free-standing mark, for use without a tile."""
    by, bh = 206, 66
    return (f'<path d="{body_path(by + bh - 1)}" fill="{fur}"/>' + rect(24, by, 976, bh, bh / 2, bar)
            + claws(LEFT, by, (46, 46, 46), bh + 50, 52, claw or fur)
            + claws(RIGHT, by, (46, 46, 46) if asleep else (46, 96, 146), bh + 50, 52, graph)
            + face(512, 672, 1.58, mask, ink, asleep))


def tile(radius=228, inset=0):
    """App icon. The bar runs edge to edge, like a taskbar."""
    by, bh = 226, 66
    b = (f'<clipPath id="t">{rect(0, 0, 1024, 1024, radius, "#000")}</clipPath><g clip-path="url(#t)">'
         + rect(0, 0, 1024, 1024, 0, FOREST) + f'<path d="{body_path(by + 20)}" fill="{FUR}"/>'
         + rect(0, by, 1024, bh, 0, TEAL)
         + claws((166, 236, 306), by, (46, 46, 46), bh + 46, 48, IVORY)
         + claws((718, 788, 858), by, (46, 92, 138), bh + 46, 48, AMBER)
         + face(512, 672, 1.58, IVORY, FOREST) + "</g>")
    if inset:
        s = (1024 - 2 * inset) / 1024
        b = f'<g transform="translate({inset} {inset}) scale({s:.6g})">{b}</g>'
    return b


# --- one-color marks -------------------------------------------------------

def _parse(d, s=1.0, tx=0.0, ty=0.0):
    from fontTools.svgLib.path import parse_path
    from fontTools.pens.transformPen import TransformPen
    p = pathops.Path()
    parse_path(d, TransformPen(p.getPen(), (s, 0, 0, s, tx, ty)))
    return p


def _capsule(x, y, w, h):
    r = w / 2
    k = r * 0.5523
    return _parse(f"M{x} {y+r}C{x} {y+r-k} {x+r-k} {y} {x+r} {y}C{x+r+k} {y} {x+w} {y+r-k} {x+w} {y+r}V{y+h-r}"
                  f"C{x+w} {y+h-r+k} {x+r+k} {y+h} {x+r} {y+h}C{x+r-k} {y+h} {x} {y+h-r+k} {x} {y+h-r}Z")


def _circle(cx, cy, r):
    return _capsule(cx - r, cy - r, 2 * r, 2 * r)


def _d(path):
    from fontTools.pens.svgPathPen import SVGPathPen
    pen = SVGPathPen(None, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
    path.draw(pen)
    return pen.getCommands()


def one_color(reversed_=False):
    """Single path. The face mask is always the lighter area, so the two polarities are built differently."""
    U, X = pathops.PathOp.UNION, pathops.PathOp.DIFFERENCE
    op = lambda a, b, k: pathops.op(a, b, k, fix_winding=True)
    s, cx, cy, by, bh = 1.58, 512, 672, 206, 66
    f = lambda d: _parse(d, s, cx, cy)
    smile = f(SMILE)
    smile.stroke(13 * s, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    smile.convertConicsToQuads()
    ink = op(op(f(PATCH_L), f(PATCH_R), U), op(f(NOSE), smile, U), U)
    for ex in (-72, 72):
        ink = op(ink, _circle(cx + ex * s, cy + 6 * s, 17 * s), X)
    paws = pathops.Path()
    for xs, hs in ((LEFT, (46, 46, 46)), (RIGHT, (46, 96, 146))):
        for x, h in zip(xs, hs):
            paws = op(paws, _capsule(x - 26, by - h, 52, h + bh + 50), U)
    bar = pathops.Path()
    for x, w in ((24, 94), (354, 316), (906, 94)):
        bar = op(bar, _capsule(x, by, w, bh) if w <= bh else _parse(
            f"M{x+33} {by}H{x+w-33}C{x+w+11} {by} {x+w+11} {by+bh} {x+w-33} {by+bh}H{x+33}C{x-11} {by+bh} {x-11} {by} {x+33} {by}Z"), U)
    if reversed_:
        gap = _parse(HEAD, s + .13, cx, cy)
        shape = op(op(_parse(body_path(by + bh + 14)), gap, X), op(f(HEAD), ink, X), U)
    else:
        shape = op(op(_parse(body_path(by + bh + 14)), f(HEAD), X), ink, U)
    return _d(op(op(shape, paws, U), bar, U))


# --- small sizes: redrawn on the pixel grid, not scaled ----------------------

SMALL_TILE = {
    16: dict(rad=3.5, by=3, bh=2, cw=1, l=(2, 4, 6), r=(9, 11, 13), up=(1, 2, 3), bot=6, arm=(2, 14), face=(8, 10.75, 5.5, 4.4), eye=0, nose=1.05, notch=6),
    20: dict(rad=4.5, by=4, bh=2, cw=1, l=(3, 5, 7), r=(12, 14, 16), up=(1, 2, 3), bot=7, arm=(3, 17), face=(10, 13.25, 6.6, 5.2), eye=0, nose=1.1, notch=8),
    24: dict(rad=5.5, by=5, bh=2, cw=1, l=(4, 6, 8), r=(15, 17, 19), up=(1, 2, 4), bot=8, arm=(3, 21), face=(12, 16, 7.8, 6.2), eye=.7, nose=1.05, notch=9),
    32: dict(rad=7, by=7, bh=2, cw=2, l=(4, 7, 10), r=(20, 23, 26), up=(1, 3, 5), bot=11, arm=(4, 28), face=(16, 21, 10, 7.8), eye=1, nose=1, notch=12),
}


def small_face(cx, cy, hw, hh, mask, ink, eye, nose):
    q = f'<ellipse cx="{cx}" cy="{cy}" rx="{hw:.2f}" ry="{hh:.2f}" fill="{mask}"/>'
    for s in (-1, 1):
        x, y = cx + s * hw * .6, cy + hh * .02
        q += (f'<ellipse cx="{x:.2f}" cy="{y:.2f}" rx="{hw*.42:.2f}" ry="{hh*.25:.2f}" '
              f'transform="rotate({s*27} {x:.2f} {y:.2f})" fill="{ink}"/>')
        if eye:
            q += f'<circle cx="{cx+s*hw*.44:.2f}" cy="{cy-hh*.08:.2f}" r="{eye}" fill="{mask}"/>'
    return q + f'<ellipse cx="{cx}" cy="{cy+hh*.4:.2f}" rx="{hw*.19*nose:.2f}" ry="{hh*.15*nose:.2f}" fill="{ink}"/>'


def small_tile(n):
    g = SMALL_TILE[n]
    a, z = g["arm"]
    cx, cy, hw, hh = g["face"]
    top, bot = g["by"] + g["bh"], min(n - .4, cy + hh + n / 26)
    li = g["l"][2] + g["cw"]
    b = rect(0, 0, n, n, g["rad"], FOREST)
    b += (f'<path d="M{a} {top}V{cy}C{a} {cy+hh*.8:.2f} {cx-hw*.65:.2f} {bot:.2f} {cx} {bot:.2f}'
          f'C{cx+hw*.65:.2f} {bot:.2f} {z} {cy+hh*.8:.2f} {z} {cy}V{top}H{n-li}V{g["notch"]}H{li}V{top}Z" fill="{FUR}"/>')
    b += rect(0, g["by"], n, g["bh"], 0, TEAL)
    for i in range(3):
        b += rect(g["l"][i], g["by"] - 1, g["cw"], g["bot"] - g["by"] + 1, 0, IVORY)
        t = g["by"] - g["up"][i]
        b += rect(g["r"][i], t, g["cw"], g["bot"] - t, 0, AMBER)
    return svg(b + small_face(cx, cy, hw, hh, IVORY, FOREST, g["eye"], g["nose"]), n, n)


TRAY = {
    16: dict(by=1, bh=2, paw=3, px=2, face=(8, 10, 6, 5), crown=5, nose=1.05, eye=0),
    20: dict(by=1, bh=3, paw=4, px=2, face=(10, 12.5, 7.5, 6.2), crown=6, nose=1.1, eye=0),
    24: dict(by=2, bh=3, paw=5, px=2, face=(12, 15, 9, 7.5), crown=7, nose=1.05, eye=.8),
    32: dict(by=3, bh=4, paw=6, px=3, face=(16, 20, 11.8, 9.6), crown=10, nose=1, eye=1.1),
}
# theme name = the taskbar it sits on
TRAY_COLOR = {
    "light": dict(fur=FOREST, mask="#F8F5EC", ink=FOREST, bar="#6F7975", down="#154FAF", up="#D8604A", alert="#B3261E", off="#7E8179"),
    "dark": dict(fur="#6FA892", mask=IVORY, ink=FOREST, bar="#B9BDB6", down="#4A9CFF", up="#FF7A45", alert="#FF8A7A", off="#7A8581"),
    "contrast-white": dict(fur="#FFFFFF", mask="#FFFFFF", ink="#000000", bar="#FFFFFF", down="#FFFFFF", up="#FFFFFF", alert="#FFFFFF", off="#FFFFFF"),
    "contrast-black": dict(fur="#000000", mask="#FFFFFF", ink="#000000", bar="#000000", down="#000000", up="#000000", alert="#000000", off="#000000"),
}
TRAY_STATES = ("idle", "down", "up", "both", "paused", "alert")


def tray(n, theme, state):
    """No tile. Each paw is one block. The bar is the activity lamp: left half download, right half upload.
    An active half is also one grid step thicker, so the state survives without color."""
    g, c = TRAY[n], TRAY_COLOR[theme]
    step = max(1, n // 16)
    dn, up = state in ("down", "both"), state in ("up", "both")
    fur = c["off"] if state == "paused" else c["fur"]
    m, by, bh = n / 2, g["by"], g["bh"]
    if state == "paused":
        b = rect(0, by, g["px"], bh, 0, c["off"]) + rect(n - g["px"], by, g["px"], bh, 0, c["off"])
    else:
        b = rect(0, by, m, bh + step * dn, 0, c["down"] if dn else c["bar"])
        b += rect(m, by, m, bh + step * up, 0, c["up"] if up else c["bar"])
    a, w = g["px"], g["paw"]
    cx, cy, hw, hh = g["face"]
    bot = min(n, cy + hh + n / 18)
    b += (f'<path d="M{a} {by-1}V{cy}C{a} {cy+hh*.85:.2f} {cx-hw*.6:.2f} {bot:.2f} {cx} {bot:.2f}'
          f'C{cx+hw*.6:.2f} {bot:.2f} {n-a} {cy+hh*.85:.2f} {n-a} {cy}V{by-1}H{n-a-w}V{g["crown"]}H{a+w}V{by-1}Z" fill="{fur}"/>')
    ink = c["off"] if state == "paused" and theme == "light" else c["ink"]
    b += small_face(cx, cy, hw * .92, hh * .9, c["mask"], ink, g["eye"], g["nose"])
    if state == "alert":
        r = n * .19
        ring = {"light": "#F3F3F3", "dark": "#1C1C1C", "contrast-white": "#000000", "contrast-black": "#FFFFFF"}[theme]
        x = y = n - r - .2
        b += f'<circle cx="{x:.2f}" cy="{y:.2f}" r="{r+step:.2f}" fill="{ring}"/><circle cx="{x:.2f}" cy="{y:.2f}" r="{r:.2f}" fill="{c["alert"]}"/>'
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
