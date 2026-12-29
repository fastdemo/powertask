#!/usr/bin/env python3
"""Builds PowerTask's macOS app icon from the original Icon Composer source.

Source:  assets/PowerTask.icon/Assets/Image.png  (1024x1024 canvas whose 570px
         tile sits in the middle; the user-supplied artwork).
Outputs: assets/AppIcon.png      1024x1024 master on Apple's standard macOS icon
                                  grid (824px tile, 100px margins, soft shadow)
         assets/AppIcon.icns     full multi-resolution Apple icon (16..1024 px)
         assets/AppIcon-256.png  256px PNG used for the live Dock icon

The opaque tile lands at 824x824 on a 1024x1024 canvas, exactly matching the
grid used by Apple's own macOS icons (Calculator, Notes, ...).
Requires: Pillow, numpy and Xcode's `iconutil` (preinstalled on macOS).
"""
from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageFilter
import numpy as np

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "assets" / "PowerTask.icon" / "Assets" / "Image.png"
OUT_PNG = ROOT / "assets" / "AppIcon.png"
OUT_DOCK_PNG = ROOT / "assets" / "AppIcon-256.png"
OUT_ICNS = ROOT / "assets" / "AppIcon.icns"
ICONSET = ROOT / "build" / "PowerTask.iconset"

CANVAS = 1024      # macOS master icon canvas (points)
TILE = 824         # standard macOS icon-body size on the 1024 canvas
OFFSET = (CANVAS - TILE) // 2
SOURCE_BOX = (227, 238, 797, 808)  # 570x570 native tile inside the source image


def build_master() -> Image.Image:
    src = Image.open(SRC).convert("RGBA")
    tile = src.crop(SOURCE_BOX)

    # Drop stray semi-transparent compression speckles outside the tile edge.
    mask = tile.getchannel("A").point(lambda a: 255 if a > 32 else 0)
    mask = mask.filter(ImageFilter.MaxFilter(5))
    clean = Image.new("RGBA", tile.size, (0, 0, 0, 0))
    clean.paste(tile, (0, 0), mask)
    tile = clean

    # Scale the native tile up to Apple's 824px grid and restore crisp edges.
    tile = tile.resize((TILE, TILE), Image.Resampling.LANCZOS)
    rgb = tile.convert("RGB").filter(ImageFilter.UnsharpMask(radius=1.4, percent=55, threshold=3))
    tile = Image.merge("RGBA", (*rgb.split(), tile.getchannel("A")))

    canvas = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))

    # Subtle neutral macOS-style drop shadow behind the tile.
    shadow_alpha = tile.getchannel("A").point(lambda a: int(a * 0.28))
    shadow = Image.new("RGBA", (CANVAS, CANVAS), (0, 0, 0, 0))
    black = Image.new("RGBA", (TILE, TILE), (0, 0, 0, 255))
    black.putalpha(shadow_alpha)
    shadow.paste(black, (OFFSET, OFFSET + 10), black)
    shadow = shadow.filter(ImageFilter.GaussianBlur(18))
    canvas.alpha_composite(shadow)
    canvas.alpha_composite(tile, (OFFSET, OFFSET))
    return canvas


def main() -> int:
    canvas = build_master()
    OUT_PNG.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(OUT_PNG, optimize=True)

    if ICONSET.exists():
        shutil.rmtree(ICONSET)
    ICONSET.mkdir(parents=True)
    sizes = [
        (16, "icon_16x16.png"), (32, "icon_16x16@2x.png"),
        (32, "icon_32x32.png"), (64, "icon_32x32@2x.png"),
        (128, "icon_128x128.png"), (256, "icon_128x128@2x.png"),
        (256, "icon_256x256.png"), (512, "icon_256x256@2x.png"),
        (512, "icon_512x512.png"), (1024, "icon_512x512@2x.png"),
    ]
    for px, name in sizes:
        canvas.resize((px, px), Image.Resampling.LANCZOS).save(ICONSET / name, optimize=True)

    subprocess.run(["iconutil", "-c", "icns", str(ICONSET), "-o", str(OUT_ICNS)], check=True)

    # 256 px master used for the runtime Dock icon (eframe viewport icon /
    # NSImage from PNG data). macOS never draws Dock or app-switcher icons
    # larger than 128 pt = 256 px on Retina displays, so this stays crisp while
    # keeping the embedded asset and decoded bitmap as small as possible.
    dock = canvas.resize((256, 256), Image.Resampling.LANCZOS)
    dock.save(OUT_DOCK_PNG, optimize=True)

    alpha = np.array(canvas.getchannel("A"))
    ys, xs = np.where(alpha >= 128)
    w, h = int(xs.max() + 1 - xs.min()), int(ys.max() + 1 - ys.min())
    print(f"master: {OUT_PNG} ({CANVAS}x{CANVAS}), opaque tile {w}x{h} at ({int(xs.min())},{int(ys.min())})")
    if (w, h) != (TILE, TILE):
        print(f"unexpected tile size: expected {TILE}x{TILE}", file=sys.stderr)
        return 1
    print(f"icns:   {OUT_ICNS} ({OUT_ICNS.stat().st_size} bytes)")
    print(f"dock:   {OUT_DOCK_PNG} (256x256, {OUT_DOCK_PNG.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
