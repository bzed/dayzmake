"""Writes `t22/model.p3d`, an MLOD with three turned proxies (#180): `python3 mkproxy.py t22/model.p3d`."""

import math
import struct
import sys


def cs(text):
    return text.encode() + b"\0"


def rotation(axis, degrees):
    length = math.sqrt(sum(a * a for a in axis))
    x, y, z = [a / length for a in axis]
    c = math.cos(math.radians(degrees))
    s = math.sin(math.radians(degrees))
    t = 1 - c
    return [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]


# name, anchor, raw frame (rows x, y, z)
PROXIES = [
    ("t22\\a", (3, 0, 0), rotation((0, 1, 0), 0)),
    ("t22\\b", (0, 2, 1), rotation((0, 1, 0), 30)),
    ("t22\\c", (-1, 0.5, 2), rotation((1, 2, 3), 25)),
]
SIZE = 0.1
BOX = [(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)]
QUADS = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
TEXTURE = "#(argb,8,8,3)color(1,0,0,1,CO)"


def tag(name, data):
    return b"\1" + cs(name) + struct.pack("<I", len(data)) + data


def lod(points, faces, tags, resolution):
    out = b"P3DM" + struct.pack("<IIIIII", 0x1C, 0x100, len(points), len(faces), len(faces), 0)
    for point in points:
        out += struct.pack("<fffI", *point, 0)
    out += struct.pack("<fff", 0, 0, -1) * len(faces)
    for normal, face in enumerate(faces):
        out += struct.pack("<I", len(face))
        for point in face + (0,) * (4 - len(face)):
            out += struct.pack("<IIff", point, normal, 0, 0)
        out += struct.pack("<I", 0) + cs(TEXTURE if len(face) == 4 else "") + cs("")
    out += b"TAGG" + b"".join(tags)
    out += tag("#Property#", b"autocenter".ljust(64, b"\0") + b"0".ljust(64, b"\0"))
    return out + tag("#EndOfFile#", b"") + struct.pack("<f", resolution)


def visual():
    points = list(BOX)
    faces = list(QUADS)
    selections = []
    for name, anchor, frame in PROXIES:
        first = len(points)
        points += [
            anchor,
            tuple(anchor[i] + SIZE * frame[1][i] for i in range(3)),
            tuple(anchor[i] + 2 * SIZE * frame[2][i] for i in range(3)),
        ]
        faces.append((first, first + 1, first + 2))
        selections.append((name, first, len(faces) - 1))
    tags = []
    for name, first, face in selections:
        data = bytearray(len(points) + len(faces))
        for index in (first, first + 1, first + 2, len(points) + face):
            data[index] = 1
        tags.append(tag("proxy:" + name + ".001", bytes(data)))
    return lod(points, faces, tags, 1.0)


def geometry():
    tags = [
        tag("Component01", b"\1" * (len(BOX) + len(QUADS))),
        tag("#Mass#", struct.pack("<8f", *[1] * 8)),
    ]
    return lod(BOX, QUADS, tags, 1e13)


with open(sys.argv[1], "wb") as out:
    out.write(b"MLOD" + struct.pack("<II", 0x101, 2) + visual() + geometry())
