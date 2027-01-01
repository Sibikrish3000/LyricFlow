"""Draws lyricflow.svg's shapes as lyricflow.png, .ico and .icns beside this file.

Needs only Python. Run it again after changing the mark, here and in the svg: python3 packaging/icons/draw.py
"""
import struct
import zlib
from math import hypot
from pathlib import Path

GROUND, LINE, DOT = (0xD9, 0xCC, 0xFF), (0x4A, 0x1F, 0xC4), (0xFF, 0x5F, 0xA2)


def curve(a, b, c, d, n=14):
    for i in range(1, n + 1):
        t = i / n
        u = 1 - t
        yield tuple(u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k] for k in (0, 1))


# The svg's path, already moved by its translate(-8 4).
STROKE = [(30, 30), (30, 72), *curve((30, 72), (30, 94), (50, 96), (60, 84)), *curve((60, 84), (70, 72), (80, 70), (90, 80))]


def to_stroke(x, y):
    best = 1e9
    for (ax, ay), (bx, by) in zip(STROKE, STROKE[1:]):
        dx, dy = bx - ax, by - ay
        t = max(0, min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
        best = min(best, hypot(x - ax - t * dx, y - ay - t * dy))
    return best


def draw(size, margin=0.0):
    """RGBA rows; margin is the clear share on each side."""
    scale = size * (1 - 2 * margin) / 120
    rows = []
    for py in range(size):
        row = bytearray([0])
        for px in range(size):
            x, y = (px + 0.5 - size * margin) / scale, (py + 0.5 - size * margin) / scale
            cover = lambda distance: max(0, min(1, 0.5 - distance * scale))
            qx, qy = abs(x - 60) - 33, abs(y - 60) - 33
            alpha = cover(hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - 27)
            colour = GROUND
            if alpha:
                for ink, distance in ((LINE, to_stroke(x, y) - 7), (DOT, hypot(x - 64, y - 46) - 11)):
                    c = cover(distance)
                    colour = [a + (b - a) * c for a, b in zip(colour, ink)]
            row += bytes([*(round(c) for c in colour), round(alpha * 255)])
        rows.append(bytes(row))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) \
        + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")


def ico(sizes):
    images = [draw(s) for s in sizes]
    head, at = struct.pack("<HHH", 0, 1, len(sizes)), 6 + 16 * len(sizes)
    for s, image in zip(sizes, images):
        head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(image), at)
        at += len(image)
    return head + b"".join(images)


def icns():
    # macOS icons keep a clear edge of about a tenth.
    images = {s: draw(s, 0.1) for s in (32, 64, 128, 256, 512)}
    kinds = ((b"ic11", 32), (b"ic12", 64), (b"ic07", 128), (b"ic13", 256), (b"ic08", 256), (b"ic14", 512), (b"ic09", 512))
    body = b"".join(kind + struct.pack(">I", 8 + len(images[s])) + images[s] for kind, s in kinds)
    return b"icns" + struct.pack(">I", 8 + len(body)) + body


here = Path(__file__).parent
(here / "lyricflow.png").write_bytes(draw(256))
(here / "lyricflow.ico").write_bytes(ico((16, 24, 32, 48, 64, 256)))
(here / "lyricflow.icns").write_bytes(icns())
