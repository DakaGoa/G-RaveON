#!/usr/bin/env python3
"""Every brand image made from the hero art: the link-preview card and the installation icons.

The card (1200x630) is what a shared link shows; the icons (PWA 192/512 and the 1024 master
`cargo tauri icon assets/app-icon.png` builds the app and Android icons from) are the logo. All from
`ui/public/hero-globe.webp`, so run this after changing that picture; the deploy runs it too, so the
card can't go stale. The planet sits centred in 1200x630, which means a square thumbnail crop
(Telegram, Discord, Messenger) frames it exactly.
"""
import pathlib
import sys

try:
    from PIL import Image, ImageDraw, ImageFilter, ImageOps
except ImportError:
    sys.exit("This script needs Pillow: python3 -m pip install pillow")

SITE = "https://dakagoa.github.io/G-RaveON"
ROOT = pathlib.Path(__file__).resolve().parent.parent
ART = ROOT / "ui" / "public" / "hero-globe.webp"
PWA = ROOT / "ui" / "public" / "pwa"
ICON = ROOT / "assets" / "app-icon.png"

W, H = 1200, 630
SIZE = 630  # the planet's square, centred: what a square thumbnail crop shows
RADIUS = 44
CENTER_COLOR = (34, 10, 62)
EDGE_COLOR = (5, 1, 11)
ICON_SIZES = (1024, 512, 192)


def rounded(size, radius):
    """A white mask of a rounded square, for clipping the art's corners."""
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size - 1, size - 1), radius=radius, fill=255)
    return mask


def card(art):
    """The 1200x630 link-preview card: the planet on a dark violet glow."""
    glow = Image.radial_gradient("L").resize((W, H), Image.LANCZOS)
    canvas = Image.composite(
        Image.new("RGBA", (W, H), CENTER_COLOR + (255,)),
        Image.new("RGBA", (W, H), EDGE_COLOR + (255,)),
        glow,
    )

    x, y = (W - SIZE) // 2, (H - SIZE) // 2

    # Soft drop shadow, so the planet sits on the backdrop rather than being pasted on it.
    shadow_mask = Image.new("L", (W, H), 0)
    ImageDraw.Draw(shadow_mask).rounded_rectangle(
        (x - 8, y + 12, x + SIZE + 8, y + SIZE + 20), radius=RADIUS + 8, fill=190
    )
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 255))
    shadow.putalpha(shadow_mask.filter(ImageFilter.GaussianBlur(20)))
    canvas.alpha_composite(shadow)

    plated = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    plated.paste(art, (0, 0), rounded(SIZE, RADIUS))
    canvas.alpha_composite(plated, (x, y))
    return canvas.convert("RGB")


def main():
    if not ART.exists():
        sys.exit(f"No hero art to build the brand images from: {ART}")

    art = Image.open(ART).convert("RGBA")
    written = []

    out = PWA / "og-image.jpg"
    out.parent.mkdir(parents=True, exist_ok=True)
    card(ImageOps.fit(art, (SIZE, SIZE), Image.LANCZOS)).save(
        out, "JPEG", quality=90, optimize=True, progressive=True
    )
    written.append(out)

    # Full bleed, no rounded corners: the platforms crop and round their own icons, and a
    # rounded corner inside the art would show as a ring in Android's maskable cut.
    for size in ICON_SIZES:
        target = ICON if size == 1024 else PWA / f"{size}x{size}.png"
        target.parent.mkdir(parents=True, exist_ok=True)
        ImageOps.fit(art, (size, size), Image.LANCZOS).convert("RGB").save(target, "PNG", optimize=True)
        written.append(target)

    assert all(p.stat().st_size for p in written) and Image.open(out).size == (W, H)
    for p in written:
        print(f"{p.relative_to(ROOT)}: {Image.open(p).size}, {p.stat().st_size} bytes")
    print(f"og:image is {SITE}/pwa/{out.name}")


if __name__ == "__main__":
    main()
