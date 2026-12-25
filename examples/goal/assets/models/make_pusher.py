"""Writes pusher.glb, the crate that the player drives: crate.glb of this folder with another
texture, orange with a white arrow on top that points forward. No third-party content.
Run from any folder: `python examples/goal/assets/models/make_pusher.py`."""

import json
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
SIDE = 64


def texel(x, y):
    """sRGB colour of a face."""
    edge = min(x, y, SIDE - 1 - x, SIDE - 1 - y)
    if edge < 6:
        return bytes((90, 40, 10))
    if edge == 6:
        return bytes((50, 20, 5))
    # The faces turn the picture, so that this arrow points along +x on the top.
    along, across = y, abs(x - SIDE / 2 + 0.5)
    head = 14 <= along < 34 and across < (along - 13) * 0.85
    shaft = 34 <= along < 50 and across < 6
    if head or shaft:
        return bytes((245, 240, 230))
    return bytes((235, 110, 25))


def png():
    rows = b"".join(
        b"\x00" + b"".join(texel(x, y) for x in range(SIDE)) for y in range(SIDE)
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIDE, SIDE, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows, 9))
        + chunk(b"IEND", b"")
    )


def padded(data, with_byte):
    return data + with_byte * (-len(data) % 4)


def main():
    crate = (HERE / "crate.glb").read_bytes()
    (length,) = struct.unpack_from("<I", crate, 12)
    document = json.loads(crate[20 : 20 + length])
    binary = crate[20 + length + 8 :]
    # The picture is the last thing in the file.
    view = document["bufferViews"][document["images"][0]["bufferView"]]
    picture = png()
    binary = padded(binary[: view["byteOffset"]] + picture, b"\x00")
    view["byteLength"] = len(picture)
    document["buffers"][0]["byteLength"] = len(binary)
    document["asset"]["generator"] = "arngine-rs make_pusher.py"
    document["nodes"][0]["name"] = document["meshes"][0]["name"] = "Pusher"
    text = padded(json.dumps(document, separators=(",", ":")).encode(), b" ")
    glb = struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(binary))
    glb += struct.pack("<I4s", len(text), b"JSON") + text
    glb += struct.pack("<I4s", len(binary), b"BIN\x00") + binary
    (HERE / "pusher.glb").write_bytes(glb)


if __name__ == "__main__":
    main()
