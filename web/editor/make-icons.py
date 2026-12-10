#!/usr/bin/env python3
"""Generate monochrome PWA icons for the Hipparchia Web Editor using stdlib only.

Uses the desktop editor's strict monochrome palette:
  bg      = #000000
  fg      = #ffffff
  surface = #181818
  muted   = #989898
"""

from __future__ import annotations

import struct
import zlib
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ICONS_DIR = SCRIPT_DIR / "icons"


def encode_png(size: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    stride = size * 4
    for y in range(size):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=9))
        + chunk(b"IEND", b"")
    )


def render_monochrome_icon(size: int, *, maskable: bool) -> bytes:
    """Render a crisp geometric monochrome 'H' mark on pure black."""
    buf = bytearray(size * size * 4)
    cx = (size - 1) * 0.5
    cy = (size - 1) * 0.5

    # Maskable icons must keep the mark inside the central 80% safe circle
    # (radius <= 0.40 * size). Keep generous margin in both variants.
    scale = size * (0.28 if maskable else 0.36)
    border = max(2, round(size * 0.02)) if not maskable else 0

    for y in range(size):
        in_border_y = border > 0 and (y < border or y >= size - border)
        ny = (y - cy) / scale
        for x in range(size):
            idx = (y * size + x) * 4
            in_border_x = border > 0 and (x < border or x >= size - border)
            if in_border_x or in_border_y:
                # 1px-inspired muted frame matching desktop MonoPalette::muted (#989898)
                buf[idx : idx + 4] = b"\x98\x98\x98\xff"
                continue

            nx = (x - cx) / scale
            in_left = -0.72 <= nx <= -0.34 and -0.78 <= ny <= 0.78
            in_right = 0.34 <= nx <= 0.72 and -0.78 <= ny <= 0.78
            in_cross = -0.34 <= nx <= 0.34 and -0.17 <= ny <= 0.17

            if in_left or in_right or in_cross:
                buf[idx : idx + 4] = b"\xff\xff\xff\xff"
            else:
                buf[idx : idx + 4] = b"\x00\x00\x00\xff"

    return bytes(buf)


def main() -> int:
    ICONS_DIR.mkdir(parents=True, exist_ok=True)
    specs = [
        ("icon-192.png", 192, False),
        ("icon-512.png", 512, False),
        ("icon-maskable-512.png", 512, True),
    ]
    for filename, size, maskable in specs:
        dest = ICONS_DIR / filename
        dest.write_bytes(encode_png(size, render_monochrome_icon(size, maskable=maskable)))
        print(f"wrote {dest} ({dest.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
