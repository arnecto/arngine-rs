"""Writes crate.glb, the sample prop of the editor: a 1 m wooden crate with a 64 x 64
texture drawn here. Origin: made by this script for arngine-rs; no third-party content.
Run from any folder: `python assets/models/make_crate.py`. Needs no packages."""

import json
import struct
import zlib
from pathlib import Path

SIDE = 64


def texel(x, y):
    """sRGB colour of a board face: a dark frame, a diagonal brace and planks."""
    edge = min(x, y, SIDE - 1 - x, SIDE - 1 - y)
    brace = abs(x - y) < 5
    if edge < 7 or brace:
        base = (112, 74, 40)
        if edge in (6,) or (brace and abs(x - y) == 4 and edge >= 7):
            base = (62, 40, 22)
    else:
        base = (176, 128, 74)
        if y % 12 == 0:
            base = (104, 72, 42)
    grain = ((x * 7 + y * 13) % 5) - 2
    return bytes(max(0, min(255, c + grain * 3)) for c in base)


def png():
    rows = b"".join(
        b"\x00" + b"".join(texel(x, y) for x in range(SIDE)) for y in range(SIDE)
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", SIDE, SIDE, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 9))
        + chunk(b"IEND", b"")
    )


def box():
    """Positions, normals, texture coordinates and indices of the box, four vertices a face."""
    positions, normals, uvs, indices = [], [], [], []
    for axis in range(3):
        for sign in (-1.0, 1.0):
            normal = [0.0, 0.0, 0.0]
            normal[axis] = sign
            u = [0.0, 0.0, 0.0]
            u[(axis + 1) % 3] = sign
            v = [
                normal[1] * u[2] - normal[2] * u[1],
                normal[2] * u[0] - normal[0] * u[2],
                normal[0] * u[1] - normal[1] * u[0],
            ]
            first = len(positions)
            for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
                positions.append([(normal[i] + u[i] * a + v[i] * b) * 0.5 for i in range(3)])
                normals.append(normal)
                uvs.append([(a + 1) / 2, (1 - b) / 2])
            indices += [first + i for i in (0, 1, 2, 0, 2, 3)]
    return positions, normals, uvs, indices


def main():
    positions, normals, uvs, indices = box()
    blobs = [
        b"".join(struct.pack("<3f", *p) for p in positions),
        b"".join(struct.pack("<3f", *n) for n in normals),
        b"".join(struct.pack("<2f", *t) for t in uvs),
        struct.pack(f"<{len(indices)}H", *indices),
        png(),
    ]
    binary, views = b"", []
    for blob in blobs:
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(blob)})
        binary += blob + b"\x00" * (-len(blob) % 4)

    def accessor(view, component, count, kind, **more):
        return {"bufferView": view, "componentType": component, "count": count, "type": kind, **more}

    document = {
        "asset": {"version": "2.0", "generator": "arngine-rs make_crate.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Crate", "mesh": 0}],
        "meshes": [
            {
                "name": "Crate",
                "primitives": [
                    {"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}
                ],
            }
        ],
        "materials": [
            {"name": "Wood", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0}}
        ],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": [
            accessor(0, 5126, len(positions), "VEC3", min=[-0.5] * 3, max=[0.5] * 3),
            accessor(1, 5126, len(normals), "VEC3"),
            accessor(2, 5126, len(uvs), "VEC2"),
            accessor(3, 5123, len(indices), "SCALAR"),
        ],
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    total = 12 + 8 + len(text) + 8 + len(binary)
    glb = struct.pack("<4sII", b"glTF", 2, total)
    glb += struct.pack("<I4s", len(text), b"JSON") + text
    glb += struct.pack("<I4s", len(binary), b"BIN\x00") + binary
    Path(__file__).with_name("crate.glb").write_bytes(glb)


if __name__ == "__main__":
    main()
