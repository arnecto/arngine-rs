"""Writes test_map.glb, a small map named as "Making a map in Blender" in README.md says: a walled yard of 40 m
with a platform and a ramp, three start points, two zones and simple meshes to collide with.
Origin: made by this script for arngine-rs; no third-party content.
Run from any folder: `python assets/models/make_test_map.py`. Needs no packages."""

import json
import math
import struct
from pathlib import Path

# A box from -0.5 to 0.5 and a wedge that rises along +x, as corners and faces.
BOX = (
    [(x, y, z) for x in (-0.5, 0.5) for y in (-0.5, 0.5) for z in (-0.5, 0.5)],
    [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)],
)
WEDGE = (
    [(-0.5, -0.5, -0.5), (-0.5, -0.5, 0.5), (0.5, -0.5, -0.5), (0.5, -0.5, 0.5),
     (0.5, 0.5, -0.5), (0.5, 0.5, 0.5)],
    [(0, 2, 3, 1), (0, 1, 5, 4), (2, 4, 5, 3), (0, 4, 2), (1, 3, 5)],
)


def triangles(shape):
    """Positions, flat normals and indices."""
    corners, faces = shape
    positions, normals, indices = [], [], []
    for face in faces:
        a, b, c = (corners[i] for i in face[:3])
        u, v = [b[i] - a[i] for i in range(3)], [c[i] - a[i] for i in range(3)]
        n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        length = math.sqrt(sum(x * x for x in n))
        first = len(positions)
        positions += [corners[i] for i in face]
        normals += [[x / length for x in n]] * len(face)
        for i in range(1, len(face) - 1):
            indices += [first, first + i, first + i + 1]
    return positions, normals, indices


def turned(degrees):
    """A turn about the vertical, to the left seen from above."""
    half = math.radians(degrees) / 2
    return [0.0, round(math.sin(half), 7), 0.0, round(math.cos(half), 7)]


FLOOR, WALL, PLATFORM = range(3)
MATERIALS = [("Floor", [0.30, 0.36, 0.28]), ("Wall", [0.45, 0.42, 0.40]), ("Platform", [0.55, 0.30, 0.12])]
# Name, shape, middle, size.
BLOCKS = [
    ("floor", BOX, FLOOR, [0, -0.1, 0], [40, 0.2, 40]),
    ("wall_north", BOX, WALL, [0, 1.5, -19.75], [40, 3, 0.5]),
    ("wall_south", BOX, WALL, [0, 1.5, 19.75], [40, 3, 0.5]),
    ("wall_west", BOX, WALL, [-19.75, 1.5, 0], [0.5, 3, 39]),
    ("wall_east", BOX, WALL, [19.75, 1.5, 0], [0.5, 3, 39]),
    ("platform", BOX, PLATFORM, [3, 0.5, 0], [6, 1, 6]),
    ("ramp", WEDGE, PLATFORM, [-2, 0.5, 0], [4, 1, 3]),
]
# Start points face along their +x.
EMPTIES = [
    {"name": "spawn_1", "translation": [-15, 0, 0]},
    {"name": "spawn_2", "translation": [15, 0, 8], "rotation": turned(180)},
    {"name": "spawn_3", "translation": [3, 1, 0], "rotation": turned(90)},
    {"name": "zone_goal", "translation": [3, 2, 0], "rotation": turned(45), "scale": [1.5, 1, 1.5]},
    {"name": "zone_corner", "translation": [-15, 0, -15], "scale": [3, 2, 3]},
]


def main():
    binary, views, accessors, meshes = b"", [], [], []

    def store(data, count, component, kind, **more):
        nonlocal binary
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(data)})
        binary += data + b"\x00" * (-len(data) % 4)
        accessors.append({"bufferView": len(views) - 1, "componentType": component,
                          "count": count, "type": kind, **more})
        return len(accessors) - 1

    def mesh(name, shape, material):
        """One mesh for each shape and material; without a material for those that collide."""
        for index, known in enumerate(meshes):
            if known["name"] == name:
                return index
        positions, normals, indices = triangles(shape)
        attributes = {
            "POSITION": store(b"".join(struct.pack("<3f", *p) for p in positions),
                              len(positions), 5126, "VEC3", min=[-0.5] * 3, max=[0.5] * 3),
            "NORMAL": store(b"".join(struct.pack("<3f", *n) for n in normals),
                            len(normals), 5126, "VEC3"),
        }
        primitive = {"attributes": attributes,
                     "indices": store(struct.pack(f"<{len(indices)}H", *indices),
                                      len(indices), 5123, "SCALAR")}
        if material is not None:
            primitive["material"] = material
        meshes.append({"name": name, "primitives": [primitive]})
        return len(meshes) - 1

    nodes = []
    for name, shape, material, middle, size in BLOCKS:
        kind = "box" if shape is BOX else "wedge"
        placed = {"translation": middle, "scale": size}
        nodes.append({"name": name, "mesh": mesh(f"{kind} {material}", shape, material), **placed})
        nodes.append({"name": f"col_{name}", "mesh": mesh(f"{kind} plain", shape, None), **placed})
    # Not seen, and higher than the walls: nothing jumps out here.
    nodes.append({"name": "col_high_east", "mesh": mesh("box plain", BOX, None),
                  "translation": [19.75, 5, 0], "scale": [0.5, 4, 39]})
    nodes += EMPTIES

    document = {
        "asset": {"version": "2.0", "generator": "arngine-rs make_test_map.py"},
        "scene": 0,
        "scenes": [{"nodes": list(range(len(nodes)))}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [
            {"name": name, "pbrMetallicRoughness": {"baseColorFactor": colour + [1.0], "metallicFactor": 0.0}}
            for name, colour in MATERIALS
        ],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    total = 12 + 8 + len(text) + 8 + len(binary)
    glb = struct.pack("<4sII", b"glTF", 2, total)
    glb += struct.pack("<I4s", len(text), b"JSON") + text
    glb += struct.pack("<I4s", len(binary), b"BIN\x00") + binary
    Path(__file__).with_name("test_map.glb").write_bytes(glb)


if __name__ == "__main__":
    main()
