"""Builds the arena of a shooter for two players and writes arena.glb next to this file.

Run: blender --background --factory-startup --python assets/models/make_arena.py

Frame, in Blender's Z-up axes: +x forward, +y left, +z up; the exporter turns it into the
engine's +x forward, +y up, +z right. The floor is 40 x 40 m with its top at 0, and nothing
that is seen lies below it.

The half with player 1 is written down once in `half`; the other half is the same turned by
180 degrees about the middle, so that neither player has the better side. Only the colours
tell the sides apart: blue for player 1, orange for player 2.

What the engine's import of maps expects:
- spawn_1, spawn_2: empties at the feet of the players, +x of the empty is where they look;
- zone_<name>: empties whose place and scale are a box, 2 m wide at scale 1;
- col_*: meshes for collisions only, each one convex;
- every other mesh is only seen. What sticks out of the collision meshes is flat (a few
  centimetres) or above the heads.

Before it exports, the script checks that a player can walk between the starts, into both
buildings and through every passage with 1.5 m of room, and stops with an error if not.

The engine reads the base colour and its texture and nothing else of a material, so joints,
cracks, dirt and rust are painted. Each material has a texture of its own that repeats: `SIZE`
has the metres that one takes. Those of walls stand on the floor and are as high as the wall,
so that dirt gathers at the foot. All of it is painted here with numpy; nothing is loaded.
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
PAINT = .012           # height of paint on the floor: less flickers in the distance

# Metres that a texture takes, across and up.
SIZE = {"floor": (8, 8), "plaster": (6, 4.2), "interior": (4, 3.2), "outer": (8, 5), "concrete": (2, 2),
        "roofing": (4, 4), "container blue": (3, 2.6), "container ochre": (3, 2.6), "container red": (3, 2.6),
        "wood": (1.2, 1.2), "sacking": (.6, .6), "metal": (1, 1), "unit": (1, 1), "hazard": (.6, .6),
        "blue": (1, 1), "orange": (1, 1), "white": (1, 1), "lamp": (1, 1)}


# --- Shapes -------------------------------------------------------------------------------

class Arena:
    def __init__(self):
        self.seen = {}     # material -> [vertices, faces, uvs of the corners, smooth]
        self.solid = []    # (name, vertices, faces)
        self.plan = []     # (x, y, half length, half width, yaw, bottom, top) of what is solid
        self.empties = []  # (name, position, yaw, scale)
        self.turn = 0      # 0 or pi: the half being built

    def place(self, x, y, yaw):
        c, s = math.cos(self.turn), math.sin(self.turn)
        return x * c - y * s, x * s + y * c, yaw + self.turn

    def points(self, frame, local):
        """From the frame (x, y, yaw) of a thing into the arena."""
        x, y, yaw = self.place(*frame)
        c, s = math.cos(yaw), math.sin(yaw)
        return [(x + a * c - b * s, y + a * s + b * c, z) for a, b, z in local]

    def face(self, material, frame, local, uvs, smooth=False):
        vertices, faces, corners, flags = self.seen.setdefault(material, ([], [], [], []))
        start = len(vertices)
        vertices += self.points(frame, local)
        faces.append(tuple(range(start, start + len(local))))
        corners += uvs
        flags.append(smooth)

    def flat(self, material, frame, local):
        """A flat face whose texture lies on it in metres, upright on walls. Neighbours with
        the same yaw go on with each other's texture."""
        a, b, c = (np.array(p) for p in local[:3])
        normal = np.cross(b - a, c - a)
        size = SIZE[material]
        x, y, yaw = frame
        along, across = x * math.cos(yaw) + y * math.sin(yaw), y * math.cos(yaw) - x * math.sin(yaw)
        axis = int(np.argmax(abs(normal)))
        pick = {0: lambda p: (p[1] + across, p[2]), 1: lambda p: (p[0] + along, p[2]),
                2: lambda p: (p[0] + along, p[1] + across)}[axis]
        self.face(material, frame, local, [(u / size[0], v / size[1]) for u, v in map(pick, local)])

    def block(self, material, frame, low, high, but=None, skip=()):
        """A box from `low` to `high` in a frame. `but` has other materials for some sides."""
        (a, b, c), (d, e, f) = low, high
        sides = {"-z": [(a, e, c), (d, e, c), (d, b, c), (a, b, c)], "+z": [(a, b, f), (d, b, f), (d, e, f), (a, e, f)],
                 "-y": [(a, b, c), (d, b, c), (d, b, f), (a, b, f)], "+x": [(d, b, c), (d, e, c), (d, e, f), (d, b, f)],
                 "+y": [(d, e, c), (a, e, c), (a, e, f), (d, e, f)], "-x": [(a, e, c), (a, b, c), (a, b, f), (a, e, f)]}
        for side, corners in sides.items():
            if side not in skip and not (side == "-z" and c <= 0):
                self.flat((but or {}).get(side, material), frame, corners)

    def collide(self, name, frame, half_x, profile):
        """A convex solid: `profile`, points (across, height) anticlockwise, along x."""
        local = [(end, b, z) for end in (-half_x, half_x) for b, z in profile]
        n = len(profile)
        faces = [tuple(reversed(range(n))), tuple(range(n, 2 * n))]
        faces += [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)]
        self.add_solid(name, frame, local, faces, half_x, max(abs(b) for b, _ in profile))

    def add_solid(self, name, frame, local, faces, half_x, half_y):
        heights = [z for _, _, z in local]
        self.solid.append((f"col_{name}_{len(self.solid) + 1:03}", self.points(frame, local), faces))
        self.plan.append((*self.place(*frame)[:2], half_x, half_y, frame[2] + self.turn, min(heights), max(heights)))

    def solid_box(self, name, frame, size_x, size_y, bottom, top):
        b = size_y / 2
        self.collide(name, frame, size_x / 2, [(-b, bottom), (b, bottom), (b, top), (-b, top)])

    def box(self, material, name, x, y, size_x, size_y, bottom, top, yaw=0.0, but=None, skip=()):
        frame = (x, y, math.radians(yaw))
        if material:
            self.block(material, frame, (-size_x / 2, -size_y / 2, bottom), (size_x / 2, size_y / 2, top), but, skip)
        if name:
            self.solid_box(name, frame, size_x, size_y, bottom, top)

    def tube(self, material, frame, start, end, radius, sides=6):
        a, b = np.array(start, float), np.array(end, float)
        ahead = (b - a) / np.linalg.norm(b - a)
        one = np.cross(ahead, (0, 0, 1) if abs(ahead[2]) < .9 else (1, 0, 0))
        one /= np.linalg.norm(one)
        two = np.cross(ahead, one)
        ring = [radius * (math.cos(t) * one + math.sin(t) * two) for t in np.arange(sides) * 2 * math.pi / sides]
        length = np.linalg.norm(b - a)
        for i in range(sides):
            p, q = ring[i], ring[(i + 1) % sides]
            u, v = i / sides * .3, (i + 1) / sides * .3
            self.face(material, frame, [tuple(a + p), tuple(a + q), tuple(b + q), tuple(b + p)],
                      [(u, 0), (v, 0), (v, length), (u, length)])
        self.face(material, frame, [tuple(b + p) for p in ring], [(.1, .1)] * sides)

    def empty(self, name, position, yaw=0.0, scale=(1, 1, 1)):
        x, y, yaw = self.place(position[0], position[1], math.radians(yaw))
        self.empties.append((name, (x, y, position[2]), yaw, scale))


HERE = (0.0, 0.0, 0.0)  # the frame of the arena itself


def wall(arena, along_x, fixed, start, end, openings, inside):
    """A wall of a building with openings (middle, width, bottom, top). `inside` is the side
    of the rooms: +1 or -1 along the axis across, 0 for both."""
    axis = "y" if along_x else "x"
    but = {side + axis: "interior" for side, sign in (("+", 1), ("-", -1)) if inside in (0, sign)}
    material = "plaster" if inside else "interior"

    def piece(a, b, bottom, top):
        if b - a > 1e-6 and top - bottom > 1e-6:
            place = ((a + b) / 2, fixed, b - a, WALL) if along_x else (fixed, (a + b) / 2, WALL, b - a)
            arena.box(material, "building", *place, bottom, top, but=but)

    def bar(a, b, c, d, bottom, top, material="metal"):
        """From `a` to `b` along the wall and from `c` to `d` across it."""
        low, high = (a, fixed + c, bottom), (b, fixed + d, top)
        if not along_x:
            low, high = (fixed + c, a, bottom), (fixed + d, b, top)
        arena.block(material, HERE, low, high)

    at = start
    for middle, width, bottom, top in sorted(openings):
        a, b = middle - width / 2, middle + width / 2
        piece(at, a, 0, CEILING)
        piece(a, b, 0, bottom)
        piece(a, b, top, CEILING)
        at = b
        # A steel frame that lies round the opening and a little over the wall on both sides.
        thick, out = .05, WALL / 2 + .015
        bar(a, a + thick, -out, out, bottom, top)
        bar(b - thick, b, -out, out, bottom, top)
        bar(a, b, -out, out, top - thick, top)
        if bottom > 0:
            bar(a - .08, b + .08, -out - .05, out + .05, bottom - .06, bottom + .015, "concrete")
        if inside:
            # A lintel over it, outside.
            near, far = sorted((-inside * WALL / 2, -inside * (WALL / 2 + .03)))
            bar(a - .2, b + .2, near, far, top + .02, top + .2, "concrete")
    piece(at, end, 0, CEILING)


def building(arena, colour):
    """9 x 7 m, two rooms, two doors, three windows, and stairs up to a roof with a parapet."""
    west, east, south, north = -14.5, -5.5, 7.0, 14.0
    in_ = WALL / 2
    door = lambda middle: (middle, 1.8, 0, 2.2)
    window = lambda middle: (middle, 1.6, 1.0, 2.1)
    wall(arena, True, south + in_, west, east, [door(-12.2), window(-7.6)], 1)
    wall(arena, True, north - in_, west, east, [window(-10.0)], -1)
    wall(arena, False, west + in_, south + WALL, north - WALL, [], 1)
    wall(arena, False, east - in_, south + WALL, north - WALL, [window(9.0), door(12.0)], -1)
    wall(arena, False, -9.6, south + WALL, 11.4, [], 0)  # between the rooms
    x, y = (west + east) / 2, (south + north) / 2
    arena.box("roofing", "roof", x, y, east - west, north - south, CEILING, ROOF,
              but={"-z": "concrete", "-x": "concrete", "+x": "concrete", "-y": "concrete", "+y": "concrete"})
    arena.block("concrete", HERE, (west + WALL, south + WALL, 0), (east - WALL, north - WALL, PAINT),
                skip=("-x", "+x", "-y", "+y"))

    # The stairs climb north along the west wall to a landing; for collisions they are a ramp.
    width, foot, head = 1.6, 7.0, 12.4
    middle, steps = west - width / 2, 18
    for i in range(steps):
        a, b = foot + (head - foot) * i / steps, foot + (head - foot) * (i + 1) / steps
        high = ROOF * (i + 1) / steps
        arena.box("concrete", None, middle, (a + b) / 2, width, b - a, 0, high - .04, skip=("+y", "+z"))
        arena.block("concrete", HERE, (middle - width / 2 - .02, a - .025, high - .04), (middle + width / 2, b, high), skip=("+y", "+x"))
        arena.block("hazard" if i in (0, steps - 1) else "metal", HERE, (middle - width / 2 + .1, a - .02, high),
                    (middle + width / 2 - .1, a + .03, high + .006), skip=("-x", "+x"))
    frame, long, wide = (middle, (foot + head) / 2, math.pi / 2), (head - foot) / 2, width / 2
    ramp = [(end * long, b, z) for end, high in ((-1, 0), (1, ROOF)) for b, z in ((-wide, -.1), (wide, -.1), (wide, high), (-wide, high))]
    arena.add_solid("ramp", frame, ramp, [(3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)], long, wide)
    arena.box("concrete", "landing", middle, (head + north) / 2, width, north - head, 0, ROOF)

    # The parapet, open to the landing, with a coping of concrete.
    thick, top = .2, ROOF + 1.0
    for px, py, a, b in ((x, south + thick / 2, east - west, thick),
                         ((west - width + east) / 2, north - thick / 2, east - west + width, thick),
                         (east - thick / 2, y, thick, north - south - 2 * thick),
                         (west + thick / 2, (south + thick + head) / 2, thick, head - south - thick),
                         (west - width + thick / 2, (head + north - thick) / 2, thick, north - thick - head)):
        arena.box("plaster", "parapet", px, py, a, b, ROOF, top - .06, skip=("+z",))
        arena.solid.pop(), arena.plan.pop()
        arena.solid_box("parapet", (px, py, 0.0), a, b, ROOF, top)
        arena.block("concrete", HERE, (px - a / 2 - .03, py - b / 2 - .03, top - .06), (px + a / 2 + .03, py + b / 2 + .03, top))

    # A foot of concrete round the house and a stripe in the colour of the side.
    def strip(material, bottom, high, out, gaps):
        for along_x, fixed, sign, a, b in ((True, south, -1, west, east), (True, north, 1, west, east), (False, east, 1, south, north)):
            at = a
            for left, right in sorted(gaps.get((along_x, fixed), [])) + [(b, b)]:
                if left > at:
                    near, far = sorted((fixed, fixed + sign * out))
                    low, up = (at, near, bottom), (left, far, high)
                    if not along_x:
                        low, up = (near, at, bottom), (far, left, high)
                    arena.block(material, HERE, low, up)
                at = right
    strip("concrete", 0, .3, .03, {(True, south): [(-13.1, -11.3)], (False, east): [(11.1, 12.9)]})
    strip(colour, 2.5, 2.72, .012, {})

    # Pipes, units and lamps, flat or above the heads.
    for px, py in ((east + .07, south + .25), (east + .07, north - .25), (west + 4.0, north + .07)):
        arena.tube("metal", HERE, (px, py, .12), (px, py, ROOF + .1), .05)
        for z in (.6, 1.8, 2.9):
            arena.block("metal", HERE, (px - .07, py - .07, z), (px + .07, py + .07, z + .05))
    for frame in ((-7.6, south, 0.0), (east, 9.0, math.pi / 2), (-13.0, north, math.pi)):
        unit = [(-.42, -.36, 2.3), (.42, -.36, 2.3), (.42, -.36, 2.92), (-.42, -.36, 2.92)]
        arena.block("metal", frame, (-.42, -.36, 2.3), (.42, -.06, 2.92), skip=("-y",))
        arena.face("unit", frame, unit, [(0, 0), (1, 0), (1, 1), (0, 1)])
        for a in (-.3, .3):
            arena.block("metal", frame, (a - .02, -.34, 2.24), (a + .02, 0, 2.3))
    for frame in ((-12.2, south, 0.0), (east, 12.0, math.pi / 2)):
        arena.block("metal", frame, (-.14, -.14, 2.52), (.14, 0, 2.6))
        arena.block("lamp", frame, (-.11, -.12, 2.45), (.11, -.03, 2.52))
    for px in (-12.1, -7.6):
        arena.block("metal", HERE, (px - .08, 9.3, CEILING - .05), (px + .08, 10.9, CEILING))
        arena.block("lamp", HERE, (px - .05, 9.35, CEILING - .08), (px + .05, 10.85, CEILING - .05))
        arena.tube("metal", HERE, (px, 10.9, CEILING - .025), (px, north - WALL, CEILING - .025), .015, 4)
    arena.block("metal", HERE, (west + WALL, 9.2, 1.2), (west + WALL + .09, 9.8, 2.0))
    arena.tube("metal", HERE, (west + WALL + .03, 9.5, 2.0), (west + WALL + .03, 9.5, CEILING), .02, 4)


def container(arena, material, x, y, yaw):
    """20 feet of corrugated steel, doors at its +x end, all of it inside the collision box."""
    frame, long, wide, high = (x, y, math.radians(yaw)), 3.03, 1.22, 2.6
    arena.solid_box("container", frame, 2 * long, 2 * wide, 0, high)
    size = SIZE[material]
    post, rail, period = .13, .12, .28
    for a in (-1, 1):
        for b in (-1, 1):
            low = (min(a * long, a * (long - post)), min(b * wide, b * (wide - post)), .16)
            arena.block(material, frame, low, (low[0] + post, low[1] + post, high - .12), skip=("-z", "+z"))
            for z in (0, high - .12):  # the corner blocks
                low = (min(a * long, a * (long - .18)), min(b * wide, b * (wide - .16)), z)
                arena.block("metal", frame, low, (low[0] + .18, low[1] + .16, z + (.16 if z == 0 else .12)))
    for b in (-1, 1):
        for z, tall in ((.02, .14), (high - .1, .09)):
            low = min(b * (wide - .01), b * (wide - .09))
            arena.block(material, frame, (-long + .18, low, z), (long - .18, low + .08, z + tall))
    for a in (-1, 1):
        for z, tall in ((.02, .14), (high - .1, .09)):
            low = min(a * (long - .01), a * (long - .09))
            arena.block(material, frame, (low, -wide + .16, z), (low + .08, wide - .16, z + tall))

    def corrugated(start, end, place):
        """Waves from `start` to `end`; `place(along, depth, z)` puts them where they belong."""
        count = round((end - start) / period)
        step, waves = (end - start) / count, []
        for i in range(count):
            waves += [(start + (i + t) * step, depth) for t, depth in ((0, 0), (.3, 0), (.5, .036), (.8, .036))]
        waves.append((end, 0))
        for (p, d), (q, e) in zip(waves, waves[1:]):
            corners = [(p, d, .1), (q, e, .1), (q, e, high - .05), (p, d, high - .05)]
            arena.face(material, frame, [place(*c) for c in corners], [(c[0] / size[0], c[2] / size[1]) for c in corners])
    corrugated(-long + post, long - post, lambda s, d, z: (s, -wide + .03 + d, z))
    corrugated(-long + post, long - post, lambda s, d, z: (-s, wide - .03 - d, z))
    corrugated(-wide + post, wide - post, lambda s, d, z: (-long + .03 + d, -s, z))
    arena.block(material, frame, (-long + .02, -wide + .02, high - .1), (long - .02, wide - .02, high - .02), skip=("-x", "+x", "-y", "+y", "-z"))
    # The doors with their bars.
    for b in (-1, 1):
        low = min(b * .012, b * (wide - post))
        arena.block(material, frame, (long - .1, low, .17), (long - .05, low + wide - post - .012, high - .11))
        for c in (.32, .8):
            arena.tube("metal", frame, (long - .025, b * c, .12), (long - .025, b * c, high - .05), .018)
            for z in (.35, 1.2, 2.2):
                arena.block("metal", frame, (long - .05, b * c - .05, z), (long - .005, b * c + .05, z + .06))
        arena.block("metal", frame, (long - .03, min(b * .32, b * .7), 1.05), (long - .008, max(b * .32, b * .7), 1.09))


def crate(arena, x, y, bottom, yaw=0.0):
    """1.2 m of planks behind a frame of boards. The lower half of the texture has the planks,
    the upper half four boards."""
    frame, size, board, deep = (x, y, math.radians(yaw)), 1.2, .13, .03
    half = size / 2
    arena.solid_box("crate", frame, size, size, bottom, bottom + size)
    middle = np.array((0, 0, bottom + half))
    sides = [((0, -1, 0), (1, 0, 0), (0, 0, 1)), ((0, 1, 0), (-1, 0, 0), (0, 0, 1)), ((1, 0, 0), (0, 1, 0), (0, 0, 1)),
             ((-1, 0, 0), (0, -1, 0), (0, 0, 1)), ((0, 0, 1), (1, 0, 0), (0, 1, 0))]
    for number, side in enumerate(sides):
        out, right, up = (np.array(v, float) for v in side)
        at = lambda a, b, c: tuple(middle + a * right + b * up + c * out)
        inner = half - deep
        arena.face("wood", frame, [at(-inner, -inner, inner), at(inner, -inner, inner), at(inner, inner, inner), at(-inner, inner, inner)],
                   [(0, .01), (1, .01), (1, .49), (0, .49)])

        def plank(start, end, row, top=half):
            """A board from `start` to `end` on the side, both (right, up)."""
            a, b = np.array(start, float), np.array(end, float)
            length = np.linalg.norm(b - a)
            ahead = (b - a) / length
            left = np.array((-ahead[1], ahead[0])) * board / 2
            outline = [a - left, b - left, b + left, a + left]
            low, high = .5 + row / 8 + .006, .5 + (row + 1) / 8 - .006
            shift = number * .23 + row * .37
            uvs = [(shift, low), (shift + length / size, low), (shift + length / size, high), (shift, high)]
            arena.face("wood", frame, [at(*p, top) for p in outline], uvs)
            for i in range(4):
                p, q = outline[i], outline[(i + 1) % 4]
                edge = low + .01
                arena.face("wood", frame, [at(*p, inner), at(*q, inner), at(*q, top), at(*p, top)],
                           [(shift, edge), (shift + .4, edge), (shift + .4, edge + .02), (shift, edge + .02)])
        edge = half - board / 2
        plank((-edge, -edge + board / 2), (edge, edge - board / 2), 3, half - .008)
        plank((-half, -edge), (half, -edge), 0)
        plank((-half, edge), (half, edge), 1)
        plank((-edge, -edge + board / 2), (-edge, edge - board / 2), 2)
        plank((edge, -edge + board / 2), (edge, edge - board / 2), 2)


def barrier(arena, x, y, yaw):
    """A concrete barrier, 3 m long, wide at the foot."""
    frame, long = (x, y, math.radians(yaw)), 1.5
    profile = [(-.25, 0), (.25, 0), (.25, .14), (.13, 1.06), (.10, 1.1), (-.10, 1.1), (-.13, 1.06), (-.25, .14)]
    arena.collide("barrier", frame, long, profile)
    for i in range(1, len(profile)):
        (b, z), (c, w) = profile[i], profile[(i + 1) % len(profile)]
        arena.flat("concrete", frame, [(-long, b, z), (-long, c, w), (long, c, w), (long, b, z)][::-1])
    for end in (-1, 1):
        ring = [(end * long, b, z) for b, z in profile]
        arena.face("hazard", frame, ring if end > 0 else ring[::-1], [(p[1] / .6, p[2] / .6) for p in (ring if end > 0 else ring[::-1])])
    for a in (-.9, .9):  # the loops to lift it by
        arena.tube("metal", frame, (a - .1, 0, 1.09), (a - .1, 0, 1.16), .012, 4)
        arena.tube("metal", frame, (a + .1, 0, 1.09), (a + .1, 0, 1.16), .012, 4)
        arena.tube("metal", frame, (a - .11, 0, 1.16), (a + .11, 0, 1.16), .012, 4)


def sandbags(arena, x, y, length, yaw, random):
    """Two rows of bags, 7 layers high, inside a collision box 0.7 m wide."""
    frame, wide, high, layers = (x, y, math.radians(yaw)), .7, 1.1, 7
    arena.solid_box("sandbags", frame, length, wide, 0, high)
    count = round(length / .52)
    step, tall = length / count, high / layers
    around, rings = 8, 5
    vertices, faces, uvs, flags = arena.seen.setdefault("sacking", ([], [], [], []))
    bend = lambda t, power: math.copysign(abs(t) ** power, t)
    for layer in range(layers):
        shift = step / 2 if layer % 2 else 0
        for row in (-1, 1):
            for i in range(count + (1 if shift else 0)):
                a, b = -length / 2 + i * step - shift, -length / 2 + (i + 1) * step - shift
                a, b = max(a, -length / 2), min(b, length / 2)
                turn, sag, lean = random.uniform(-.05, .05), random.uniform(-.008, .008), random.uniform(-.012, .012)
                half = ((b - a) / 2 + .012, wide / 4 + .006, tall / 2 + .014)
                centre = ((a + b) / 2, row * (wide / 4 - .004) + lean, (layer + .5) * tall + sag)
                local, start, u0 = [], len(vertices), random.uniform(0, 1)
                for r in range(rings + 1):
                    t = -math.pi / 2 + math.pi * r / rings
                    for k in range(around):
                        p = 2 * math.pi * (k + .5) / around
                        across = bend(math.cos(t), .45)
                        dx, dy = half[0] * bend(math.sin(t), .7), half[1] * across * bend(math.cos(p), .7)
                        local.append((centre[0] + dx - dy * turn, centre[1] + dy + dx * turn,
                                      max(centre[2] + half[2] * across * bend(math.sin(p), .8), 0)))
                vertices += arena.points(frame, local)
                for r in range(rings):
                    for k in range(around):
                        n = (k + 1) % around
                        faces.append((start + r * around + k, start + (r + 1) * around + k, start + (r + 1) * around + n, start + r * around + n))
                        lie = lambda r, k: (u0 + r / rings * (b - a) / .6, k / around * 1.0)
                        uvs.extend([lie(r, k), lie(r + 1, k), lie(r + 1, k + 1), lie(r, k + 1)])
                        flags.append(True)


def rubble(arena, random):
    """Chips of concrete along the walls, too small to stumble over."""
    lines = [((-19.8, -19), (-19.8, 19)), ((-19, 19.8), (19, 19.8)), ((-14.2, 14.25), (-5.6, 14.25)), ((-5.2, 7), (-5.2, 11)),
             ((-15, -5.8), (-15.15, 0)), ((-16.3, 7), (-16.3, 13.5))]
    for (a, b), (c, d) in lines:
        for _ in range(int(math.hypot(c - a, d - b) * 1.6)):
            t, size = random.uniform(), random.uniform(.015, .055)
            frame = (a + (c - a) * t + random.uniform(-.1, .1), b + (d - b) * t + random.uniform(-.1, .1), random.uniform(0, 3))
            low, top = size * 1.3, size * random.uniform(.5, 1.0)
            foot = [(-low, -low * .8, 0), (low, -low * .6, 0), (low * .8, low, 0), (-low * .7, low * .7, 0)]
            head = [(p[0] * .5, p[1] * .6, top) for p in foot]
            arena.flat("concrete", frame, head)
            for i in range(4):
                arena.flat("concrete", frame, [foot[i], foot[(i + 1) % 4], head[(i + 1) % 4], head[i]])


def corner_marks(arena, material, x, y, half_x, half_y, length=1.2, wide=.12):
    for a in (-1, 1):
        for b in (-1, 1):
            cx, cy = x + a * half_x, y + b * half_y
            for dx, dy in ((length, wide), (wide, length)):
                low = (min(cx, cx - a * dx), min(cy, cy - b * dy), 0)
                if dx == wide:  # not twice over the corner
                    low = (low[0], low[1] + (wide if b < 0 else 0), 0)
                    dy = length - wide
                arena.block(material, HERE, low, (low[0] + dx, low[1] + dy, PAINT), skip=("-x", "+x", "-y", "+y"))


def half(arena, player, colour, steel):
    random = np.random.RandomState(7)  # the same for both halves
    arena.empty(f"spawn_{player}", (-17.0, -16.0, 0), 43)
    arena.empty(f"zone_base_{player}", (-16.5, -16.0, 1.5), 0, (3.5, 4.0, 1.5))
    corner_marks(arena, colour, -16.7, -16.0, 2.3, 2.3)
    building(arena, colour)
    container(arena, steel, -13.8, -3.0, 90)
    # The wall that hides the start.
    frame = (-13.2, -12.4, math.radians(133))
    arena.solid_box("cover", frame, 4.4, .3, 0, 2.4)
    arena.block("concrete", frame, (-2.2, -.15, 0), (2.2, .15, 2.34), skip=("+z",))
    arena.block("concrete", frame, (-2.23, -.18, 2.34), (2.23, .18, 2.4))
    arena.block("concrete", frame, (-2.2, -.2, 0), (2.2, .2, .2))
    arena.block(colour, frame, (-2.2, -.16, 1.75), (2.2, .16, 1.95), skip=("-x", "+x"))
    for x, y, yaw in ((-8.0, -14.0, 90), (-8.8, -7.6, 0), (-9.0, 2.6, 0), (-1.6, 10.4, 90)):
        barrier(arena, x, y, yaw)
    sandbags(arena, -2.4, 16.0, 2.6, 20, random)
    sandbags(arena, -18.8, 4.0, 2.4, 0, random)
    for x, y, bottom in ((-4.6, -6.0, 0), (-3.3, -6.0, 0), (-4.6, -7.3, 0), (-4.0, -6.1, 1.2)):
        crate(arena, x, y, bottom)
    rubble(arena, random)
    # Two sides of the outer wall: pillars, a foot and a coping.
    for x, y, yaw in ((-HALF, 0, -math.pi / 2), (0, HALF, math.pi)):
        frame = (x, y, yaw)  # +y of the frame leads into the arena
        arena.block("outer", frame, (-HALF - .5, -.5, 0), (HALF, 0, OUTER_WALL), skip=("+z", "-x", "+x"))
        arena.block("concrete", frame, (-HALF - .55, -.55, OUTER_WALL), (HALF - .05, .05, OUTER_WALL + .12))
        arena.block("concrete", frame, (-HALF, 0, 0), (HALF, .04, .25))
        for i in range(10):
            a = -18 + 4 * i
            arena.block("outer", frame, (a - .22, 0, 0), (a + .22, .08, OUTER_WALL))


def arena():
    made = Arena()
    made.solid_box("floor", HERE, 2 * HALF + 1, 2 * HALF + 1, -.5, 0)
    made.flat("floor", HERE, [(-HALF, -HALF, 0), (HALF, -HALF, 0), (HALF, HALF, 0), (-HALF, HALF, 0)])
    for x, y, a, b in ((0, HALF + .25, 2 * HALF + 1, .5), (0, -HALF - .25, 2 * HALF + 1, .5),
                       (HALF + .25, 0, .5, 2 * HALF), (-HALF - .25, 0, .5, 2 * HALF)):
        made.solid_box("outer", (x, y, 0.0), a, b, -.2, OUTER_WALL)
    # Across the line between the starts.
    container(made, "container red", 0, 0, 133)
    made.empty("zone_middle", (0, 0, 1.5), 0, (4.5, 4.5, 1.5))
    corner_marks(made, "white", 0, 0, 4.4, 4.4, .9, .1)
    for player, turn, colour, steel in ((1, 0.0, "blue", "container blue"), (2, math.pi, "orange", "container ochre")):
        made.turn = turn
        half(made, player, colour, steel)
    return made


# --- Pictures -----------------------------------------------------------------------------
# Row 0 is the bottom. Everything repeats without a seam, across and up, except where a wall
# has a foot and a head.

def noise(shape, across, up, seed):
    """Smooth noise in 0..1 with `across` x `up` cells."""
    h, w = shape
    grid = np.random.RandomState(seed).rand(up, across)

    def weights(n, cells):
        at = (np.arange(n) + .5) / n * cells
        low = np.floor(at).astype(int)
        t = at - low
        return low % cells, (low + 1) % cells, t * t * (3 - 2 * t)
    a, b, t = weights(h, up)
    rows = grid[a] * (1 - t)[:, None] + grid[b] * t[:, None]
    a, b, t = weights(w, across)
    return rows[:, a] * (1 - t) + rows[:, b] * t


def layered(shape, across, up, seed, octaves=5, fade=.55):
    total, weight = 0.0, 0.0
    for n in range(octaves):
        if across * 2**n > shape[1] or up * 2**n > shape[0]:
            break
        total = total + noise(shape, across * 2**n, up * 2**n, seed + n) * fade**n
        weight += fade**n
    return total / weight


def ramp(x, low, high):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


def mix(a, b, t):
    return a + (np.asarray(b, float) - a) * (t[..., None] if np.ndim(t) == 2 else t)


def ground(shape, colour):
    return np.ones((*shape, 3)) * np.array(colour, float)


def metres(name, shape):
    w, h = SIZE[name]
    return np.meshgrid((np.arange(shape[1]) + .5) / shape[1] * w, (np.arange(shape[0]) + .5) / shape[0] * h)


def joint(x, every, wide):
    """1 in the lines that repeat at `every`, 0 away from them."""
    near = abs((x + every / 2) % every - every / 2)
    return 1 - ramp(near, wide / 2, wide)


def cracks(shape, across, up, seed, wide=.006, much=.55):
    line = abs(layered(shape, across, up, seed, 5) - .5)
    return (1 - ramp(line, wide * .3, wide)) * ramp(layered(shape, max(across // 2, 1), max(up // 2, 1), seed + 50, 2), much, much + .08)


def relief(height, strength):
    """What light from above and the left makes of a height."""
    slope = (np.roll(height, 1, 0) - np.roll(height, -1, 0)) + .5 * (np.roll(height, -1, 1) - np.roll(height, 1, 1))
    return np.clip(1 + slope * strength, .55, 1.45)[..., None]


def grit(shape, seed, much):
    return 1 + (np.random.RandomState(seed).rand(*shape) - .5)[..., None] * much


def paint_floor():
    s = (2048, 2048)
    x, y = metres("floor", s)
    c = ground(s, (.47, .455, .425)) * (.80 + .40 * layered(s, 4, 4, 1))[..., None]
    slab = np.random.RandomState(3).rand(4, 4)[(y // 2).astype(int), (x // 2).astype(int)]
    c *= (.93 + .14 * slab)[..., None]
    edge = np.maximum(joint(x, 2, .16), joint(y, 2, .16)) * layered(s, 16, 16, 9, 3)
    c = mix(c, (.30, .28, .245), edge * .7)
    c = mix(c, (.27, .25, .22), ramp(layered(s, 5, 5, 20), .56, .74) * .55)
    c = mix(c, (.60, .58, .54), ramp(layered(s, 6, 6, 27), .60, .78) * .4)
    c = mix(c, (.19, .18, .165), cracks(s, 6, 6, 31) * .8)
    c = mix(c, (.17, .16, .15), np.maximum(joint(x, 2, .022), joint(y, 2, .022)) * .9)
    return c * relief(layered(s, 64, 64, 40, 5, .7), .7) * grit(s, 5, .09)


def dirt_at_foot(c, y, s, high, seed, colour=(.27, .235, .19)):
    edge = high * (.35 + 1.1 * layered(s, 12, 6, seed))
    return mix(c, colour, (1 - ramp(y, 0, edge)) * .75)


def streaks(s, seed, across=90):
    return ramp(layered(s, across, 2, seed, 3) * (.6 + .8 * layered(s, 6, 3, seed + 9, 2)), .50, .85)


def bricks(x, y, shape, seed):
    row = np.floor(y / .0875).astype(int)  # 48 rows on 4.2 m
    shifted = x / .25 + .5 * (row % 2)
    tone = np.random.RandomState(seed).rand(48, 24)[row % 48, np.floor(shifted).astype(int) % 24]
    c = ground(shape, (.44, .27, .20)) * (.75 + .5 * tone)[..., None]
    lines = np.maximum(joint(shifted * .25, .25, .014), joint(y, .0875, .014))
    return mix(c, (.52, .48, .42), lines)


def paint_plaster():
    s = (1024, 2048)
    x, y = metres("plaster", s)
    c = ground(s, (.71, .625, .49)) * (.86 + .28 * layered(s, 6, 4, 60))[..., None]
    c = mix(c, (.80, .73, .60), ramp(layered(s, 5, 4, 66), .55, .75) * .5)
    c = mix(c, (.45, .38, .29), streaks(s, 70) * .38)
    c = c * relief(layered(s, 96, 64, 75, 4, .7), .5)
    # Where the plaster fell off the bricks show; its broken edge has a dark and a light rim.
    lost = layered(s, 7, 5, 81, 6) + .10 * (1 - ramp(y, .2, 1.4)) - .06 * ramp(y, 2.2, 3)
    hole = ramp(lost, .665, .672)
    c = mix(c, (.84, .79, .68), ramp(lost, .645, .66) * .6)
    c = mix(c, bricks(x, y, s, 5) * (.8 + .2 * ramp(lost, .672, .70))[..., None], hole)
    c = mix(c, (.33, .28, .21), cracks(s, 6, 4, 90) * .7)
    return dirt_at_foot(c, y, s, .7, 95) * grit(s, 6, .07)


def paint_interior():
    s = (1024, 1024)
    x, y = metres("interior", s)
    c = ground(s, (.60, .58, .52)) * (.86 + .26 * layered(s, 4, 3, 100))[..., None]
    low = ground(s, (.30, .37, .33)) * (.86 + .26 * layered(s, 5, 4, 106))[..., None]
    c = mix(c, low, 1 - ramp(y, 1.195, 1.205))
    c = mix(c, (.20, .24, .22), 1 - ramp(abs(y - 1.2), .012, .02))
    flakes = ramp(layered(s, 9, 8, 111, 6), .67, .68)
    c = mix(c, ground(s, (.56, .53, .47)) * (.8 + .3 * layered(s, 30, 30, 118, 3))[..., None], flakes)
    c = mix(c, (.36, .32, .26), streaks(s, 121, 50) * .35)
    c = mix(c, (.24, .22, .19), cracks(s, 5, 4, 130) * .7)
    c = mix(c, (.33, .31, .28), ramp(y, 2.5, 3.2) * .3)
    return dirt_at_foot(c, y, s, .35, 135) * grit(s, 7, .06)


def paint_outer():
    """Walls of cast concrete: panels of 2 x 2.5 m with the holes of the formwork."""
    s = (1024, 2048)
    x, y = metres("outer", s)
    c = ground(s, (.53, .53, .51)) * (.82 + .34 * layered(s, 8, 5, 140))[..., None]
    tone = np.random.RandomState(12).rand(2, 4)[(y // 2.5).astype(int), (x // 2).astype(int)]
    c *= (.92 + .15 * tone)[..., None]
    c = c * relief(layered(s, 90, 60, 147, 4, .7), .5)
    c = mix(c, (.29, .285, .26), streaks(s, 151, 110) * (.35 + .65 * ramp(y, 1, 5)) * .6)
    seam = np.maximum(joint(x, 2, .03), joint(y, 2.5, .03) * (y > .2) * (y < 4.8))
    c = mix(c, (.24, .24, .23), seam * .85)
    hole = np.hypot((x - .5) % 1 - .5, (y - .625) % 1.25 - .625)
    c = mix(c, (.66, .66, .63), (1 - ramp(abs(hole - .034), .004, .010)) * .5)
    c = mix(c, (.17, .17, .16), 1 - ramp(hole, .022, .030))
    c = mix(c, (.22, .21, .19), cracks(s, 8, 5, 160) * .7)
    return dirt_at_foot(c, y, s, .9, 165) * grit(s, 8, .07)


def paint_concrete():
    s = (1024, 1024)
    c = ground(s, (.55, .54, .51)) * (.80 + .38 * layered(s, 3, 3, 170))[..., None]
    c = c * relief(layered(s, 40, 40, 177, 5, .75), .8)
    pores = ramp(layered(s, 90, 90, 182, 2), .80, .86)
    c = mix(c, (.31, .30, .28), pores * .75)
    c = mix(c, (.37, .34, .29), ramp(layered(s, 4, 4, 186), .56, .74) * .5)
    return mix(c, (.27, .26, .24), cracks(s, 4, 4, 191) * .7) * grit(s, 9, .08)


def paint_roofing():
    s = (1024, 1024)
    x, y = metres("roofing", s)
    strip = np.random.RandomState(4).rand(4)[(y // 1).astype(int)]
    c = ground(s, (.265, .26, .26)) * (.82 + .3 * layered(s, 5, 5, 200))[..., None] * (.92 + .16 * strip)[..., None]
    c = mix(c, (.13, .13, .135), joint(y + .03 * layered(s, 8, 8, 206, 2), 1, .05) * .85)
    c = mix(c, (.42, .39, .34), ramp(layered(s, 4, 4, 210), .56, .76) * .5)
    return c * relief(layered(s, 128, 128, 215, 3, .8), 1.0) * grit(s, 10, .16)


def paint_container(colour, seed):
    s = (1024, 1024)
    x, y = metres("container blue", s)
    c = ground(s, colour) * (.84 + .3 * layered(s, 5, 4, seed))[..., None]
    c = mix(c, np.array(colour) * .5 + .32, ramp(layered(s, 4, 6, seed + 7), .55, .75) * .35)  # bleached
    c = mix(c, (.22, .15, .10), streaks(s, seed + 13, 70) * .45)
    where = layered(s, 9, 8, seed + 20, 6) + .13 * (1 - ramp(y, .1, .7)) + .05 * ramp(y, 2.35, 2.6)
    rust = ground(s, (.36, .18, .09)) * (.6 + .8 * layered(s, 40, 40, seed + 27, 4))[..., None]
    c = mix(c, np.array(colour) * .55, ramp(where, .635, .665) * .7)
    c = mix(c, rust, ramp(where, .665, .685))
    scratches = ramp(noise(s, 14, 512, seed + 40) * noise(s, 5, 7, seed + 41), .74, .80)
    c = mix(c, (.55, .53, .50), scratches * .5)
    return dirt_at_foot(c, y, s, .4, seed + 45) * grit(s, 11, .04)


def paint_wood():
    s = (1024, 1024)
    h = s[0]
    v = (np.arange(h) + .5) / h
    c = np.zeros((*s, 3))
    x = np.broadcast_to((np.arange(s[1]) + .5) / s[1], s)
    # Below: seven planks. Above: four boards.
    index = np.where(v < .5, np.floor(v / .5 * 7), 7 + np.floor((v - .5) * 8)).astype(int)
    inside = np.where(v < .5, v / .5 * 7 % 1, (v - .5) * 8 % 1)
    random = np.random.RandomState(14)
    tone, shift = random.rand(11), random.randint(0, s[1], 11)
    grain = layered(s, 3, 128, 220, 3, .7) * .6 + layered(s, 6, 32, 225, 3) * .4
    grain = np.stack([np.roll(grain[i], shift[index[i]]) for i in range(h)])
    c = ground(s, (.60, .43, .25)) * (.62 + .72 * grain)[..., None] * (.82 + .3 * tone[index])[:, None, None]
    c = mix(c, (.42, .37, .31), ramp(layered(s, 5, 9, 231), .5, .75) * .5)
    gap = np.minimum(inside, 1 - inside)[:, None] * np.ones(s)
    c = mix(c, (.10, .07, .045), (1 - ramp(gap, .015, .05)) * np.where(v < .5, .95, .45)[:, None])
    # Nails near the ends of the boards and of the planks.
    for at in (.055, .945):
        for off in (.3, .7):
            distance = np.hypot((x - at) * 1.2, ((inside - off) * np.where(v < .5, .086, .15))[:, None])
            c = mix(c, (.13, .12, .12), 1 - ramp(distance, .004, .007))
    return c * grit(s, 12, .07)


def paint_sacking():
    s = (512, 512)
    x, y = metres("sacking", s)
    c = ground(s, (.56, .49, .35)) * (.78 + .42 * layered(s, 4, 4, 240))[..., None]
    weave = np.sin(x / .6 * 2 * math.pi * 64) * np.sin(y / .6 * 2 * math.pi * 64)
    c = c * (1 + .13 * weave)[..., None]
    c = mix(c, (.33, .28, .20), ramp(layered(s, 5, 5, 246), .54, .75) * .55)
    return c * grit(s, 13, .10)


def paint_metal():
    s = (512, 512)
    c = ground(s, (.29, .30, .30)) * (.82 + .34 * layered(s, 5, 5, 250))[..., None]
    c = mix(c, (.36, .20, .11), ramp(layered(s, 7, 7, 256, 6), .62, .70) * .75)
    return c * grit(s, 14, .06)


def paint_unit():
    """The front of an air conditioner: a fan behind a grille."""
    s = (256, 256)
    y, x = np.mgrid[0:256, 0:256] / 255.0
    c = ground(s, (.70, .69, .65)) * (.88 + .2 * layered(s, 4, 4, 260))[..., None]
    r = np.hypot((x - .42) * 1.35, y - .5)
    angle = np.arctan2(y - .5, (x - .42) * 1.35)
    fan = ground(s, (.12, .12, .13)) * (1 + .5 * (np.sin(angle * 5 + r * 9) > 0))[..., None]
    c = mix(c, fan, 1 - ramp(r, .40, .41))
    rings = (1 - ramp(abs(r * 16 % 1 - .5), .12, .22)) * (r < .42)
    c = mix(c, (.55, .55, .52), rings)
    c = mix(c, (.45, .45, .43), 1 - ramp(r, .07, .08))
    border = np.minimum(np.minimum(x, 1 - x), np.minimum(y, 1 - y))
    c = mix(c, (.33, .32, .30), 1 - ramp(border, .008, .02))
    c = mix(c, (.36, .25, .16), streaks(s, 266, 30) * .4)
    return c


def paint_hazard():
    s = (256, 256)
    y, x = np.mgrid[0:256, 0:256] / 256.0
    yellow = ramp(abs((x + y) * 3 % 1 - .5), .24, .26)
    c = mix(ground(s, (.12, .12, .12)), (.78, .60, .10), yellow)
    c = mix(c, (.50, .49, .46), ramp(layered(s, 8, 8, 270, 5), .57, .63) * .85)
    return c * grit(s, 15, .06)


def paint_marks(colour, seed):
    s = (256, 256)
    c = ground(s, colour) * (.85 + .3 * layered(s, 4, 4, seed))[..., None]
    return mix(c, (.45, .43, .40), ramp(layered(s, 9, 9, seed + 6, 5), .56, .64) * .75) * grit(s, 16, .06)


PAINTERS = {
    "floor": paint_floor, "plaster": paint_plaster, "interior": paint_interior, "outer": paint_outer,
    "concrete": paint_concrete, "roofing": paint_roofing, "wood": paint_wood, "sacking": paint_sacking,
    "metal": paint_metal, "unit": paint_unit, "hazard": paint_hazard,
    "container blue": lambda: paint_container((.17, .33, .43), 300),
    "container ochre": lambda: paint_container((.62, .43, .16), 360),
    "container red": lambda: paint_container((.50, .19, .13), 420),
    "blue": lambda: paint_marks((.12, .33, .60), 480), "orange": lambda: paint_marks((.82, .38, .08), 490),
    "white": lambda: paint_marks((.80, .79, .74), 500), "lamp": lambda: ground((8, 8), (1.0, .95, .80)),
}


# --- The way through ------------------------------------------------------------------------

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


# --- Export -------------------------------------------------------------------------------

def material(name):
    colours = np.clip(PAINTERS[name](), 0, 1)
    h, w = colours.shape[:2]
    pixels = np.ones((h, w, 4), np.float32)
    pixels[..., :3] = colours
    image = bpy.data.images.new("arena " + name, w, h)
    image.pixels.foreach_set(pixels.ravel())
    image.pack()
    made = bpy.data.materials.new("arena " + name)
    if made.node_tree is None:
        made.use_nodes = True
    nodes = made.node_tree.nodes
    shader = nodes["Principled BSDF"]
    shader.inputs["Roughness"].default_value = .9
    texture = nodes.new("ShaderNodeTexImage")
    texture.image = image
    made.node_tree.links.new(texture.outputs["Color"], shader.inputs["Base Color"])
    return made


def mesh_object(name, vertices, faces):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def seen_object(name, vertices, faces, uvs, smooth):
    mesh = mesh_object("arena " + name, vertices, faces).data
    mesh.uv_layers.new(name="UVMap").data.foreach_set("uv", np.array(uvs, np.float32).ravel())
    mesh.polygons.foreach_set("use_smooth", smooth)
    mesh.materials.append(material(name))
    return sum(len(face) - 2 for face in faces)


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    made = arena()
    check_passages(made)
    lowest = min(z for vertices, *_ in made.seen.values() for _, _, z in vertices)
    if lowest != 0:
        raise SystemExit(f"arena: something is seen at height {lowest}, below or above the floor")
    seen = {name: seen_object(name, *parts) for name, parts in made.seen.items()}
    solid = 0
    for name, vertices, faces in made.solid:
        mesh_object(name, vertices, faces)
        solid += sum(len(face) - 2 for face in faces)
    for name, place, yaw, scale in made.empties:
        empty = bpy.data.objects.new(name, None)
        empty.location, empty.rotation_euler, empty.scale = place, (0, 0, yaw), scale
        bpy.context.scene.collection.objects.link(empty)
    file = os.path.join(os.path.dirname(os.path.abspath(__file__)), "arena.glb")
    bpy.ops.export_scene.gltf(filepath=file, export_format="GLB", export_yup=True, export_animations=False,
                              export_image_format="JPEG", export_image_quality=88)
    print("arena:", ", ".join(f"{name} {count}" for name, count in seen.items()))
    print(f"arena: {sum(seen.values())} triangles seen, {solid} for collisions "
          f"in {len(made.solid)} meshes, {len(made.empties)} empties")


if __name__ == "__main__":
    main()
