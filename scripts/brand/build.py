"""Rebuild every brand asset. From the repository root:

    pip install -r scripts/brand/requirements.txt
    npm ci --prefix scripts/brand
    python scripts/brand/build.py
"""
import io, json, pathlib, subprocess, tempfile
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from PIL import Image
import mark as M
from icons import ICONS, icon_svg

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BRAND, STORE, TRAY, UI = ROOT / "assets/brand", ROOT / "assets/brand/store", ROOT / "assets/icons/tray", ROOT / "assets/icons/ui"


def render(jobs):
    """jobs: list of (svg, width). Returns RGBA images."""
    with tempfile.TemporaryDirectory() as t:
        spec = [dict(svg=s, width=w, png=f"{t}/{i}.png") for i, (s, w) in enumerate(jobs)]
        subprocess.run(["node", str(HERE / "render.mjs")], input=json.dumps(spec).encode(), check=True)
        return [Image.open(io.BytesIO(pathlib.Path(j["png"]).read_bytes())).convert("RGBA") for j in spec]


def outline(text, font, size, x, y, fill, tracking=0):
    """Text as paths, so an SVG never depends on an installed font."""
    f = TTFont(ROOT / "assets/fonts" / font)
    gs, cmap, s, out = f.getGlyphSet(), f.getBestCmap(), size / f["head"].unitsPerEm, ""
    for ch in text:
        g = gs[cmap[ord(ch)]]
        pen = SVGPathPen(gs, ntos=lambda v: f"{v:.1f}")
        g.draw(TransformPen(pen, (s, 0, 0, -s, x, y)))
        out += pen.getCommands()
        x += g.width * s + tracking
    return f'<path d="{out}" fill="{fill}"/>'


def lockup(mark, ink):
    s = 1.28
    x = 1024 + 96 + 27 * s
    w = x + M.WORD_W * s + 27 * s + 24
    return M.svg(f'{mark}<g transform="translate({x:.1f} 320) scale({s})">{M.word(ink)}</g>', round(w), 1024, "SlothBar")


def scene(w, h, s, mx, my, wx, wy, ws, tag, tagsize):
    """The face on forest. The background is the fur."""
    b = M.rect(0, 0, w, h, 0, M.FOREST) + f'<g transform="translate({mx} {my}) scale({s})">{M.bare_face()}</g>'
    b += f'<g transform="translate({wx} {wy}) scale({ws})">{M.word(M.IVORY)}</g>'
    return M.svg(b + outline(tag, "IBMPlexSans-Regular.ttf", tagsize, wx - 20 * ws, wy + 300 * ws + tagsize * 1.75, "#C9D6CC"), w, h)


def main():
    for d in (BRAND, STORE, TRAY, UI):
        d.mkdir(parents=True, exist_ok=True)
    light = M.mark()
    dark = M.mark(fur=M.MOSS)
    mono, rev = M.one_color(), M.one_color(True)
    files = {
        "logo.svg": lockup(light, M.FOREST),
        "logo-light.svg": lockup(light, M.FOREST),
        "logo-dark.svg": lockup(dark, M.IVORY),
        "logo-monochrome.svg": lockup(f'<path d="{mono}" fill="currentColor"/>', "currentColor"),
        "logomark.svg": M.svg(light, title="SlothBar"),
        "logomark-dark.svg": M.svg(dark, title="SlothBar"),
        "logomark-monochrome.svg": M.svg(f'<path d="{mono}" fill="currentColor"/>', title="SlothBar"),
        "logomark-monochrome-reversed.svg": M.svg(f'<path d="{rev}" fill="#FFFFFF"/>', title="SlothBar"),
        "logomark-asleep.svg": M.svg(M.mark(asleep=True), title="SlothBar, paused"),
        "logomark-asleep-dark.svg": M.svg(M.mark(fur=M.MOSS, asleep=True), title="SlothBar, paused"),
        "wordmark.svg": M.svg(f'<g transform="translate(27 27)">{M.word(M.FOREST)}</g>', M.WORD_W + 54, 354, "SlothBar"),
        "logomark-face.svg": M.svg(M.bare_face(), title="SlothBar"),
        "app-icon.svg": M.svg(M.tile(), title="SlothBar"),
    }
    for n in M.SMALL:
        files[f"app-icon-{n}.svg"] = M.small_tile(n)
    for name, s in files.items():
        (BRAND / name).write_text(s, encoding="utf-8", newline="\n")

    big, mac = M.svg(M.tile()), M.svg(M.tile(inset=100))
    # small icon sizes come from their own drawings; 40 px reuses the 20 px drawing at 2x
    src = {16: (M.small_tile(16), 16), 20: (M.small_tile(20), 20), 24: (M.small_tile(24), 24), 32: (M.small_tile(32), 32),
           40: (M.small_tile(20), 40), 48: (big, 48), 64: (big, 64), 128: (big, 128), 256: (big, 256)}
    ico = dict(zip(src, render(list(src.values()))))
    ico[256].save(BRAND / "windows.ico", sizes=[(n, n) for n in ico], append_images=[ico[n] for n in ico if n != 256])

    macs = dict(zip((32, 64, 128, 256, 512, 1024), render([(mac, n) for n in (32, 64, 128, 256, 512, 1024)])))
    macs[1024].save(BRAND / "macos.icns", append_images=[macs[n] for n in macs if n != 1024])

    banner = scene(1280, 320, .36, 90, -30, 520, 90, .38, "Everything at a glance.", 32)
    social = scene(1280, 640, .62, 10, -7, 650, 238, .31, "Everything at a glance.", 36)
    app, linux, bn, so, tl, td = render([(big, 1024), (big, 512), (banner, 2560), (social, 1280),
                                         (M.tray(32, "light", "idle"), 32), (M.tray(32, "dark", "idle"), 32)])
    app.save(BRAND / "app-icon.png"); linux.save(BRAND / "linux.png")
    bn.convert("RGB").save(BRAND / "github-banner.png"); so.convert("RGB").save(BRAND / "social-preview.png")
    tl.save(BRAND / "tray-light.png"); td.save(BRAND / "tray-dark.png")

    # The Microsoft Store package. A tile has room around the icon, and the other images have none.
    names, jobs = [], []
    for scale in (100, 200, 400):
        names.append(f"Square150x150Logo.scale-{scale}.png"); jobs.append((M.svg(M.tile(inset=172)), 150 * scale // 100))
        names.append(f"Square44x44Logo.scale-{scale}.png"); jobs.append((big, 44 * scale // 100))
        names.append(f"StoreLogo.scale-{scale}.png"); jobs.append((big, 50 * scale // 100))
    for n, im in zip(names, render(jobs)):
        im.save(STORE / n)
    for n in (16, 20, 24, 32, 48, 256):
        for form in ("", "_altform-unplated", "_altform-lightunplated"):
            ico[n].save(STORE / f"Square44x44Logo.targetsize-{n}{form}.png")

    names, jobs = [], []
    for theme in M.TRAY_COLOR:
        for state in M.TRAY_STATES:
            for size, grid in ((16, 16), (20, 20), (24, 24), (32, 32), (40, 20), (48, 24)):
                names.append(f"{theme}-{state}-{size}.png"); jobs.append((M.tray(grid, theme, state), size))
    for n, im in zip(names, render(jobs)):
        im.save(TRAY / n)
    for n in ICONS:
        (UI / f"{n}.svg").write_text(icon_svg(n), encoding="utf-8", newline="\n")
    print(f"{len(files)} SVG masters, {len(names)} tray images, {len(ICONS)} interface icons")


if __name__ == "__main__":
    main()
