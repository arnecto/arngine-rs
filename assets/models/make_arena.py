"""Builds the arena of a shooter for two players and writes arena.glb next to this file.

Run: blender --background --factory-startup --python assets/models/make_arena.py

STAGE 1: the rough form in plain colours, to agree on the layout. No textures or details yet.

Frame, in Blender's Z-up axes: +x forward, +y left, +z up; the exporter turns it into the
engine's +x forward, +y up, +z right. The floor is 40 x 40 m with its top at 0.

The half with player 1 is written down once in `half`; the other half is the same turned by
180 degrees about the middle, so that neither player has the better side.

What the engine's import of maps expects:
- spawn_1, spawn_2: empties at the feet of the players, +x of the empty is where they look;
- zone_<name>: empties whose place and scale are a box, 2 m wide at scale 1;
- col_*: meshes for collisions only, each one a convex box or wedge;
- every other mesh is only seen.

Before it exports, the script checks that a player can walk between the starts, into both
buildings and through every passage with 1.5 m of room, and stops with an error if not.
"""

import math
import os

import bpy
import numpy as np

HALF = 20.0            # from the middle to the inner face of the outer walls
OUTER_WALL = 5.0       # higher than the eyes of a player on a roof
WALL = .3
CEILING, SLAB = 3.0, .2
ROOF = CEILING + SLAB
PASSAGE = 1.5
PLAYER = .3            # radius of a player for the check of the passages
REACH = 1.8            # what is lower than this over the floor is in a player's way

COLOURS = {"floor light": (.36, .36, .35), "floor dark": (.30, .30, .30), "outer wall": (.42, .43, .44),
           "building": (.62, .54, .42), "roof": (.33, .31, .30), "stairs": (.47, .47, .46),
           "container a": (.13, .30, .42), "container b": (.50, .20, .10), "crate": (.45, .29, .14),
           "barrier": (.58, .58, .55), "sandbags": (.50, .44, .29)}


class Arena:
    def __init__(self):
        self.seen = {}     # colour -> (vertices, faces)
        self.solid = []    # (name, vertices, faces)
        self.plan = []     # (x, y, half length, half width, yaw, bottom, top) of what is solid
        self.empties = []  # (name, position, yaw, scale)
        self.turn = 0      # 0 or pi: the half being built

    def place(self, x, y, yaw):
        c, s = math.cos(self.turn), math.sin(self.turn)
        return x * c - y * s, x * s + y * c, yaw + self.turn

    def prism(self, colour, name, x, y, yaw, half_x, half_y, bottom, tops):
        """A box whose top may slope along its x: `tops` are the heights at its two ends."""
        x, y, yaw = self.place(x, y, yaw)
        c, s = math.cos(yaw), math.sin(yaw)
        corners = [(-half_x, -half_y), (half_x, -half_y), (half_x, half_y), (-half_x, half_y)]
        points = [(x + a * c - b * s, y + a * s + b * c, z)
                  for level in (0, 1) for (a, b) in corners
                  for z in [bottom if level == 0 else tops[0 if a < 0 else 1]]]
        faces = [(3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]
        if colour:
            vertices, all_faces = self.seen.setdefault(colour, ([], []))
            start = len(vertices)
            vertices += points
            all_faces += [tuple(start + i for i in face) for face in faces]
        if name:
            self.solid.append((f"col_{name}_{len(self.solid) + 1:03}", points, faces))
            self.plan.append((x, y, half_x, half_y, yaw, bottom, max(tops)))

    def box(self, colour, name, x, y, size_x, size_y, bottom, top, yaw=0.0):
        self.prism(colour, name, x, y, math.radians(yaw), size_x / 2, size_y / 2, bottom, (top, top))

    def empty(self, name, position, yaw=0.0, scale=(1, 1, 1)):
        x, y, yaw = self.place(position[0], position[1], math.radians(yaw))
        self.empties.append((name, (x, y, position[2]), yaw, scale))

    def wall(self, along_x, fixed, start, end, openings):
        """A wall of a building with openings (middle, width, bottom, top)."""
        def piece(a, b, bottom, top):
            if b - a > 1e-6 and top - bottom > 1e-6:
                middle, length = (a + b) / 2, b - a
                if along_x:
                    self.box("building", "building", middle, fixed, length, WALL, bottom, top)
                else:
                    self.box("building", "building", fixed, middle, WALL, length, bottom, top)
        at = start
        for middle, width, bottom, top in sorted(openings):
            piece(at, middle - width / 2, 0, CEILING)
            piece(middle - width / 2, middle + width / 2, 0, bottom)
            piece(middle - width / 2, middle + width / 2, top, CEILING)
            at = middle + width / 2
        piece(at, end, 0, CEILING)


def building(arena):
    """9 x 7 m, two rooms, two doors, three windows, and stairs up to a roof with a parapet."""
    west, east, south, north = -14.5, -5.5, 7.0, 14.0
    in_ = WALL / 2
    door = lambda middle: (middle, 1.8, 0, 2.2)
    window = lambda middle: (middle, 1.6, 1.0, 2.1)
    arena.wall(True, south + in_, west, east, [door(-12.2), window(-7.6)])
    arena.wall(True, north - in_, west, east, [window(-10.0)])
    arena.wall(False, west + in_, south + WALL, north - WALL, [])
    arena.wall(False, east - in_, south + WALL, north - WALL, [window(9.0), door(12.0)])
    arena.wall(False, -9.6, south + WALL, 11.4, [])  # between the rooms
    x, y = (west + east) / 2, (south + north) / 2
    arena.box("roof", "roof", x, y, east - west, north - south, CEILING, ROOF)

    # The stairs climb north along the west wall to a landing; for collisions they are a ramp.
    width, foot, head = 1.6, 7.0, 12.4
    middle, steps = west - width / 2, 18
    for i in range(steps):
        a, b = foot + (head - foot) * i / steps, foot + (head - foot) * (i + 1) / steps
        arena.box("stairs", None, middle, (a + b) / 2, width, b - a, 0, ROOF * (i + 1) / steps)
    arena.prism(None, "ramp", middle, (foot + head) / 2, math.pi / 2, (head - foot) / 2, width / 2, -.1, (0, ROOF))
    arena.box("stairs", "landing", middle, (head + north) / 2, width, north - head, 0, ROOF)

    # The parapet, open to the landing.
    thick, top = .2, ROOF + 1.0
    arena.box("building", "parapet", x, south + thick / 2, east - west, thick, ROOF, top)
    arena.box("building", "parapet", (west - width + east) / 2, north - thick / 2, east - west + width, thick, ROOF, top)
    arena.box("building", "parapet", east - thick / 2, y, thick, north - south - 2 * thick, ROOF, top)
    arena.box("building", "parapet", west + thick / 2, (south + thick + head) / 2, thick, head - south - thick, ROOF, top)
    arena.box("building", "parapet", west - width + thick / 2, (head + north - thick) / 2, thick, north - thick - head, ROOF, top)


def half(arena, player, container):
    arena.empty(f"spawn_{player}", (-17.0, -16.0, 0), 43)
    arena.empty(f"zone_base_{player}", (-16.5, -16.0, 1.5), 0, (3.5, 4.0, 1.5))
    building(arena)
    arena.box(container, "container", -13.8, -3.0, 6.06, 2.44, 0, 2.6, 90)
    arena.box("outer wall", "cover", -13.2, -12.4, 4.4, .3, 0, 2.4, 133)  # hides the start
    for x, y, yaw in ((-8.0, -14.0, 90), (-8.8, -7.6, 0), (-9.0, 2.6, 0), (-1.6, 10.4, 90)):
        arena.box("barrier", "barrier", x, y, 3.0, .5, 0, 1.1, yaw)
    arena.box("sandbags", "sandbags", -2.4, 16.0, 2.6, .7, 0, 1.1, 20)
    arena.box("sandbags", "sandbags", -18.8, 4.0, 2.4, .7, 0, 1.1, 0)
    for x, y, bottom in ((-4.6, -6.0, 0), (-3.3, -6.0, 0), (-4.6, -7.3, 0), (-4.0, -6.1, 1.2)):
        arena.box("crate", "crate", x, y, 1.2, 1.2, bottom, bottom + 1.2)


def arena():
    made = Arena()
    made.box(None, "floor", 0, 0, 2 * HALF + 1, 2 * HALF + 1, -.5, 0)
    for i in range(10):
        for j in range(10):
            made.box("floor dark" if (i + j) % 2 else "floor light", None,
                     -18 + 4 * i, -18 + 4 * j, 4, 4, -.2, 0)
    for x, y, a, b in ((0, HALF + .25, 2 * HALF + 1, .5), (0, -HALF - .25, 2 * HALF + 1, .5),
                       (HALF + .25, 0, .5, 2 * HALF), (-HALF - .25, 0, .5, 2 * HALF)):
        made.box("outer wall", "outer", x, y, a, b, -.2, OUTER_WALL)
    # Across the line between the starts.
    made.box("container b", "container", 0, 0, 6.06, 2.44, 0, 2.6, 133)
    made.empty("zone_middle", (0, 0, 1.5), 0, (4.5, 4.5, 1.5))
    for player, turn, container in ((1, 0.0, "container a"), (2, math.pi, "container a")):
        made.turn = turn
        half(made, player, container)
    return made


def grow(mask, radius):
    """`mask` widened by a disc of `radius` cells."""
    out, n = np.zeros_like(mask), int(radius)
    size = mask.shape[0]
    for a in range(-n, n + 1):
        for b in range(-n, n + 1):
            if a * a + b * b <= radius * radius:
                to = np.s_[max(a, 0):size + min(a, 0), max(b, 0):size + min(b, 0)]
                from_ = np.s_[max(-a, 0):size + min(-a, 0), max(-b, 0):size + min(-b, 0)]
                out[to] |= mask[from_]
    return out


def flood(room, x, y, cell):
    reached = np.zeros_like(room)
    reached[int((x + HALF) / cell), int((y + HALF) / cell)] = True
    reached &= room
    while True:
        wider = grow(reached, 1) & room
        if (wider == reached).all():
            return reached
        reached = wider


def check_passages(made):
    """Where a player gets to on the ground, and whether there are 1.5 m of room everywhere."""
    cell = .05
    line = np.arange(-HALF + cell / 2, HALF, cell)
    x, y = np.meshgrid(line, line, indexing="ij")
    distance = np.minimum(HALF - abs(x), HALF - abs(y))
    for cx, cy, half_x, half_y, yaw, bottom, top in made.plan:
        if top <= .05 or bottom >= REACH:
            continue
        c, s = math.cos(yaw), math.sin(yaw)
        a = np.maximum(abs((x - cx) * c + (y - cy) * s) - half_x, 0)
        b = np.maximum(abs(-(x - cx) * s + (y - cy) * c) - half_y, 0)
        distance = np.minimum(distance, np.hypot(a, b))
    spawns = {name: place for name, place, _, _ in made.empties if name.startswith("spawn")}
    start = spawns["spawn_1"]
    wide = flood(distance > PASSAGE / 2 - cell, start[0], start[1], cell)
    rooms = {"room a": (-12.2, 9.0), "room b": (-7.6, 9.0)}
    goals = {"spawn_2": spawns["spawn_2"][:2], "foot of the stairs 1": (-15.3, 6.0), "foot of the stairs 2": (15.3, -6.0)}
    for name, (a, b) in rooms.items():
        goals[name + " of building 1"], goals[name + " of building 2"] = (a, b), (-a, -b)
    for name, (a, b) in goals.items():
        if not wide[int((a + HALF) / cell), int((b + HALF) / cell)]:
            raise SystemExit(f"arena: no way of {PASSAGE} m from spawn_1 to {name}")
    # Ground that a player reaches but that no disc of the wanted width covers. Corners leave
    # a little; a narrow passage leaves a patch that is longer than a corner's.
    left = flood(distance > PLAYER, start[0], start[1], cell) & ~grow(wide, PASSAGE / 2 / cell)
    worst, narrow = 0, []
    while left.any():
        a, b = np.argwhere(left)[0]
        patch = flood(left, line[a], line[b], cell)
        where = np.argwhere(patch)
        area = len(where) * cell * cell
        worst = max(worst, area)
        if area > .15:
            middle = line[0] + where.mean(axis=0) * cell
            narrow.append(f"x {middle[0]:.1f}, y {middle[1]:.1f}")
        left &= ~patch
    if narrow:
        raise SystemExit(f"arena: narrower than {PASSAGE} m at " + "; ".join(narrow))
    print(f"arena: all goals reached with {PASSAGE} m of room, largest tight corner {worst:.3f} m2")


def mesh_object(name, vertices, faces, colour=None):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    if colour:
        material = bpy.data.materials.new(name)
        material.use_nodes = True
        shader = material.node_tree.nodes["Principled BSDF"]
        shader.inputs["Base Color"].default_value = (*colour, 1)
        shader.inputs["Roughness"].default_value = .9
        material.diffuse_color = (*colour, 1)
        mesh.materials.append(material)
    mesh.validate()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    made = arena()
    check_passages(made)
    triangles = {"seen": 0, "col": 0}
    for colour, (vertices, faces) in made.seen.items():
        mesh_object("arena " + colour, vertices, faces, COLOURS[colour])
        triangles["seen"] += 2 * len(faces)
    for name, vertices, faces in made.solid:
        mesh_object(name, vertices, faces)
        triangles["col"] += 2 * len(faces)
    for name, place, yaw, scale in made.empties:
        empty = bpy.data.objects.new(name, None)
        empty.location, empty.rotation_euler, empty.scale = place, (0, 0, yaw), scale
        bpy.context.scene.collection.objects.link(empty)
    file = os.path.join(os.path.dirname(os.path.abspath(__file__)), "arena.glb")
    bpy.ops.export_scene.gltf(filepath=file, export_format="GLB", export_yup=True, export_animations=False)
    print(f"arena: {triangles['seen']} triangles seen, {triangles['col']} for collisions "
          f"in {len(made.solid)} meshes, {len(made.empties)} empties")


if __name__ == "__main__":
    main()
