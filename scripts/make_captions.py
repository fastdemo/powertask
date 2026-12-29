#!/usr/bin/env python3
"""Pre-renders the toolbar captions into a small RGBA strip.

The six toolbar buttons and the red *Rec* label never change, so drawing them
with a system font at runtime would only keep a multi-megabyte font file in
memory for the whole life of the app. Instead the captions are rasterised once
at 2x with San Francisco (NSFont system font) into

    assets/bitmaps/captions_2x.rgba

Layout: 7 cells of 92x48 px (46x24 pt at 2x): Open, Save, Rec, Play, Export,
Settings, *Rec*. Pixels are white with the glyph coverage in the alpha channel;
the app tints each cell with the caption colour when it draws it.

Requires: PyObjC (AppKit, Quartz) and Pillow, both available with the system
Python used for the rest of the tooling.
"""
from __future__ import annotations

import sys
from pathlib import Path

import AppKit
import Quartz
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "bitmaps" / "captions_2x.rgba"

LABELS = ["Open", "Save", "Rec", "Play", "Export", "Settings", "*Rec*"]
CELL_W = 92     # 46 pt at 2x
CELL_H = 48     # 24 pt at 2x
FONT_PX = 21.0  # 10.5 pt at 2x: matches the original caption widths
OPTICAL_DY = -4.5  # measured offset so ink centres on the caption baseline


def render_strip() -> Image.Image:
    width = CELL_W * len(LABELS)
    rep = AppKit.NSBitmapImageRep.alloc(
    ).initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel_(
        None, width, CELL_H, 8, 4, True, False, AppKit.NSDeviceRGBColorSpace, width * 4, 32
    )
    ctx = AppKit.NSGraphicsContext.graphicsContextWithBitmapImageRep_(rep)
    AppKit.NSGraphicsContext.saveGraphicsState()
    AppKit.NSGraphicsContext.setCurrentContext_(ctx)
    cg = AppKit.NSGraphicsContext.currentContext().CGContext()
    # Grayscale antialiasing without font smoothing reproduces the lighter
    # stroke weight of the original captions.
    Quartz.CGContextSetShouldSmoothFonts(cg, False)
    Quartz.CGContextSetShouldAntialias(cg, True)
    # Start from a fully transparent bitmap (AppKit does not guarantee zeroed memory).
    AppKit.NSColor.clearColor().set()
    AppKit.NSRectFill(AppKit.NSMakeRect(0, 0, width, CELL_H))

    font = AppKit.NSFont.systemFontOfSize_(FONT_PX)
    attrs = {AppKit.NSFontAttributeName: font, AppKit.NSForegroundColorAttributeName: AppKit.NSColor.whiteColor()}
    for i, label in enumerate(LABELS):
        s = AppKit.NSAttributedString.alloc().initWithString_attributes_(label, attrs)
        size = s.size()
        # Center on the cap height inside the cell, adjusted by the measured
        # optical offset so the ink lands on the caption baseline.
        y = (CELL_H - font.capHeight()) / 2.0 + OPTICAL_DY
        x = i * CELL_W + (CELL_W - size.width) / 2.0
        s.drawAtPoint_((x, y))
    AppKit.NSGraphicsContext.restoreGraphicsState()

    data = rep.representationUsingType_properties_(AppKit.NSBitmapImageFileTypePNG, {})
    tmp = OUT.with_suffix(".tmp.png")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    data.writeToFile_atomically_(str(tmp), True)
    img = Image.open(tmp).convert("RGBA")
    tmp.unlink()
    return img


def main() -> int:
    img = render_strip()
    assert img.size == (CELL_W * len(LABELS), CELL_H), img.size
    # White glyphs with coverage in the alpha channel (unpremultiplied).
    alpha = img.getchannel("A")
    out = Image.merge("RGBA", (Image.new("L", img.size, 255),) * 3 + (alpha,))
    raw = out.tobytes()
    assert len(raw) == out.size[0] * out.size[1] * 4
    OUT.write_bytes(raw)
    print(f"wrote {OUT} ({out.size[0]}x{out.size[1]}, {len(raw)} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
