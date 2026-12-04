import struct, sys, zlib
# Writes a plain 1024x1024 placeholder PNG. Usage: python -I scripts/make-placeholder-icon.py <out.png>
N = 1024
R = 180  # corner radius
top = (0xF5, 0xA6, 0x23)   # warm amber
bot = (0xD9, 0x7A, 0x0B)
def inside_rounded(x, y):
    cx = min(max(x, R), N - 1 - R)
    cy = min(max(y, R), N - 1 - R)
    return (x - cx) ** 2 + (y - cy) ** 2 <= R * R
rows = bytearray()
for y in range(N):
    rows.append(0)
    t = y / (N - 1)
    r = int(top[0] + (bot[0] - top[0]) * t)
    g = int(top[1] + (bot[1] - top[1]) * t)
    b = int(top[2] + (bot[2] - top[2]) * t)
    for x in range(N):
        if inside_rounded(x, y):
            rows += bytes((r, g, b, 255))
        else:
            rows += bytes((0, 0, 0, 0))
def chunk(tag, data):
    c = struct.pack(">I", len(data)) + tag + data
    return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
print("wrote", sys.argv[1], len(png))
