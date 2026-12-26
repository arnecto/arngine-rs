"""Writes soldier_arms.glb: only the arms of soldier_rigged.glb, on the same skeleton and with
the clips that hands play. It is what a player sees of himself, so that no helmet and no gear
on the chest gets in front of his eyes. Run it again after `make_rig.py`, from any folder:
`python assets/models/make_arms.py`. Needs no packages."""

import json
import struct
from pathlib import Path

HERE = Path(__file__).parent
CLIPS = {"aim", "shoot", "reload"}
# The sleeve ends at the shoulder, which is always behind the eyes.
ARM = ("upper_arm", "forearm", "hand", "fingers", "index", "thumb")
FORMATS = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}
WIDTHS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def opened(path):
    """The JSON of a .glb file and its binary part."""
    data = path.read_bytes()
    length = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20:20 + length]), data[28 + length:]


def view(file, binary, index):
    part = file["bufferViews"][index]
    start = part.get("byteOffset", 0)
    return binary[start:start + part["byteLength"]]


def rows(file, binary, index):
    accessor = file["accessors"][index]
    kind = "<" + str(WIDTHS[accessor["type"]]) + FORMATS[accessor["componentType"]]
    data = view(file, binary, accessor["bufferView"])
    return list(struct.iter_unpack(kind, data[:struct.calcsize(kind) * accessor["count"]]))


def main():
    old, binary = opened(HERE / "soldier_rigged.glb")
    new = {key: old[key] for key in ("asset", "scene", "scenes", "nodes", "materials", "textures", "samplers")}
    new["asset"] = {"version": "2.0", "generator": "make_arms.py"}
    views, accessors, out = [], [], bytearray()

    def add_view(data, target=None):
        out.extend(b"\0" * (-len(out) % 4))
        views.append({"buffer": 0, "byteOffset": len(out), "byteLength": len(data)})
        if target:
            views[-1]["target"] = target
        out.extend(data)
        return len(views) - 1

    copies = {}

    def copied(index):
        """An accessor as it is, once however many use it."""
        if index not in copies:
            accessor = dict(old["accessors"][index])
            accessor["bufferView"] = add_view(view(old, binary, accessor["bufferView"]))
            accessors.append(accessor)
            copies[index] = len(accessors) - 1
        return copies[index]

    # What follows the arms, a triangle by most of its weight.
    [mesh] = old["meshes"]
    [primitive] = mesh["primitives"]
    [skin] = old["skins"]
    names = [old["nodes"][joint]["name"] for joint in skin["joints"]]
    columns = {name: rows(old, binary, index) for name, index in primitive["attributes"].items()}
    share = [
        sum(weight for joint, weight in zip(joints, weights) if names[joint].startswith(ARM))
        for joints, weights in zip(columns["JOINTS_0"], columns["WEIGHTS_0"])
    ]
    indices = [index for (index,) in rows(old, binary, primitive["indices"])]
    triangles = [indices[i:i + 3] for i in range(0, len(indices), 3)]
    kept = [corner for corners in triangles if sum(share[c] for c in corners) > 1.5 for corner in corners]
    used = sorted(set(kept))
    number = {vertex: i for i, vertex in enumerate(used)}

    attributes = {}
    for name, index in primitive["attributes"].items():
        accessor = {key: old["accessors"][index][key] for key in ("componentType", "type")}
        values = [columns[name][vertex] for vertex in used]
        kind = "<" + str(WIDTHS[accessor["type"]]) + FORMATS[accessor["componentType"]]
        accessor.update(bufferView=add_view(b"".join(struct.pack(kind, *v) for v in values), 34962), count=len(used))
        if name == "POSITION":
            accessor["min"] = [min(column) for column in zip(*values)]
            accessor["max"] = [max(column) for column in zip(*values)]
        accessors.append(accessor)
        attributes[name] = len(accessors) - 1
    data = struct.pack(f"<{len(kept)}H", *(number[vertex] for vertex in kept))
    accessors.append({"bufferView": add_view(data, 34963), "componentType": 5123, "count": len(kept), "type": "SCALAR"})
    primitive = {"attributes": attributes, "indices": len(accessors) - 1, "material": primitive["material"]}
    new["meshes"] = [{"name": "Arms", "primitives": [primitive]}]

    [image] = old["images"]
    new["images"] = [{**image, "bufferView": add_view(view(old, binary, image["bufferView"]))}]
    new["skins"] = [{**skin, "inverseBindMatrices": copied(skin["inverseBindMatrices"])}]
    new["animations"] = []
    for clip in old["animations"]:
        if clip["name"] in CLIPS:
            samplers = [{**s, "input": copied(s["input"]), "output": copied(s["output"])} for s in clip["samplers"]]
            new["animations"].append({**clip, "samplers": samplers})
    out.extend(b"\0" * (-len(out) % 4))
    new.update(accessors=accessors, bufferViews=views, buffers=[{"byteLength": len(out)}])

    text = json.dumps(new, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    total = 12 + 8 + len(text) + 8 + len(out)
    path = HERE / "soldier_arms.glb"
    path.write_bytes(
        struct.pack("<4sII", b"glTF", 2, total)
        + struct.pack("<I4s", len(text), b"JSON") + text
        + struct.pack("<I4s", len(out), b"BIN\0") + out
    )
    print(f"{path.name}: {len(kept) // 3} of {len(triangles)} triangles, {total} bytes")


main()
