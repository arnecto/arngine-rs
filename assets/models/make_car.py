"""Builds the placeholder car in Blender, with every detachable part as its own object.

Run it inside Blender (Text Editor, or through the MCP server). It replaces the "Car"
collection and removes the default "Cube"; other objects are left alone.

Coordinates below are the engine's car frame (+x forward, +y up, +z right, origin at the
body centre), the same shape as crates/engine/src/car_body.rs plus wheel arches. They are
converted to Blender's Z-up frame, which the glTF exporter converts back.
"""

import math

import bpy
from mathutils import Vector

CELLS_X, CELLS_LOW, CELLS_HIGH, CELLS_Z = 45, 5, 4, 16
CELLS = (CELLS_X, CELLS_LOW + CELLS_HIGH, CELLS_Z)
HALF_LENGTH, HALF_WIDTH, BELT_HEIGHT = 2.25, 0.9, 0.1
TOP_PROFILE = [(-2.25, 0.14), (-1.5, 0.18), (-0.9, 0.55), (0.15, 0.55), (0.75, 0.14), (2.25, -0.02)]
AXLE_X, WHEEL_Y, WHEEL_Z, WHEEL_RADIUS, WHEEL_WIDTH = 1.4, -0.525, 0.8, 0.35, 0.26
ARCH_RADIUS = 0.43
RECESS = 0.07  # how far the dark surface under a removable part is sunk


def top(x):
    for (x0, y0), (x1, y1) in zip(TOP_PROFILE, TOP_PROFILE[1:]):
        if x <= x1:
            return y0 + (y1 - y0) * min(max((x - x0) / (x1 - x0), 0.0), 1.0)
    return TOP_PROFILE[-1][1]


def belt(x):
    return min(top(x) - 0.06, BELT_HEIGHT)


def bottom(x):
    y = -0.40 + 0.3 * max(abs(x) - 1.95, 0.0)
    dx = abs(abs(x) - AXLE_X)
    if dx < ARCH_RADIUS:
        y = max(y, WHEEL_Y + math.sqrt(ARCH_RADIUS**2 - dx**2))
    return y


def half_width(x, y):
    ends = max(abs(x) - 1.65, 0.0) * 0.15
    greenhouse = 0.22 * min(max((y - belt(x)) / 0.45, 0.0), 1.0)
    return HALF_WIDTH - ends - greenhouse


def grid_point(i, j, k):
    x = -HALF_LENGTH + 2.0 * HALF_LENGTH * i / CELLS_X
    if j <= CELLS_LOW:
        y = bottom(x) + (belt(x) - bottom(x)) * j / CELLS_LOW
    else:
        y = belt(x) + (top(x) - belt(x)) * (j - CELLS_LOW) / CELLS_HIGH
    return (x, y, (2.0 * k / CELLS_Z - 1.0) * half_width(x, y))


def classify(axis, max_side, cell):
    """(part name, is window) of one surface cell."""
    i, j, k = cell
    x = -HALF_LENGTH + 2.0 * HALF_LENGTH * (i + 0.5) / CELLS_X
    z = 2.0 * (k + 0.5) / CELLS_Z - 1.0
    part, window = "Body", False
    if axis == 2 and -0.3 < x < 0.75 and 1 <= j < CELLS[1] - 1:
        part = "Door_R" if max_side else "Door_L"
    elif axis == 1 and max_side and 0.75 < x < 1.95 and abs(z) < 0.84:
        part = "Hood"
    elif x > 1.95 and j < CELLS_LOW:
        part = "Bumper_F"
    elif x < -1.95 and j < CELLS_LOW - 1:
        part = "Bumper_R"
    if axis == 2:
        window = CELLS_LOW <= j < CELLS[1] - 1 and -1.2 < x < 0.45 and not -0.45 < x < -0.3
    elif axis == 1 and max_side:
        window = (0.15 < x < 0.75 or -1.5 < x < -0.9) and abs(z) < 0.84
    return part, window


def surface():
    """Quads of the closed body surface as (part, window, outward normal axis, corner keys)."""
    for axis in range(3):
        u, v = (axis + 1) % 3, (axis + 2) % 3
        for max_side in (False, True):
            for a in range(CELLS[u]):
                for b in range(CELLS[v]):
                    cell = [0, 0, 0]
                    cell[axis] = CELLS[axis] if max_side else 0
                    cell[u], cell[v] = a, b
                    corners = []
                    for du, dv in ((0, 0), (1, 0), (1, 1), (0, 1)):
                        at = list(cell)
                        at[u] += du
                        at[v] += dv
                        corners.append(tuple(at))
                    if not max_side:
                        corners.reverse()
                    part, window = classify(axis, max_side, cell)
                    yield part, window, (axis, max_side), corners


def to_blender(p):
    return Vector((p[0], -p[2], p[1]))


def material(name, colour, roughness):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = mat.node_tree.nodes["Principled BSDF"]
    shader.inputs["Base Color"].default_value = (*colour, 1.0)
    shader.inputs["Roughness"].default_value = roughness
    mat.diffuse_color = (*colour, 1.0)
    return mat


def add_object(collection, parent, name, origin, faces, materials):
    """`faces` is a list of (material index, [engine-frame points])."""
    origin = to_blender(origin)
    index, verts, polys = {}, [], []
    for _, points in faces:
        poly = []
        for p in points:
            key = tuple(round(c, 5) for c in p)
            if key not in index:
                index[key] = len(verts)
                verts.append(to_blender(p) - origin)
            poly.append(index[key])
        polys.append(poly)
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], polys)
    for mat in materials:
        mesh.materials.append(mat)
    for polygon, (slot, _) in zip(mesh.polygons, faces):
        polygon.material_index = slot
    mesh.validate()
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    obj.location = origin
    obj.parent = parent
    collection.objects.link(obj)
    return obj


def wheel_faces(segments=24):
    """A wheel around its own centre: tyre, then a recessed-looking hub disc on both sides."""
    def ring(radius, z):
        return [(radius * math.cos(2 * math.pi * s / segments), radius * math.sin(2 * math.pi * s / segments), z)
                for s in range(segments)]

    half = WHEEL_WIDTH / 2
    faces = []
    for z, flip in ((-half, True), (half, False)):
        outer, inner = ring(WHEEL_RADIUS, z), ring(WHEEL_RADIUS * 0.6, z)
        for s in range(segments):
            n = (s + 1) % segments
            quad = [outer[s], outer[n], inner[n], inner[s]]
            faces.append((0, quad[::-1] if flip else quad))
        faces.append((1, inner[::-1] if flip else inner))
    low, high = ring(WHEEL_RADIUS, -half), ring(WHEEL_RADIUS, half)
    for s in range(segments):
        n = (s + 1) % segments
        faces.append((0, [low[s], low[n], high[n], high[s]]))
    return faces


def build():
    if bpy.context.object and bpy.context.object.mode != "OBJECT":
        bpy.ops.object.mode_set(mode="OBJECT")
    old = bpy.data.collections.get("Car")
    if old:
        for obj in list(old.objects):
            bpy.data.objects.remove(obj)
        bpy.data.collections.remove(old)
    cube = bpy.data.objects.get("Cube")
    if cube:
        bpy.data.objects.remove(cube)
    for mesh in [m for m in bpy.data.meshes if m.users == 0]:
        bpy.data.meshes.remove(mesh)

    collection = bpy.data.collections.new("Car")
    bpy.context.scene.collection.children.link(collection)
    root = bpy.data.objects.new("Car", None)
    collection.objects.link(root)

    paint = material("Paint", (0.55, 0.03, 0.02), 0.35)
    glass = material("Glass", (0.03, 0.05, 0.08), 0.1)
    inner = material("Inner", (0.015, 0.015, 0.015), 0.9)
    tyre = material("Tyre", (0.01, 0.01, 0.01), 0.85)
    hub = material("Hub", (0.35, 0.35, 0.37), 0.3)

    faces = {name: [] for name in ("Body", "Hood", "Door_L", "Door_R", "Bumper_F", "Bumper_R")}
    quads = list(surface())
    # Grid points that only one removable part uses; the dark surface under it sinks there.
    owners = {}
    for part, _, _, corners in quads:
        for c in corners:
            owners.setdefault(c, set()).add(part)
    for part, window, (axis, max_side), corners in quads:
        points = [grid_point(*c) for c in corners]
        faces[part].append((1 if window else 0, points))
        if part != "Body":
            sunk = []
            for c, p in zip(corners, points):
                p = list(p)
                # Border points move a little too, or the two surfaces flicker there.
                depth = RECESS if owners[c] == {part} else 0.004
                p[axis] += -depth if max_side else depth
                sunk.append(tuple(p))
            faces["Body"].append((2, sunk))

    door_z = half_width(0.75, belt(0.75))
    origins = {
        "Body": (0.0, 0.0, 0.0),
        "Hood": (0.75, top(0.75), 0.0),  # rear edge
        "Door_L": (0.75, belt(0.75), -door_z),  # front edge
        "Door_R": (0.75, belt(0.75), door_z),
        "Bumper_F": (HALF_LENGTH, -0.15, 0.0),
        "Bumper_R": (-HALF_LENGTH, -0.15, 0.0),
    }
    for name, list_ in faces.items():
        add_object(collection, root, name, origins[name], list_, [paint, glass, inner])

    wheel = wheel_faces()
    for name, x, z in (("Wheel_FL", AXLE_X, -WHEEL_Z), ("Wheel_FR", AXLE_X, WHEEL_Z),
                       ("Wheel_RL", -AXLE_X, -WHEEL_Z), ("Wheel_RR", -AXLE_X, WHEEL_Z)):
        placed = [(slot, [(p[0] + x, p[1] + WHEEL_Y, p[2] + z) for p in points]) for slot, points in wheel]
        add_object(collection, root, name, (x, WHEEL_Y, z), placed, [tyre, hub])

    return {
        o.name: {"triangles": sum(len(p.vertices) - 2 for p in o.data.polygons)}
        for o in collection.objects if o.type == "MESH"
    }


result = build()
