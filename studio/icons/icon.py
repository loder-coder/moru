"""Studio 의 아이콘을 그린다: `python icon.py` 가 옆에 icon.ico 를 쓴다. 남의 그림을 쓰지 않았다.

모루(대장간의 쇳덩이) 하나를 16x16 도트로 찍고, 크기마다 정수 배로 키운다.
"""
import struct
import zlib
from pathlib import Path

ART = """
................
................
................
...WWWWWWWWWWW..
.LLLLLLLLLLLLL..
LLLGGGGGGGGGGG..
.LGGGGGGGGGGGG..
...GGGGGGGGGG...
.....GGGGGG.....
......GGGG......
......GGGG......
.....DDDDDD.....
....DDDDDDDD....
...DDDDDDDDDD...
...DDDDDDDDDD...
................
""".split()
COLOR = {".": (0, 0, 0, 0), "W": (255, 236, 179, 255), "L": (255, 167, 38, 255), "G": (96, 110, 140, 255), "D": (52, 60, 84, 255)}


def pixels(n):
    k = n // 16
    return [[COLOR[ART[y // k][x // k]] for x in range(n)] for y in range(n)]


def bmp(n):
    """ICO 안의 BMP: 아래 줄부터 BGRA, 그 뒤에 (쓰지 않는) 가림판"""
    rows = pixels(n)
    head = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    body = b"".join(bytes((b, g, r, a)) for row in reversed(rows) for r, g, b, a in row)
    return head + body + bytes((n + 31) // 32 * 4 * n)


def png(n):
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    raw = b"".join(b"\0" + bytes(v for p in row for v in p) for row in pixels(n))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


# 창의 아이콘은 맨 앞의 것을 쓴다
images = [(n, png(n) if n == 256 else bmp(n)) for n in (32, 16, 48, 64, 256)]
at = 6 + 16 * len(images)
out = struct.pack("<HHH", 0, 1, len(images))
for n, data in images:
    out += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), at)
    at += len(data)
Path(__file__).with_name("icon.ico").write_bytes(out + b"".join(d for _, d in images))
