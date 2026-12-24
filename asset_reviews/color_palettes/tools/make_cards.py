"""Preview pictures: a named swatch card per palette and an overview per style. Needs the Inter font (OFL)."""
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from build_palettes import RAMPS, make_palette, rgb_hex
from palette_data import GLOWS, STEPS, THEMES

ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
FONTS = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("/usr/share/fonts/opentype/inter")
BG, INK, DIM = (32, 33, 36), (240, 240, 240), (165, 167, 172)


def font(weight, size):
    return ImageFont.truetype(str(FONTS / f"Inter-{weight}.otf"), size)


def rgb(c):
    return tuple(int(round(float(v) * 255)) for v in c)


def nice(theme):
    return theme.replace("_", " ").capitalize()


def card(style, theme):
    pal = make_palette(style, theme)
    cw, ch, lab = 88, 50, 128
    im = Image.new("RGB", (2 * (lab + 8 * cw) + 120, 150 + 16 * (ch + 8) + 30), BG)
    d = ImageDraw.Draw(im)
    d.text((40, 28), f"{style.capitalize()} palette: {nice(theme)}", font=font("SemiBold", 34), fill=INK)
    small, name = font("Medium", 13), font("SemiBold", 17)
    for i, r in enumerate(RAMPS):
        x0, y = 40 + (i // 16) * (lab + 8 * cw + 40), 120 + (i % 16) * (ch + 8)
        d.text((x0, y + 15), r, font=name, fill=INK)
        for s, c in enumerate(pal[r]):
            x = x0 + lab + s * cw
            if i % 16 == 0:
                d.text((x + 6, y - 22), f"{s} {STEPS[s]}", font=small, fill=DIM)
            d.rectangle([x, y, x + cw - 1, y + ch - 1], fill=rgb(c))
            lum = 0.2126 * c[0] ** 2.2 + 0.7152 * c[1] ** 2.2 + 0.0722 * c[2] ** 2.2
            col = (0, 0, 0) if lum > 0.2 else (255, 255, 255)
            d.text((x + 6, y + ch - 20), rgb_hex(c), font=small, fill=col)
            if r == "glow":
                d.text((x + 6, y + 6), GLOWS[s], font=small, fill=col)
    im.save(ROOT / style / "previews" / f"card_{style}_{theme}.png")


for style, themes in THEMES.items():
    for t in themes:
        card(style, t)
    w, h = 900, 720
    im = Image.new("RGB", (3 * w + 40, 2 * (h + 70) + 20), BG)
    d = ImageDraw.Draw(im)
    for i, t in enumerate(themes):
        x, y = 10 + (i % 3) * (w + 10), 10 + (i // 3) * (h + 70)
        im.paste(Image.open(ROOT / style / "previews" / f"diorama_{style}_{t}.jpg").resize((w, h), Image.LANCZOS), (x, y))
        d.text((x + 6, y + h + 12), nice(t), font=font("SemiBold", 30), fill=INK)
    x, y = 10 + 2 * (w + 10), 10 + h + 70  # sixth tile: the five sheets
    for i, t in enumerate(themes):
        sh = Image.open(ROOT / style / "textures" / f"palette_{style}_{t}.png").resize((284, 284), Image.NEAREST)
        im.paste(sh, (x + (i % 3) * 300, y + (i // 3) * 340))
        d.text((x + (i % 3) * 300, y + (i // 3) * 340 + 294), nice(t), font=font("Medium", 20), fill=DIM)
    im.save(ROOT / style / "previews" / f"overview_{style}.jpg", quality=92)
