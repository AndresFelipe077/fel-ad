#!/usr/bin/env python3
"""Genera los PNG de los íconos (misma geometría que los .svg) con PIL.

ImageMagick no renderiza bien degradados ni transparencias de SVG, así que
dibujamos aquí a 1024 px y reducimos con Lanczos para cada tamaño.
Uso: python3 assets/icons/render.py
"""
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
S = 2  # escala: diseño en 512, lienzo en 1024
SIZES = [16, 24, 32, 48, 64, 128, 256, 512]


def hexrgb(h, a=255):
    h = h.lstrip("#")
    return tuple(int(h[i : i + 2], 16) for i in (0, 2, 4)) + (a,)


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def gradient(stops):
    """Degradado diagonal (arriba-izquierda → abajo-derecha)."""
    n = 512 * S
    img = Image.new("RGBA", (n, n))
    px = img.load()
    for y in range(n):
        for x in range(n):
            t = (x + y) / (2 * (n - 1))
            for (o0, c0), (o1, c1) in zip(stops, stops[1:]):
                if o0 <= t <= o1:
                    px[x, y] = lerp(c0, c1, (t - o0) / (o1 - o0))
                    break
    return img


def base(stops):
    n = 512 * S
    bg = gradient([(o, hexrgb(c)) for o, c in stops])
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle([28 * S, 28 * S, 484 * S, 484 * S], radius=104 * S, fill=255)
    out = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    out.paste(bg, (0, 0), mask)
    # Brillo superior suave
    shine = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    sp = shine.load()
    for y in range(28 * S, 256 * S):
        a = round(56 * (1 - (y - 28 * S) / (228 * S)))
        for x in range(n):
            sp[x, y] = (255, 255, 255, a)
    smask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(smask).rounded_rectangle([28 * S, 28 * S, 484 * S, 484 * S], radius=104 * S, fill=255)
    shine.putalpha(Image.composite(shine.getchannel("A"), Image.new("L", (n, n), 0), smask))
    return Image.alpha_composite(out, shine)


def layer(draw_fn):
    n = 512 * S
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    draw_fn(ImageDraw.Draw(im))
    return im


def sc(*v):
    return [x * S for x in v]


def fel_ad():
    img = base([(0.0, "#3d9bff"), (0.55, "#2f6cf0"), (1.0, "#5e5ce6")])
    rows = [(150, 210, "#30d158", 322), (241, 100, "#ffd60a", 200), (332, 168, "#ff9f0a", 282)]

    def tracks(d):
        for y, fill, col, _ in rows:
            d.rounded_rectangle(sc(112, y, 400, y + 30), radius=15 * S, fill=(255, 255, 255, 72))
            d.rounded_rectangle(sc(112, y, 112 + fill, y + 30), radius=15 * S, fill=hexrgb(col))

    def knobs(d):
        for y, _, _, kx in rows:
            cy = y + 15
            d.ellipse(sc(kx - 38, cy - 34, kx + 38, cy + 42), fill=(0, 0, 0, 46))  # sombra
            d.ellipse(sc(kx - 38, cy - 38, kx + 38, cy + 38), fill=(255, 255, 255, 255))

    img = Image.alpha_composite(img, layer(tracks))
    return Image.alpha_composite(img, layer(knobs))


def devcheck():
    img = base([(0.0, "#34d97a"), (1.0, "#0e9f8f")])

    def cam(d):
        d.rounded_rectangle(sc(104, 168, 354, 344), radius=40 * S, fill=(255, 255, 255, 255))
        d.polygon([(354 * S, 222 * S), (424 * S, 184 * S), (432 * S, 196 * S), (432 * S, 316 * S),
                   (424 * S, 328 * S), (354 * S, 290 * S)], fill=(255, 255, 255, 255))
        d.ellipse(sc(229 - 52, 256 - 52, 229 + 52, 256 + 52), fill=hexrgb("#0e9f8f"))
        d.ellipse(sc(229 - 28, 256 - 28, 229 + 28, 256 + 28), fill=(255, 255, 255, 230))

    def badge(d):
        d.ellipse(sc(372 - 62, 364 - 62, 372 + 62, 364 + 62), fill=(0, 0, 0, 46))
        d.ellipse(sc(372 - 62, 358 - 62, 372 + 62, 358 + 62), fill=(255, 255, 255, 255))
        d.line(sc(342, 358, 364, 380, 404, 336), fill=hexrgb("#1fbf75"), width=20 * S, joint="curve")
        for x, y in [(342, 358), (404, 336)]:
            d.ellipse(sc(x - 10, y - 10, x + 10, y + 10), fill=hexrgb("#1fbf75"))

    img = Image.alpha_composite(img, layer(cam))
    return Image.alpha_composite(img, layer(badge))


if __name__ == "__main__":
    for name, fn in [("fel-ad", fel_ad), ("devcheck", devcheck)]:
        big = fn()
        for s in SIZES:
            out = HERE / "png" / f"{s}x{s}"
            out.mkdir(parents=True, exist_ok=True)
            big.resize((s, s), Image.LANCZOS).save(out / f"{name}.png", optimize=True)
        print(f"✓ {name}")
