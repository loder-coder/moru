"""genres/*_fx 의 그림을 만든다: python tools/genre_art.py

사람도 이미지 AI 도 아닌 이 스크립트가 그린다. 같은 입력이면 같은 파일이다.
이어지는 지형은 다섯 장(혼자, 세로, 가로, 가운데, 안쪽 모서리)이고, 도는 것은 오른쪽으로 장이 이어진다.
"""
import json, math, struct, zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "genres"
OUT = {}


def png(w, h, px):
    def part(k, d):
        return struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))

    rows = b"".join(b"\0" + bytes(v for x in range(w) for v in px[y * w + x]) for y in range(h))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows, 9)) + part(b"IEND", b"")


def save(game, name, w, h, dot):
    px = [tuple(max(0, min(255, round(c))) for c in dot(x, y)) for y in range(h) for x in range(w)]
    OUT.setdefault(game, {})[name + ".png"] = (w, h, png(w, h, px), px)


def noise(x, y, k=0):
    """0~1. 자리마다 흩어진 수"""
    n = (x * 374761393 + y * 668265263 + k * 2147483647) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((n ^ (n >> 16)) & 0xFFFF) / 65535


# 다섯 장에서 열린(끊긴) 변: 북 동 남 서. 안쪽 모서리는 변이 모두 이어지고 꼭짓점만 비었다
OPEN = ["NESW", "EW", "NS", "", "corner"]


def edge(pic, x, y, size, curve):
    """점에서 가장 가까운 끊긴 곳까지의 거리. 바깥 모서리는 curve 만큼 둥글다. 안쪽이 양수"""
    n, s, w, e = y + 0.5, size - y - 0.5, x + 0.5, size - x - 0.5
    if OPEN[pic] == "corner":
        return min(math.hypot(a, b) for a in (w, e) for b in (n, s))
    d = [v for k, v in (("N", n), ("S", s), ("W", w), ("E", e)) if k in OPEN[pic]]
    if not d:
        return 99
    best = min(d)
    if OPEN[pic] == "NESW":
        a, b = min(w, e), min(n, s)
        if a < curve and b < curve:
            best = curve - math.hypot(curve - a, curve - b)
    return best


def mix(a, b, t):
    return tuple(p + (q - p) * t for p, q in zip(a, b))


def solid(c, a=255):
    return (*c, a)


def sheet(game, name, frames, tile, size=16):
    """다섯 줄(모양) x 장 수"""
    save(game, name, size * frames, size * 5, lambda x, y: tile(y // size, x // size, x % size, y % size))


# ── 칸의 재료 ──


def water(pic, k, x, y):
    d = edge(pic, x, y, 16, 6)
    if d < 0:
        return (0, 0, 0, 0)
    # 물가의 거품은 장마다 들고 나고, 가장자리의 한 줄은 비친다
    foam = 1.6 + 0.9 * math.sin(k * math.pi / 2 + (x + y) * math.pi / 8)
    if d < 1:
        return solid((190, 226, 240), 130)
    if d < 1 + foam:
        return solid((214, 240, 248))
    deep = mix((66, 150, 205), (38, 96, 168), min((d - 2) / 6, 1))
    # 반짝임: 한 장마다 네 점씩 흘러 네 장이면 제자리다
    wave = (x + 4 * k) % 16, y
    if (wave[1] in (4, 12)) and wave[0] in ((2, 3, 4, 5) if wave[1] == 4 else (9, 10, 11)):
        return solid((120, 190, 230))
    return solid(deep)


def lava(pic, k, x, y):
    d = edge(pic, x, y, 16, 3)
    if d < 0:
        return (0, 0, 0, 0)
    top = 1.5 + 1.2 * math.sin(k * math.pi / 2 + x * math.pi / 4)
    if "N" in OPEN[pic] and y < 4 + top - 1.5:
        return solid((255, 236, 150)) if y > 1 + top - 1.5 else solid((255, 180, 70), 110)
    glow = 0.5 + 0.5 * math.sin((x + 2 * y) * math.pi / 8 + k * math.pi / 2)
    c = mix((190, 44, 30), (246, 122, 38), glow)
    return solid((255, 214, 110) if (x + 4 * k) % 16 in (6, 7) and y == 9 else c)


def road(pic, k, x, y):
    d = edge(pic, x, y, 16, 7)
    # 풀밭으로 서서히 녹아드는 가장자리
    a = max(0, min(1, (d + 0.4) / 3)) * 255
    c = mix((196, 164, 116), (176, 142, 96), noise(x, y, 7))
    return solid((150, 120, 84) if noise(x, y, 3) > 0.94 else c, a)


def grass(x, y):
    """셋: 민무늬, 풀잎, 꽃. 어느 것끼리 맞닿아도 이음매가 없다"""
    k, x = x // 16, x % 16
    c = mix((54, 92, 66), (48, 84, 62), noise(x // 2, y // 2, 11 + k))
    if k == 1 and (x, y) in {(4, 5), (5, 4), (6, 5), (11, 10), (12, 9), (13, 10), (3, 12), (4, 11)}:
        c = (92, 140, 84)
    if k == 2 and abs(x - 7) + abs(y - 8) == 1:
        c = (236, 206, 120)
    return solid((250, 246, 230) if k == 2 and (x, y) == (7, 8) else c)


def planks(pic, k, x, y):
    d = edge(pic, x, y, 16, 0)
    c = mix((150, 104, 68), (134, 90, 58), noise(x // 6, y // 4, 5))
    if y % 4 == 3 or (x + (y // 4 % 2) * 8) % 16 == 0:
        c = (104, 68, 46)
    return solid((82, 54, 40) if d < 1.2 else c)


def wall(pic, k, x, y):
    d = edge(pic, x, y, 16, 0)
    if "S" in OPEN[pic] and y >= 9:
        # 앞을 보는 벽돌 면
        c = mix((112, 116, 134), (92, 96, 116), noise(x // 4, y // 3, 1))
        return solid((58, 60, 80) if y in (12, 15) or (x + (y > 12) * 4) % 8 == 0 or y == 9 else c)
    c = (148, 152, 170) if d < 2 else mix((124, 128, 148), (116, 120, 140), noise(x, y, 2))
    return solid((58, 60, 80) if d < 1 else c)


def cliff(pic, k, x, y):
    d = edge(pic, x, y, 16, 3)
    if d < 0:
        return (0, 0, 0, 0)
    if "N" in OPEN[pic] and y < 5 + (noise(x, 0, 4) > 0.5):
        return solid((124, 196, 96) if y < 2 else (74, 152, 78))
    if "S" in OPEN[pic] and y > 13:
        return solid((70, 46, 44))
    if ("W" in OPEN[pic] or "E" in OPEN[pic]) and d < 2:
        return solid((92, 62, 52))
    if OPEN[pic] == "corner" and d < 4:
        return solid((74, 152, 78) if y < 8 else (92, 62, 52))
    c = mix((134, 92, 66), (120, 80, 60), noise(x // 3, y // 2, 6))
    return solid((156, 112, 82) if noise(x, y, 9) > 0.95 else c)


# ── 쿼터뷰: 32x16 마름모. 맵의 오른쪽은 화면의 오른쪽 아래, 맵의 아래는 화면의 왼쪽 아래다 ──


def iso(tile):
    def dot(pic, k, sx, sy):
        px, py = sx + 0.5 - 16, sy + 0.5
        u, v = (px / 16 + py / 8) / 2, (py / 8 - px / 16) / 2
        if not (0 <= u < 1 and 0 <= v < 1):
            return (0, 0, 0, 0)
        return tile(pic, k, min(int(u * 16), 15), min(int(v * 16), 15))

    return dot


def iso_sheet(game, name, frames, tile):
    dot = iso(tile)
    save(game, name, 32 * frames, 80, lambda x, y: dot(y // 16, x // 32, x % 32, y % 16))


def pool(pic, k, x, y):
    d = edge(pic, x, y, 16, 3)
    if d < 0:
        return (0, 0, 0, 0)
    foam = 1.7 + 0.9 * math.sin(k * math.pi / 2 + (x - y) * math.pi / 8)
    if d < 1 + foam:
        return solid((150, 226, 220))
    if ((x + 4 * k) % 16, y % 8) in ((3, 3), (4, 3), (5, 3), (11, 6), (12, 6)):
        return solid((120, 214, 214))
    return solid(mix((52, 150, 168), (32, 98, 138), min((d - 2) / 5, 1)))


def moss(pic, k, x, y):
    """돌바닥 위의 이끼. 가장자리는 비친다"""
    d = edge(pic, x, y, 16, 6)
    a = max(0, min(1, d / 3)) * 235
    return solid(mix((86, 146, 84), (66, 122, 76), noise(x, y, 8)), a)


def slab(x, y):
    return solid((74, 78, 104) if x in (0,) or y in (0,) else mix((104, 108, 136), (94, 98, 126), noise(x // 4, y // 4, 2)))


# ── 빛과 연기 ──


def glow(size, color, power=1.6):
    c = size / 2

    def dot(x, y):
        d = math.hypot(x + 0.5 - c, y + 0.5 - c) / c
        return solid(color, 255 * max(0, 1 - d) ** power)

    return dot


def shadow(w, h):
    def dot(x, y):
        d = math.hypot((x + 0.5 - w / 2) / (w / 2), (y + 0.5 - h / 2) / (h / 2))
        return (0, 0, 0, 255 * max(0, min(1, (1.05 - d) * 3)))

    return dot


def boom(frames, size, hot, cool):
    def dot(x, y):
        k, x = x // size, x % size
        t = (k + 0.6) / frames
        a = math.atan2(y + 0.5 - size / 2, x + 0.5 - size / 2)
        d = math.hypot(x + 0.5 - size / 2, y + 0.5 - size / 2) / (size / 2)
        rim = min(0.35 + t * 0.75, 0.97) * (0.93 + 0.04 * math.sin(a * 7 + k * 2) + 0.03 * math.sin(a * 4 - k))
        if d > rim:
            return (0, 0, 0, 0)
        ring = max(0, 1 - abs(d - rim * 0.75) / 0.35) if t > 0.35 else 1
        return solid(mix(hot, cool, min(1, d / rim * 0.6 + t * 0.5)), 255 * ring * (1 - t) ** 0.7)

    return dot


def smoke(frames, size):
    def dot(x, y):
        k, x = x // size, x % size
        t = k / frames
        out = 0
        for i, (cx, cy) in enumerate(((0.3, 0.7), (0.7, 0.72), (0.5, 0.5))):
            r = 0.16 + 0.16 * t
            out = max(out, 1 - math.hypot((x + 0.5) / size - cx, (y + 0.5) / size - cy + t * 0.18) / r)
        return solid((236, 232, 220), 200 * max(0, min(1, out * 2.5)) * (1 - t))

    return dot


def rune(frames, size):
    """바닥에 눕는 마법진. 두 배로 눌러 쿼터뷰에 맞춘다"""

    def dot(x, y):
        k, x = x // size, x % size
        px, py = (x + 0.5) / size * 2 - 1, (y + 0.5) / (size / 2) * 2 - 1
        d, a = math.hypot(px, py), math.atan2(py, px) + k * math.pi / 12
        line = max(0, 1 - abs(d - 0.88) / 0.09, 1 - abs(d - 0.56) / 0.07)
        if 0.56 < d < 0.88:
            line = max(line, 0.9 if math.cos(a * 6) > 0.9 else 0.16)
        return solid((150, 220, 255), 230 * min(1, line)) if d < 1 else (0, 0, 0, 0)

    return dot


def draw():
    g = "topdown_fx"
    sheet(g, "water", 4, water)
    sheet(g, "road", 1, road)
    sheet(g, "planks", 1, planks)
    sheet(g, "wall", 1, wall)
    save(g, "grass", 48, 16, grass)
    save(g, "light", 64, 64, glow(64, (255, 176, 88)))
    save(g, "shadow", 12, 6, shadow(12, 6))
    save(g, "burst", 100, 20, boom(5, 20, (255, 250, 210), (240, 96, 60)))
    g = "platformer_fx"
    sheet(g, "lava", 4, lava)
    sheet(g, "cliff", 1, cliff)
    save(g, "heat", 48, 48, glow(48, (255, 110, 40), 2.0))
    save(g, "burst", 144, 24, boom(6, 24, (255, 246, 190), (226, 60, 30)))
    save(g, "dust", 64, 16, smoke(4, 16))
    g = "quarter_fx"
    iso_sheet(g, "pool", 4, pool)
    iso_sheet(g, "moss", 1, moss)
    dot = iso(lambda pic, k, x, y: slab(x, y))
    save(g, "slab", 32, 16, lambda x, y: dot(0, 0, x, y))
    save(g, "rune", 192, 24, rune(4, 48))
    save(g, "aura", 40, 40, glow(40, (110, 190, 255), 1.3))
    save(g, "shadow", 14, 7, shadow(14, 7))
    save(g, "burst", 100, 20, boom(5, 20, (240, 255, 255), (90, 140, 255)))


draw()
for game, files in OUT.items():
    here = ROOT / game / "art"
    here.mkdir(parents=True, exist_ok=True)
    listed = {}
    for name, (w, h, data, px) in sorted(files.items()):
        (here / name).write_bytes(data)
        colors = sorted({p[:3] for p in px if p[3] >= 128})
        listed[name] = {
            "version": 1,
            "size": [w, h],
            "palette": ["#%02x%02x%02x" % c for c in colors][:64],
            "from": "tools/genre_art.py",
            "source": "이 저장소의 스크립트가 그림",
            "license": "저장소의 조건과 같음",
        }
    (here / "assets.json").write_text(json.dumps(listed, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(game, len(files))
