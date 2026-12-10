#!/usr/bin/env python3
"""Generate Hipparchia Editor application icons (.png, Windows .ico, and macOS .icns) with stdlib only.

Renders a crisp monochrome + spot-accent icon inspired by Hipparchia's 128x128
dithered creative-coding aesthetic without requiring Pillow or ImageMagick.
"""

from __future__ import annotations

import argparse
import math
import struct
import zlib
from pathlib import Path


def render_icon_rgba(size: int) -> bytes:
    """Render a minimal geometric Hipparchia icon at `size x size` RGBA."""
    buf = bytearray(size * size * 4)
    cx = (size - 1) * 0.5
    cy = (size - 1) * 0.5
    corner_r = size * 0.21
    half = size * 0.45

    for y in range(size):
        for x in range(size):
            # Rounded-square SDF for macOS-style app tile.
            dx = abs(x - cx) - (half - corner_r)
            dy = abs(y - cy) - (half - corner_r)
            sdf = math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - corner_r

            idx = (y * size + x) * 4
            if sdf > 1.0:
                buf[idx : idx + 4] = b"\x00\x00\x00\x00"
                continue

            alpha = 255 if sdf <= 0.0 else int(max(0.0, min(1.0, 1.0 - sdf)) * 255)

            # Deep charcoal background with subtle inner border.
            r, g, b = 18, 18, 20
            if sdf > -max(1.5, size * 0.015):
                r, g, b = 52, 52, 56

            # Normalized canvas coordinates in [-1, 1].
            nx = (x - cx) / (size * 0.34)
            ny = (y - cy) / (size * 0.34)

            # Crisp white geometric 'H' frame with an orange-red Hipparchia spot accent dot.
            in_left_bar = -0.72 <= nx <= -0.34 and -0.78 <= ny <= 0.78
            in_right_bar = 0.34 <= nx <= 0.72 and -0.78 <= ny <= 0.78
            in_cross_bar = -0.34 <= nx <= 0.34 and -0.17 <= ny <= 0.17

            if in_left_bar or in_right_bar or in_cross_bar:
                r, g, b = 236, 236, 236

            # Spot color circle in upper-center opening (128 gray + 1 spot color motif).
            dot_d = math.hypot(nx, ny + 0.50)
            if dot_d <= 0.22:
                r, g, b = 235, 74, 48

            buf[idx] = r
            buf[idx + 1] = g
            buf[idx + 2] = b
            buf[idx + 3] = alpha
    return bytes(buf)


def encode_png(size: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    stride = size * 4
    for y in range(size):
        raw.append(0)  # filter type 0 (None)
        raw.extend(rgba[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=9))
        + chunk(b"IEND", b"")
    )


def write_icns(dest: Path) -> None:
    # Modern PNG-encoded ICNS icon types supported by macOS 10.7+.
    entries = [
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic09", 512),
    ]
    payload = bytearray()
    for ostype, sz in entries:
        png = encode_png(sz, render_icon_rgba(sz))
        payload.extend(ostype)
        payload.extend(struct.pack(">I", len(png) + 8))
        payload.extend(png)

    total_len = 8 + len(payload)
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(b"icns" + struct.pack(">I", total_len) + bytes(payload))


def write_png(dest: Path, size: int) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(encode_png(size, render_icon_rgba(size)))


def write_ico(dest: Path) -> None:
    # Multi-resolution PNG-in-ICO supported by Windows Vista+ and Inno Setup.
    sizes = [16, 32, 48, 64, 128, 256]
    pngs = [encode_png(sz, render_icon_rgba(sz)) for sz in sizes]
    header = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    directory = bytearray()
    for sz, png in zip(sizes, pngs):
        dim = 0 if sz >= 256 else sz
        directory.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(header + bytes(directory) + b"".join(pngs))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--icns", type=Path, help="Output macOS .icns path")
    parser.add_argument("--png", type=Path, help="Output PNG icon path")
    parser.add_argument("--ico", type=Path, help="Output Windows .ico path")
    parser.add_argument("--png-size", type=int, default=256, help="PNG width/height in px")
    args = parser.parse_args()

    if not args.icns and not args.png and not args.ico:
        parser.error("Provide --icns, --png, and/or --ico")

    if args.icns:
        write_icns(args.icns)
        print(f"[icon] wrote {args.icns}")
    if args.png:
        write_png(args.png, args.png_size)
        print(f"[icon] wrote {args.png}")
    if args.ico:
        write_ico(args.ico)
        print(f"[icon] wrote {args.ico}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
