"""Builds a soldier and a rifle from nothing, each as one mesh with one material and a painted
2048 x 2048 colour texture, and writes soldier.glb and rifle.glb next to this file.

Run: blender --background --factory-startup --python assets/models/make_soldier.py
With `-- --no-ao` it leaves out the baked shading (faster, for a look at the shapes).

Frames, as the engine has them after the export: +x forward, +y up, +z right. Here, in
Blender's Z-up frame, that is +x forward, +y left, +z up. The soldier's origin is on the
ground between the feet; the rifle's is in the middle of its pistol grip.

The soldier is measured on the reference sheet: `at(side, row, ahead)` takes pixels of the
sheet, `side` from the centre line to the soldier's left, `row` down the picture, `ahead` from
the axis of the side view. SCALE brings the top of the helmet to 1.80 m; the night vision
device stands above it.

The clothes are one joined surface, open at the neck, the cuffs and the hems: the arms grow out of holes in the grid of the torso and
the legs out of its lower edge, so a skeleton can bend it without gaps. Shoulders, elbows, hips
and knees have extra rings.

The engine reads the base colour and its texture and nothing else of a material, so folds,
stitches, wear and the shading of hollows are painted into the colour. Every part is an
"island" of the texture with a name; the painters below find their place by the position on
the model or by the island's own coordinates in metres. The left and the right half of
mirrored parts, and repeated parts, share an island.
"""

import math
import os
import sys

import bpy
import numpy as np
from mathutils import Vector

GROUND_ROW, HELMET_ROW = 719, 78
HEIGHT = 1.80
SCALE = HEIGHT / (GROUND_ROW - HELMET_ROW)
AHEAD, LEFT, UP = Vector((1, 0, 0)), Vector((0, 1, 0)), Vector((0, 0, 1))
TEXTURE = 2048
GAP = 5  # texels kept free round an island

# Texels per metre of an island, relative to the others: more where the eye goes, less where
# something else covers the part.
DENSITY = {"torso": .62, "neck": .8, "head": 1.1, "helmet": 1.15, "goggles": 1.5, "lens": 1.5, "nvg": 1.3,
           "carrier front": 1.1, "carrier back": 1.1, "cummerbund": .8, "sole": .8, "inside": .3}


def at(side, row, ahead):
    return Vector((ahead * SCALE, side * SCALE, (GROUND_ROW - row) * SCALE))


def lerp(a, b, t):
    return a + (b - a) * t


def table(rows):
    """Linear interpolation in rows of (key, values...), clamped at the ends."""
    def look_up(key):
        if key <= rows[0][0]:
            return rows[0][1:]
        for low, high in zip(rows, rows[1:]):
            if key <= high[0]:
                t = (key - low[0]) / (high[0] - low[0])
                return tuple(lerp(a, b, t) for a, b in zip(low[1:], high[1:]))
        return rows[-1][1:]
    return look_up


def oval(angle, front, back, half, power=2.0):
    """(ahead, side) on a superellipse: 0 is ahead, a quarter turn is the left side."""
    c, s = math.cos(angle), math.sin(angle)
    c = math.copysign(abs(c) ** (2 / power), c)
    s = math.copysign(abs(s) ** (2 / power), s)
    return c * (front if c > 0 else back), s * half


def turn(i, count):
    return 2 * math.pi * i / count


class Mesh:
    """Faces as (points, texture coordinates in metres, island, is a copy). An island is a dict
    with the name that picks its painter, the kind of surface, and `half`: the half size of the
    top of a slab, whose coordinates start in its middle."""

    def __init__(self):
        self.faces = []

    def add(self, faces, coordinates, kind, name, outwards, half=None):
        """Adds faces as one island, all turned so that most of them look along
        `outwards(centre)`."""
        island = {"name": name or kind, "kind": kind, "half": half}
        kept = [(f, c) for f, c in zip(faces, coordinates) if len({tuple(p) for p in f}) >= 3]
        score = sum(area_normal(f).dot(outwards(sum(f, Vector()) / len(f))) for f, _ in kept)
        for f, c in kept:
            self.faces.append((f, c, island, False) if score >= 0 else (f[::-1], c[::-1], island, False))

    def loft(self, rings, kind, caps=(False, False), name=None, axis=None):
        """A skin over closed rings of equal length. Its island is a strip: round the ring, and
        along the rings. `axis` is the way from the first end to the last where the rings turn
        back into the shape."""
        count = len(rings[0])
        middles = [sum(r, Vector()) / count for r in rings]
        steps = [sum((r[(i + 1) % count] - r[i]).length for r in rings) / len(rings) for i in range(count)]
        around = [sum(steps[:i]) for i in range(count + 1)]
        along = [0.0]
        for a, b in zip(rings, rings[1:]):
            along.append(along[-1] + sum((q - p).length for p, q in zip(a, b)) / count)
        faces, coordinates = [], []
        for j, (a, b) in enumerate(zip(rings, rings[1:])):
            for i in range(count):
                k = (i + 1) % count
                faces.append([a[i], a[k], b[k], b[i]])
                coordinates.append([(around[i], along[j]), (around[i + 1], along[j]),
                                    (around[i + 1], along[j + 1]), (around[i], along[j + 1])])
        self.add(faces, coordinates, kind, name, lambda p: p - min(middles, key=lambda m: (m - p).length))
        first, last = middles[0] - middles[1], middles[-1] - middles[-2]
        if axis:
            first, last = -axis, axis
        for wanted, ring, normal in ((caps[0], rings[0], first), (caps[1], rings[-1], last)):
            if wanted:
                self.cap(ring, kind, (name or kind) + " cap", normal)

    def cap(self, ring, kind, name, normal):
        """Closes a ring with a fan; its island is flat, with the origin in the middle."""
        count = len(ring)
        centre = sum(ring, Vector()) / count
        u = (UP if abs(normal.normalized().z) < .8 else AHEAD).cross(normal).normalized()
        v = normal.cross(u).normalized()
        flat = [((p - centre).dot(u), (p - centre).dot(v)) for p in ring]
        fan = [[ring[i], ring[(i + 1) % count], centre] for i in range(count)]
        self.add(fan, [[flat[i], flat[(i + 1) % count], (0.0, 0.0)] for i in range(count)], kind, name,
                 lambda p: normal)

    def slab(self, place, kind, cells=(2, 2), bevel=(0.1, 0.1, 0.35), corner=0.08, name=None, rounded=0.0):
        """A raised patch: `place(u, v, h)` maps u, v in -1..1 and the height h in 0..1. Its
        edge is bevelled, its corners are cut, or `rounded` (0..1) up to an ellipse; it has no
        underside. Its island is the top with the walls folded out round it."""
        across, up = cells

        def bend(i, j):
            u, v = 2 * i / across - 1, 2 * j / up - 1
            if rounded:
                return (u * math.sqrt(1 - rounded * v * v / 2), v * math.sqrt(1 - rounded * u * u / 2))
            if i in (0, across) and j in (0, up):
                return u * (1 - corner), v * (1 - corner)
            return u, v

        def length(points):
            return sum((b - a).length for a, b in zip(points, points[1:]))

        half = (length([place(i / 4 - 1, 0, 1) for i in range(9)]) / 2,
                length([place(0, i / 4 - 1, 1) for i in range(9)]) / 2)
        depth = (place(0, 0, 1) - place(0, 0, 0)).length

        def point(i, j, inset, h):
            u, v = bend(i, j)
            u, v = u * (1 - bevel[0] * inset), v * (1 - bevel[1] * inset)
            out = depth * (1 - h)
            return place(u, v, h), (u * half[0] + (i == across) * out - (i == 0) * out,
                                    v * half[1] + (j == up) * out - (j == 0) * out)

        border = ([(i, 0) for i in range(across)] + [(across, j) for j in range(up)]
                  + [(i, up) for i in range(across, 0, -1)] + [(0, j) for j in range(up, 0, -1)])
        quads = []
        loops = [[point(i, j, inset, h) for i, j in border]
                 for inset, h in ((0, 0.0), (0, 1 - bevel[2]), (1, 1.0))]
        for a, b in zip(loops, loops[1:]):
            for i in range(len(border)):
                k = (i + 1) % len(border)
                quads.append([a[i], a[k], b[k], b[i]])
        top = [[point(i, j, 1, 1.0) for i in range(across + 1)] for j in range(up + 1)]
        for j in range(up):
            for i in range(across):
                quads.append([top[j][i], top[j][i + 1], top[j + 1][i + 1], top[j + 1][i]])
        inside = place(0, 0, -0.5)
        self.add([[p for p, _ in q] for q in quads], [[c for _, c in q] for q in quads], kind, name,
                 lambda p: p - inside, (half[0] * (1 - bevel[0]), half[1] * (1 - bevel[1])))

    def pouch(self, base, out, size, kind="gear", cells=(2, 2), up=UP, lid=0.0, **shape):
        """A box on the point `base` (the centre of its back), standing out along `out`; `size`
        is width, height and depth in pixels. A `lid` covers that part of its height."""
        out = out.normalized()
        across = up.cross(out).normalized()
        upwards = out.cross(across)

        def box(centre, w, h, d, cells, **shape):
            self.slab(lambda u, v, t: centre + across * (u * w * SCALE / 2) + upwards * (v * h * SCALE / 2)
                      + out * (t * d * SCALE), kind, cells, **shape)

        w, h, d = size
        box(base, w, h, d, cells, **shape)
        if lid:
            box(base + upwards * ((h - h * lid + 2) / 2 * SCALE), w + 2, h * lid, d + 1.8, (2, 1), name="lid",
                bevel=(.08, .12, .2), corner=.05)

    def tube(self, path, radii, kind, count=8, caps=(True, True), flat=1.0, across=None, name=None, axis=None):
        """A round bar along `path`; `flat` squeezes it along the second axis. A straight one that
        turns back at its ends, to sink a lens, needs its `axis`."""
        rings = []
        for n, (p, r) in enumerate(zip(path, radii)):
            d = axis or (path[min(n + 1, len(path) - 1)] - path[max(n - 1, 0)]).normalized()
            u = across or (AHEAD if abs(d.x) < 0.8 else LEFT)
            u = (u - d * u.dot(d)).normalized()
            v = d.cross(u)
            rings.append([p + u * (r * math.cos(turn(i, count))) + v * (r * flat * math.sin(turn(i, count)))
                          for i in range(count)])
        self.loft(rings, kind, caps, name, axis)

    def ribbon(self, path, across, width, thick, kind, name="strap"):
        """A strap: a flat box along `path`, `across` is the direction of its width."""
        rings = []
        for n, p in enumerate(path):
            d = (path[min(n + 1, len(path) - 1)] - path[max(n - 1, 0)]).normalized()
            w = (across - d * across.dot(d)).normalized()
            v = d.cross(w)
            w, v = w * (width * SCALE / 2), v * (thick * SCALE / 2)
            rings.append([p - w - v * 0.4, p - w * 0.8 - v, p + w * 0.8 - v, p + w - v * 0.4,
                          p + w * 0.8 + v, p - w * 0.8 + v])
        self.loft(rings, kind, (True, True), name)

    def mirrored(self, copy=True):
        """The same on the other side, with the same places in the texture. `copy` is false if
        the original is not used."""
        other = Mesh()
        other.faces = [([Vector((p.x, -p.y, p.z)) for p in reversed(f)], c[::-1], island, copy)
                       for f, c, island, _ in self.faces]
        return other

    def repeated(self, offsets):
        """This at every offset; all share the places in the texture."""
        other = Mesh()
        for n, offset in enumerate(offsets):
            other.faces += [([p + offset for p in f], c, island, copy or n > 0) for f, c, island, copy in self.faces]
        return other

    def extend(self, other):
        self.faces += other.faces


def area_normal(points):
    total = Vector()
    for a, b in zip(points[1:], points[2:]):
        total += (a - points[0]).cross(b - points[0])
    return total


# The clothes.

TORSO_POINTS = 24
TORSO_POWER = 2.35
TORSO = [  # row, half width, ahead, behind
    (174, 29, 33, 18), (180, 38, 29, 24), (185, 49, 30, 29), (192, 59, 34, 33), (207, 62, 42, 38),
    (224, 65, 48, 40), (242, 66, 50, 41), (260, 65, 50, 40), (285, 63, 50, 38), (310, 62, 52, 36),
    (335, 63, 57, 34), (355, 63, 58, 34), (380, 68, 58, 40), (400, 72, 57, 43), (420, 74, 54, 41),
    (440, 75, 51, 34),
]
ARM_ROWS = (3, 7)  # rows of TORSO at the top and the bottom of the arm hole
ARM_COLUMNS = (4, 8)
ARM = [  # side, row, ahead, half depth, half thickness
    (70, 224, 0, 30, 26), (77, 235, 0, 29.5, 26.5), (84, 247, 1, 28.5, 26.5), (90, 260, 2, 27, 26),
    (97, 276, 4, 26, 25.5), (102, 288, 6, 25.5, 25), (108, 298, 9, 25.5, 24), (115, 308, 13, 25, 22.5),
    (124, 322, 20, 23, 21), (134, 339, 29, 21, 19.5), (143, 356, 38, 18.5, 18), (149, 370, 45, 16.5, 16),
    (152, 377, 48, 14, 13.5),
]
LEG_POWER = 2.15
LEG = [  # row, side, ahead, half width, half depth
    (440, 38, 10, 37, 42), (466, 43, 10, 36.5, 39.5), (482, 46, 9.5, 36, 39), (500, 47, 9, 32.5, 36),
    (516, 48, 9, 29.5, 33.5), (530, 48.5, 10, 27.5, 32.5), (542, 50, 7, 26.5, 31.5), (554, 52, 3, 26, 31),
    (566, 54, 0, 26.5, 31), (580, 56, -3, 27, 30.5), (602, 57, -8.5, 29, 28.5), (626, 59, -9, 27, 29.5),
    (650, 58, -8, 23.5, 28), (668, 60, -8, 21.5, 26.5), (683, 61, -6, 22, 27),
]
torso_at, leg_at = table(TORSO), table(LEG)


def torso_point(row, angle, out=0.0):
    half, front, back = torso_at(row)
    ahead, side = oval(angle, front + out, back + out, half + out, TORSO_POWER)
    return at(side, row, ahead)


def leg_point(row, angle, out=0.0):
    """On the left leg."""
    side, ahead, half, depth = leg_at(row)
    x, y = oval(angle, depth + out, depth + out, half + out, LEG_POWER)
    return at(side + y, row, ahead + x)


def arm_frames():
    """Centre, forward and upward axis and radii of the rings of the left arm."""
    centres = [at(*row[:3]) for row in ARM]
    result = []
    for n, row in enumerate(ARM):
        d = (centres[min(n + 1, len(ARM) - 1)] - centres[max(n - 1, 0)]).normalized()
        if n == 0:
            d = (d + Vector((0, 0.8, 0))).normalized()
        u = Vector((1, 0, 0))
        u = (u - d * u.dot(d)).normalized()
        result.append((centres[n], u, u.cross(d), row[3] * SCALE, row[4] * SCALE))
    return result


def arm_point(place, angle, out=0.0):
    """On the left arm; `place` counts rings, 0 at the shoulder. Angle 0 is ahead, a quarter
    turn is the outer side."""
    frames = arm_frames()
    n = min(int(place), len(frames) - 2)
    t = place - n
    (c0, u0, v0, a0, b0), (c1, u1, v1, a1, b1) = frames[n], frames[n + 1]
    u, v = u0.lerp(u1, t), v0.lerp(v1, t)
    a, b = lerp(a0, a1, t) + out * SCALE, lerp(b0, b1, t) + out * SCALE
    return c0.lerp(c1, t) + u * (a * math.cos(angle)) + v * (b * math.sin(angle))


def fold(place, angle, size):
    """A small wave of the cloth, so that limbs are not smooth pipes (pixels)."""
    return size * (math.sin(2 * angle + 2.7 * place) + .6 * math.sin(3 * angle - 4.1 * place + 1))


def clothes():
    mesh = Mesh()
    rings = [[torso_point(row[0], turn(i, TORSO_POINTS)) for i in range(TORSO_POINTS)] for row in TORSO]
    for p in rings[-1]:  # the lower edge hangs down to the crotch in the middle
        p.z -= 11 * SCALE * math.exp(-(p.y / (24 * SCALE)) ** 2)
    top, bottom = ARM_ROWS
    first, last = ARM_COLUMNS
    faces, coordinates = [], []
    for j, (a, b) in enumerate(zip(rings, rings[1:])):
        for i in range(TORSO_POINTS):
            k = (i + 1) % TORSO_POINTS
            # The holes of both arms.
            if top <= j < bottom and (first <= i < last or first <= TORSO_POINTS - 1 - i < last):
                continue
            faces.append([a[i], a[k], b[k], b[i]])
            step = 2 * math.pi * 57 * SCALE / TORSO_POINTS
            coordinates.append([(i * step, TORSO[j][0] * SCALE), ((i + 1) * step, TORSO[j][0] * SCALE),
                                ((i + 1) * step, TORSO[j + 1][0] * SCALE), (i * step, TORSO[j + 1][0] * SCALE)])
    mesh.add(faces, coordinates, "cloth", "torso", lambda p: Vector((p.x, p.y, 0)))

    half = Mesh()
    # The edge of the arm hole, from the middle of its front edge upwards and round.
    middle = (top + bottom) // 2
    hole = ([rings[j][first] for j in range(middle, top, -1)]
            + [rings[top][i] for i in range(first, last)]
            + [rings[j][last] for j in range(top, bottom)]
            + [rings[bottom][i] for i in range(last, first, -1)]
            + [rings[j][first] for j in range(bottom, middle, -1)])
    count = len(hole)
    places = [0, 1, 2, 3, 3.5, 4, 4.5, 5, 5.5, 6, 6.5, 7, 7.5, 8, 8.5, 9, 9.5, 10, 10.6, 11, 12]
    half.loft([hole] + [[arm_point(n, turn(i, count), fold(n, turn(i, count), .75) if 1 < n < 11 else 0)
                         for i in range(count)] for n in places], "cloth", name="arm")
    # The leg: half of the lower edge of the torso, closed by three points at the crotch.
    edge = rings[-1]
    behind, ahead = edge[TORSO_POINTS // 2], edge[0]
    crotch = [behind.lerp(ahead, t) - Vector((0, 0, drop * SCALE)) for t, drop in ((.25, 4), (.5, 5), (.75, 4))]
    leg = [edge[:TORSO_POINTS // 2 + 1] + crotch]
    rows = [466, 482, 500, 516, 530, 542, 554, 566, 580, 591, 602, 614, 626, 638, 648, 657, 665, 673, 679, 684]
    for row in rows:
        wave = 0 if row > 680 else 1.1 if row > 635 else .7 if row > 565 else .4
        angles = [math.pi / 2 + turn(i - 6, 16) for i in range(16)]
        leg.append([leg_point(row, a, fold(row / 9, a, wave)) for a in angles])
    half.loft(leg, "cloth", name="leg")

    # Pockets with their flaps on the thigh, the calf and the sleeve.
    def on_leg(row, tall, middle, wide, high):
        return lambda u, v, h: leg_point(row - tall * v, math.radians(middle - wide * u), high * h - 1)

    half.slab(on_leg(472, 28, 78, 40, 6.5), "cloth", (4, 3), name="pocket")
    half.slab(on_leg(449, 8, 78, 42, 8.5), "cloth", (4, 1), (.06, .14, .3), name="flap")
    half.slab(on_leg(613, 14, 95, 32, 5.5), "cloth", (3, 2), name="pocket")
    half.slab(on_leg(601, 5, 95, 34, 7.2), "cloth", (3, 1), (.06, .16, .3), name="flap")
    half.slab(lambda u, v, h: arm_point(2.5 - 1.3 * v, math.radians(90 - 46 * u), 5 * h - 1), "cloth", (3, 3), name="sleeve pocket")
    half.slab(lambda u, v, h: arm_point(1.25 - .35 * v, math.radians(90 - 49 * u), 6.8 * h - 1), "cloth", (3, 1), (.06, .16, .3), name="flap")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


# What is worn on the head.

HEAD = [  # row, half width, ahead, behind
    (110, 27, 50, -22), (119, 27.5, 51, -22), (129, 27.5, 52, -21), (139, 27, 53.5, -20), (146, 26.5, 56, -18),
    (153, 25.5, 54.5, -14), (161, 23, 52, -8), (168, 19, 48, 0), (174, 11, 41, 10),
]
HEAD_AXIS = 20
HELMET_AXIS, HELMET_BASE = 14, 113
head_at = table(HEAD)


def head_point(row, angle, out=0.0):
    half, front, back = head_at(row)
    ahead, side = oval(angle, front - HEAD_AXIS + out, HEAD_AXIS - back + out, half + out, 2.2)
    return at(side, row, HEAD_AXIS + ahead)


def helmet_point(angle, rise, out=0.0):
    """On the shell; `rise` is 0 at its widest line and 1 at the top."""
    power = 2.3
    height = (HELMET_BASE - HELMET_ROW) + out
    z = math.sin(rise * math.pi / 2) ** (2 / power)
    wide = max(1 - z**power, 0.0) ** (1 / power)
    ahead, side = oval(angle, (45 + out) * wide, (45 + out) * wide, (38.5 + out) * wide, 2.15)
    return at(side, HELMET_BASE - height * z, HELMET_AXIS + ahead)


def helmet_rim(angle):
    """Row of the lower edge: low at the nape, cut out over the ears."""
    return table([(0, 119), (0.9, 118), (1.35, 114.5), (1.9, 116), (2.35, 134), (math.pi, 139)])(
        abs(math.remainder(angle, 2 * math.pi)))[0]


def head():
    mesh = Mesh()
    rings = [[head_point(row[0], turn(i, 20)) for i in range(20)] for row in HEAD]
    for ring in rings:  # the nose under the mask
        for p in ring:
            row = GROUND_ROW - p.z / SCALE
            if p.x > HEAD_AXIS * SCALE:
                p.x += 5 * SCALE * math.exp(-(p.y / (6 * SCALE)) ** 2 - ((row - 146) / 6) ** 2)
    mesh.loft(rings, "mask", (False, True), "head")
    neck = [(156, 26, 40, -2), (162, 28.5, 41, 0), (165, 28, 39.5, 3), (170, 30.5, 40.5, 7), (174, 31, 38, 11),
            (181, 36, 35, 20), (190, 41, 32, 27)]

    def neck_point(row, half, front, back, angle):
        ahead, side = oval(angle, front - 16, back + 16, half, 2.1)
        return at(side, row, 16 + ahead)

    mesh.loft([[neck_point(*row, turn(i, 20)) for i in range(20)] for row in neck], "cloth", name="neck")

    count = 28
    angles = [turn(i, count) for i in range(count)]
    rim = []
    for inset, lift in ((5, 6), (4, 0), (0, 0)):  # the inner lip, then the edge
        ring = []
        for a in angles:
            p = helmet_point(a, 0.0, -inset)
            p.z = at(0, helmet_rim(a) - lift, 0).z
            ring.append(p)
        rim.append(ring)
    mesh.loft(rim[:2], "black", name="inside")
    shell = rim[1:] + [[helmet_point(a, r) for a in angles] for r in (0.0, .16, .32, .48, .64, .8, .92)]
    mesh.loft(shell, "helmet", (False, True))
    # The nape bag, the mount in front and the night vision device, turned up.
    mesh.pouch(at(0, 117, -28), Vector((-1, 0, .1)), (34, 27, 10), lid=.45)
    mesh.pouch(at(0, 101, 53), Vector((1, 0, .35)), (22, 25, 5), "black", (2, 2), name="part")
    mesh.pouch(at(0, 99, 57), Vector((1, 0, .35)), (13, 17, 6), "black", (1, 2), name="part")
    mesh.tube([at(0, 98, 61), at(0, 92, 68), at(0, 85, 70), at(0, 78, 70)], [.015, .013, .013, .012], "black", 10, flat=1.3)
    mesh.pouch(at(0, 78, 63), UP * .85 + AHEAD * .5, (15, 14, 6), "black", (2, 2), name="part")
    mesh.tube([at(-15, 78, 71), at(15, 78, 71)], [.011, .011], "black", 10)

    half = Mesh()
    axis = (at(15, 60, 65) - at(15, 95, 82)).normalized()
    middle = at(14.5, 75.5, 73)

    def along(stops, count, caps, name):
        half.tube([middle + axis * t for t, _ in stops], [r for _, r in stops], "black", count, caps, name=name, axis=axis)

    # Objective below, eyepiece above, each with a sunk lens.
    along(((-.047, .0150), (-.052, .0172), (-.0505, .0200), (-.030, .0200), (-.026, .0172), (-.006, .0172), (-.004, .0188),
           (.004, .0188), (.006, .0172), (.020, .0172), (.024, .0198), (.045, .0198), (.052, .0165), (.045, .0140)),
          14, (True, True), "nvg")
    # Side rail, ear cup with its arm, chin strap.
    half.slab(lambda u, v, h: helmet_point(math.radians(86 - 36 * u), .20 + .11 * v, 4 * h - 1), "black", (5, 1),
              corner=.05, name="rail")
    half.pouch(helmet_point(math.radians(98), .2, 2), LEFT, (12, 11, 5), "black", (2, 2), name="part", rounded=.8)
    half.pouch(helmet_point(math.radians(52), .17, 2), LEFT + AHEAD * .7, (7, 8, 3), "black", (1, 1), name="part")
    cup = [(25, .80), (27, .92), (32, .92), (33, .84), (34, .98), (40, 1.0), (44, .88), (45.5, .60)]
    half.loft([[at(side, 137 + 18.5 * r * math.sin(turn(i, 16)), 5 + 15.5 * r * math.cos(turn(i, 16)))
                for i in range(16)] for side, r in cup], "helmet", (False, True), "ear cup")
    half.pouch(at(45, 139, 5), LEFT, (15, 13, 2.5), "helmet", (2, 2), name="part")
    half.ribbon([at(44, 129, 4), at(46, 120, 5), at(44.5, 112, 5.5), at(41, 107, 6)], AHEAD, 7, 4, "black", "part")
    half.ribbon([at(35, 114, 33), at(31, 128, 35), at(28.5, 142, 37), at(24.5, 158, 40), at(15, 170, 44), at(0, 175, 46)],
                AHEAD, 6, 2.6, "gear", "thin strap")
    half.ribbon([at(33, 117, -6), at(33.5, 135, 6), at(29, 152, 26), at(25, 158, 38)], AHEAD, 5, 2, "gear", "thin strap")
    half.ribbon([at(26, 131, 46), at(30, 129, 34), at(32, 124, 22)], UP, 9, 2, "black", "thin strap")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    # Goggles: the frame and the lens in it, lower beside the nose.
    def goggle(tall, wide, low, high):
        return lambda u, v, h: head_point(131 - tall * v + (3 * u * u - 1.5 if v < 0 else 0) * -v,
                                          math.radians(-wide * u), low + high * h)

    mesh.slab(goggle(11.5, 74, -1, 7), "black", (12, 2), (.04, .12, .4), .1, "goggles")
    mesh.slab(goggle(8.5, 62, 4.5, 2.6), "glass", (12, 2), (.05, .16, .5), .12, "lens")
    # The microphone of the headset, on the left, and its cable to the button on the chest.
    mesh.tube([at(40, 148, 14), at(36, 157, 34), at(24, 162, 53), at(12, 161, 61)], [.0025] * 4, "black", 5)
    mesh.tube([at(14, 161, 60.5), at(11, 160.8, 62), at(3, 160.5, 62.5)], [.0055, .0075, .0065], "black", 8)
    mesh.tube([at(42, 152, 2), at(47, 166, 8), at(50, 180, 22), at(49, 196, 44), at(44, 210, 60), at(37, 221, 66)],
              [.0028] * 6, "black", 5)
    return mesh


# The armour carrier, the belt and what hangs on them.

def buckle(mesh, centre, out, up, wide, tall, deep=4):
    """A side release buckle: the frame, and the tongue in it."""
    mesh.pouch(centre, out, (wide, tall, deep), "black", (2, 2), up=up, name="part")
    mesh.pouch(centre, out, (wide * .5, tall * .62, deep + 1.6), "black", (1, 1), up=up, name="part")


def carrier():
    mesh = Mesh()
    outline = table([(0, 45), (.5, 46), (.667, 45), (.833, 39), (1, 31)])

    def front(u, v, h):
        t = (v + 1) / 2
        side = u * outline(t)[0]
        return at(side, 336 - 128 * t, 44 + 20 * h - 11 * (side / 46) ** 2 - 4 * max(t - .6, 0) * 2.5)

    def back(u, v, h):
        t = (v + 1) / 2
        side = u * (outline(t)[0] + 2)
        bulge = 36 - 7 * max(t - .75, 0) * 4
        return at(side, 331 - 136 * t, -(33 + bulge * h - 8 * (side / 46) ** 2))

    mesh.slab(front, "gear", (6, 6), (.07, .05, .3), .1, "carrier front")
    mesh.slab(back, "gear", (6, 6), (.09, .06, .3), .12, "carrier back")
    mesh.ribbon([at(-17, 204, -57), at(-15, 199, -62), at(-8, 197, -64), at(8, 197, -64), at(15, 199, -62), at(17, 204, -57)],
                AHEAD, 7, 4, "gear")
    # The cummerbund.
    band = [(279, 7), (278, 11), (305, 13), (332, 11), (331, 7)]
    mesh.loft([[torso_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "gear", name="cummerbund")

    # Three magazine pouches with their magazines, which share a place in the texture.
    row = Mesh()
    row.pouch(at(0, 309, 60), AHEAD, (27.5, 49, 23), cells=(3, 3), name="magazine pouch")
    row.pouch(at(0, 275, 65), AHEAD, (21.5, 32, 13), "black", (2, 2), up=Vector((-.08, .10, 1)).normalized(), name="magazine")
    row.pouch(at(0, 259.5, 63.5), AHEAD, (23, 5, 16), "black", (1, 1), up=Vector((-.08, .10, 1)).normalized(), name="part")
    mesh.extend(row.repeated([at(side, GROUND_ROW, 0) for side in (-29.5, 0, 29.5)]))
    half = Mesh()
    half.pouch(at(55, 306, 45), AHEAD * .75 + LEFT * .66, (26, 53, 18), cells=(3, 3), lid=.38, name="pouch")
    half.pouch(at(71, 307, 6), LEFT, (32, 50, 10), cells=(3, 3), lid=.4, name="pouch")
    half.ribbon([at(33, 222, 57), at(35, 206, 54), at(39, 191, 40), at(41, 181, 20), at(41, 178, 2), at(41, 182, -16),
                 at(39, 193, -34), at(33, 208, -46), at(31, 222, -52)], LEFT, 21, 7, "gear", "shoulder strap")
    buckle(half, at(35.5, 203, 54), Vector((.8, 0, .5)), Vector((-.5, .1, .8)).normalized(), 17, 11)
    mesh.extend(half)
    mesh.extend(half.mirrored())
    # The radio's button on the chest, the radio and its antenna.
    mesh.pouch(at(35, 231, 59), AHEAD, (16, 22, 9), "black", (2, 3), name="part", rounded=.35)
    mesh.pouch(at(35, 229, 67), AHEAD, (10, 10, 3), "black", (2, 2), name="part", rounded=1)
    mesh.pouch(at(58, 228, -20), LEFT * .8 - AHEAD * .6, (17, 30, 10), cells=(2, 2), lid=.3, name="pouch")
    mesh.tube([at(59, 216, -24), at(59, 204, -24), at(60, 201, -24), at(60, 168, -25), at(60, 164, -25)],
              [.0055, .0055, .0028, .0022, .0032], "black", 7)
    return mesh


def belt():
    mesh = Mesh()
    band = [(353, 1), (352, 5), (366, 6.5), (380, 5), (379, 1)]
    mesh.loft([[torso_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "gear", name="belt")
    # The buckle: a frame and two latches.
    mesh.pouch(at(0, 366, 63), AHEAD, (30, 21, 4), "metal", (2, 2), name="part")
    for side in (-9, 9):
        mesh.pouch(at(side, 366, 63), AHEAD, (9, 15, 6), "metal", (1, 2), name="part")
    mesh.pouch(at(66, 367, 18), LEFT + AHEAD * .35, (27, 47, 13), cells=(2, 3), lid=.42, name="pouch")  # left hip
    mesh.pouch(at(47, 367, -37), LEFT * .45 - AHEAD, (43, 48, 16), cells=(3, 3), lid=.5, name="pouch")
    mesh.pouch(at(-43, 362, -39), LEFT * -.45 - AHEAD, (28, 34, 12), lid=.5, name="pouch")

    # The holster on the right: hanger, body, pistol, and the strap round the thigh.
    down = Vector((-.10, 0, 1)).normalized()
    right = -LEFT
    mesh.ribbon([at(-71, 366, 2), at(-76, 384, 3), at(-78, 400, 5)], AHEAD, 22, 4, "gear")
    mesh.pouch(at(-76, 417, 9), right, (30, 58, 15), cells=(2, 4), up=down, name="holster")
    mesh.pouch(at(-76, 408, 11), right, (26, 34, 18), cells=(2, 2), up=down, name="holster", rounded=.2)
    mesh.pouch(at(-79.5, 384, 6), right, (30, 13, 10), "metal", (2, 1), up=down, name="part")
    grip = Vector((.42, 0, 1)).normalized()
    mesh.pouch(at(-79.5, 377, -11), right, (13, 32, 10), "black", (2, 3), up=grip, name="grip")
    mesh.pouch(at(-79.8, 362, -18), right, (15, 4, 11), "black", (1, 1), up=grip, name="part")

    def strap(row, height, out, tilt):
        rings = []
        for r, o in ((-.5, out - 2), (-.5, out), (.5, out), (.5, out - 2)):
            angles = [turn(i, 16) for i in range(16)]
            rings.append([leg_point(row + r * height - tilt * math.sin(a), a, o) for a in angles])
        part = Mesh()
        part.loft(rings, "gear", name="strap")
        return part

    mesh.extend(strap(453, 11, 5.5, 22).mirrored(copy=False))
    half = Mesh()
    half.extend(strap(531, 9, 2.6, 0))
    half.extend(strap(558, 9, 2.6, 0))
    for row in (531, 558):
        half.pouch(leg_point(row, math.radians(105), 2), LEFT, (9, 12, 3), "black", (1, 1), name="part")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


BOOT_YAW, BOOT_SIDE, BOOT_AHEAD = math.radians(16), 62, -9


def limbs():
    """Knee pads, gloves and boots."""
    half = Mesh()

    def knee(tall, wide, low, high, row):
        return lambda u, v, h: leg_point(row - tall * v, math.radians(-6 - wide * u * (1 + .10 * v)),
                                         low + high * h * (1 - .25 * v * v))

    half.slab(knee(29, 56, -1, 7.5, 546), "pad", (8, 6), (.12, .09, .5), rounded=.62, name="knee pad")
    half.slab(knee(19, 38, 5, 4.6, 542), "pad", (6, 4), (.16, .14, .5), rounded=.7, name="knee cap")

    # The glove: d towards the finger tips, f towards the thumb, n out of the back of the hand.
    wrist = at(150.5, 374, 46.5)
    d = (at(170, 440, 66) - at(152, 377, 48)).normalized()
    f = Vector((1, -.30, 0))
    f = (f - d * f.dot(d)).normalized()
    n = d.cross(f)
    if n.y < 0:
        n = -n

    def hand(along, wide, out):
        return wrist + (d * along + f * wide + n * out) * SCALE

    palm = [(-6, 0, 18, 17), (-5, 0, 19, 18), (3, 0, 17.5, 16), (6, 0, 15, 12.5), (14, 1, 17.5, 10.5), (24, 1, 19.5, 9.5),
            (33, 0, 19, 8.5), (37, 0, 18, 6.5)]
    half.loft([[hand(t, c + oval(turn(i, 14), w, w, th, 2.4)[0], oval(turn(i, 14), w, w, th, 2.4)[1]) for i in range(14)]
               for t, c, w, th in palm], "glove", (False, True), "palm")
    for wide, length, start in ((14, 29, 33), (4.7, 33, 34), (-4.7, 31, 34), (-13.6, 25, 32)):
        path, along, out = [], start, 0.0
        for step, bend in ((0, 0), (.34, 6), (.08, 14), (.24, 24), (.08, 32), (.18, 38), (.08, 42)):
            along += length * step * math.cos(math.radians(bend))
            out -= length * step * math.sin(math.radians(bend))
            path.append(hand(along, wide * (1 - .04 * len(path)), out))
        half.tube(path, [.0140, .0136, .0140, .0128, .0131, .0116, .0065], "glove", 8, (False, True), across=f, name="finger")
    half.tube([hand(9, 9, -4), hand(18, 17, -9), hand(29, 21, -14), hand(39, 22, -18), hand(42, 22, -19)],
              [.0165, .0170, .0150, .0125, .0065], "glove", 8, (False, True), across=f, name="finger")
    half.slab(lambda u, v, h: hand(31 - 6.5 * v, 18 * u, 5 + (7.5 + 1.2 * math.cos(u * 7.5)) * h - 2 * u * u), "black", (8, 2),
              (.10, .25, .5), .15, "knuckles")

    # The boot, turned outwards.
    middle = at(BOOT_SIDE, 0, BOOT_AHEAD)

    def sole_point(row, angle, front, back, wide, power):
        ahead, side = oval(angle, front, back, wide, power)
        # Narrower at the heel, and the toes lean inwards.
        side *= 1 - .16 * max(-ahead / 30, 0) - .10 * max(ahead / 74, 0) ** 2
        side -= 3 * max(ahead / 74, 0) ** 2
        x = ahead * math.cos(BOOT_YAW) - side * math.sin(BOOT_YAW)
        y = ahead * math.sin(BOOT_YAW) + side * math.cos(BOOT_YAW)
        return at(0, row, 0) + Vector((middle.x + x * SCALE, middle.y + y * SCALE, 0))

    upper = [(668, 21, 21, 17, 2.1), (678, 23, 23, 18.5, 2.1), (684, 29, 25, 20, 2.1), (689, 38, 26.5, 20.5, 2.1),
             (693, 48, 27, 21, 2.1), (697, 59, 28, 22, 2.2), (701, 67, 29, 23.2, 2.3), (706, 71.5, 29.5, 24.2, 2.35),
             (711, 72, 30, 24.5, 2.4)]
    half.loft([[sole_point(row, turn(i, 20), *shape) for i in range(20)] for row, *shape in upper], "boot")
    sole = [(710, 72, 30, 24.5, 2.4), (710.5, 74, 31.5, 26, 2.4), (716, 74, 31.5, 26, 2.4), (719, 71, 30, 24.5, 2.4)]
    half.loft([[sole_point(row, turn(i, 20), *shape) for i in range(20)] for row, *shape in sole], "sole", (False, True))
    mesh = Mesh()
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


def soldier():
    mesh = Mesh()
    for part in (clothes(), head(), carrier(), belt(), limbs()):
        mesh.extend(part)
    return mesh


# The rifle, in metres round the middle of its grip.

BORE = .088


def shrunk(outline, distance):
    """An outline of (x, z) points in counter-clockwise order, moved inwards."""
    result, count = [], len(outline)
    for i in range(count):
        (ax, az), (bx, bz), (cx, cz) = outline[i - 1], outline[i], outline[(i + 1) % count]
        e, f = Vector((bx - ax, bz - az)).normalized(), Vector((cx - bx, cz - bz)).normalized()
        n, m = Vector((-e.y, e.x)), Vector((-f.y, f.x))
        move = (n + m) * (distance / max(1 + n.dot(m), .4))
        result.append((bx + move.x, bz + move.y))
    return result


def plate(mesh, outline, half, kind, bevel=.0025, name=None, middle=0.0):
    """An outline of (x, z) points with a thickness, its edges bevelled."""
    if sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(outline, outline[1:] + outline[:1])) < 0:
        outline = outline[::-1]
    small = shrunk(outline, bevel)
    rings = [[Vector((x, middle + y, z)) for x, z in ring]
             for y, ring in ((-half, small), (-half + bevel, outline), (half - bevel, outline), (half, small))]
    mesh.loft(rings, kind, name=(name or kind) + " edge")
    for ring, side in ((rings[0], -1), (rings[-1], 1)):
        mesh.add([ring], [[(p.x, p.z) for p in ring]], kind, name or kind, lambda p, s=side: LEFT * s)


def rifle():
    mesh = Mesh()

    def bar(stops, kind, count=16, z=BORE, name=None, caps=(True, True)):
        mesh.tube([Vector((x, 0, z)) for x, _ in stops], [r for _, r in stops], kind, count, caps, name=name, axis=AHEAD)

    def box(x0, x1, half, z0, z1, kind, name=None, middle=0.0, bevel=.0015):
        plate(mesh, [(x0, z0), (x1, z0), (x1, z1), (x0, z1)], half, kind, bevel, name, middle)

    def pin(x, z, radius, y, high=.0022, kind="metal"):
        for side in (-1, 1):
            mesh.tube([Vector((x, side * (y - .001), z)), Vector((x, side * (y + high * .6), z)), Vector((x, side * (y + high), z))],
                      [radius, radius, radius * .75], kind, 8, (False, True), name="part")

    # Upper and lower receiver, magazine well with its flared mouth.
    plate(mesh, [(-.045, .066), (.165, .066), (.165, .108), (-.030, .108), (-.045, .100)], .0165, "metal", .003, "upper")
    plate(mesh, [(-.052, .048), (.010, .040), (.076, .040), (.079, .008), (.141, .008), (.143, .068), (-.052, .068)], .0145, "metal",
          .002, "lower")
    plate(mesh, [(.076, .004), (.143, .004), (.142, .014), (.078, .014)], .0165, "metal", .002, "part")
    for x, z in ((-.036, .060), (.120, .061), (.030, .052), (.055, .052)):
        pin(x, z, .0036, .0145)
    # On the right side the port with its cover and the deflector, the magazine catch; on the
    # left the bolt catch and the selector.
    box(.060, .122, .0012, .076, .097, "metal", "port", -.0170, .0008)
    box(.060, .122, .0014, .069, .0755, "metal", "part", -.0175, .0008)
    plate(mesh, [(.040, .076), (.057, .076), (.057, .096), (.050, .096)], .0045, "metal", .002, "part", -.0185)
    box(.084, .096, .0020, .030, .039, "metal", "part", -.0158, .0008)
    box(.080, .088, .0020, .034, .062, "metal", "part", .0158, .0008)
    plate(mesh, [(-.010, .046), (.012, .049), (.012, .054), (-.010, .056)], .0020, "metal", .0008, "part", .0160)
    mesh.tube([Vector((-.022, -.014, .090)), Vector((-.034, -.0225, .090)), Vector((-.040, -.0265, .090))], [.0065, .0065, .0052],
              "metal", 10, name="part")
    # Grip: rings down a slanted line, with a swell for the palm.
    rings = []
    for z, x, long, wide in ((.046, .000, .021, .0125), (.034, -.001, .0205, .0130), (.018, -.004, .0190, .0142), (.000, -.009, .0195, .0148),
                             (-.018, -.014, .0195, .0148), (-.036, -.0195, .0200, .0143), (-.050, -.024, .0205, .0138), (-.053, -.025, .0185, .0120)):
        rings.append([Vector((x + oval(turn(i, 14), long, long, wide, 2.6)[0], oval(turn(i, 14), long, long, wide, 2.6)[1], z - .25 * (
            oval(turn(i, 14), long, long, wide, 2.6)[0]))) for i in range(14)])
    mesh.loft(rings, "black", (False, True), "rifle grip")
    # Trigger and its guard.
    path = [(.018, .041), (.021, .020), (.028, .0125), (.040, .0105), (.060, .0105), (.072, .013), (.079, .018)]
    mesh.ribbon([Vector((x, 0, z)) for x, z in path], LEFT, .010 / SCALE, .003 / SCALE, "metal", "part")
    mesh.tube([Vector((.044, 0, .042)), Vector((.0415, 0, .034)), Vector((.0415, 0, .026)), Vector((.046, 0, .018))],
              [.0032, .0030, .0028, .0022], "metal", 8, name="part")
    # Magazine, bent forwards, with ribs at its foot.
    rings = []
    for t, grow in ((0, 0), (.2, 0), (.4, 0), (.6, 0), (.8, 0), (.92, 0), (.925, .0022), (.99, .0022), (1, .0008)):
        x, z, lean = .110 + .022 * t * t, .012 - .150 * t, .29 * t
        across = Vector((math.cos(lean), 0, math.sin(lean)))
        rings.append([Vector((x, 0, z)) + across * (a * (.029 + grow)) + Vector((0, b * (.0112 + grow), 0))
                      for a, b in ((1, .55), (.88, 1), (.3, 1), (.22, .86), (-.22, .86), (-.3, 1), (-.88, 1), (-1, .55),
                                   (-1, -.55), (-.88, -1), (-.3, -1), (-.22, -.86), (.22, -.86), (.3, -1), (.88, -1), (1, -.55))])
    mesh.loft(rings, "black", (False, True), "rifle magazine")
    # Stock on its tube, butt pad, latch and sling loops.
    bar([(-.215, .0160), (-.057, .0160), (-.056, .0205), (-.045, .0205)], "metal", 16, .083)
    plate(mesh, [(-.098, .101), (-.104, .064), (-.128, .061), (-.138, .050), (-.178, .046), (-.222, .010), (-.262, -.030), (-.280, -.032),
                 (-.280, .108), (-.112, .108)], .0175, "black", .005, "stock")
    plate(mesh, [(-.279, -.036), (-.279, .110), (-.292, .108), (-.294, .080), (-.294, -.010), (-.290, -.036)], .0190, "rubber", .003, "butt")
    plate(mesh, [(-.112, .058), (-.118, .046), (-.150, .040), (-.156, .047), (-.140, .056)], .0080, "black", .002, "part")
    for x in (-.044, .136):
        mesh.tube([Vector((x, .012, .0655)), Vector((x, .0225, .0640)), Vector((x, .0225, .0510)), Vector((x, .012, .0495))], [.0022] * 4,
                  "metal", 6, name="part")
    # Hand guard, the rails with their teeth.
    bar([(.165, .0235), (.1655, .0262), (.180, .0262), (.181, .0248), (.408, .0248), (.409, .0262), (.421, .0262), (.423, .0225)], "black",
        16, name="hand guard")
    box(-.028, .419, .0078, .106, .1125, "black", "rail bar", bevel=.001)
    box(.183, .407, .0078, .0560, .0660, "black", "rail bar", bevel=.001)
    for side in (-1, 1):
        box(.186, .404, .0040, BORE - .0075, BORE + .0075, "black", "rail bar", side * .0265, .001)
    tooth = Mesh()  # across the rail: a flat top on a wider waist
    profile = ((-.0078, 0), (-.0105, .0022), (-.0082, .0046), (.0082, .0046), (.0105, .0022), (.0078, 0))
    tooth.loft([[Vector((x, y, z)) for y, z in profile] for x in (-.0034, .0034)], "black", (True, True), "tooth")
    mesh.extend(tooth.repeated([Vector((-.021 + .0132 * n, 0, .1122)) for n in range(34) if not 5 <= n <= 8]))

    def turned(part, angle):
        c, s = math.cos(angle), math.sin(angle)
        other = Mesh()
        other.faces = [([Vector((p.x, p.y * c - p.z * s, p.y * s + p.z * c)) for p in f], u, island, True)
                       for f, u, island, _ in part.faces]
        return other

    places = [.197 + .0150 * n for n in range(14)]
    mesh.extend(turned(tooth, math.pi).repeated([Vector((x, 0, .0562)) for x in places if not .235 < x < .285]))
    for side in (-1, 1):
        mesh.extend(turned(tooth, -side * math.pi / 2).repeated([Vector((x, side * .0303, BORE)) for x in places]))
    # Barrel, gas block with the front sight, muzzle device.
    bar([(.42, .0100), (.436, .0100), (.437, .0088), (.545, .0082)], "metal", 14, name="barrel", caps=(False, False))
    plate(mesh, [(.434, .074), (.464, .074), (.464, .100), (.456, .112), (.440, .112), (.434, .100)], .0110, "metal", .003, "part")
    plate(mesh, [(.440, .110), (.458, .110), (.452, .134), (.446, .134)], .0035, "metal", .001, "part")
    for side in (-1, 1):
        plate(mesh, [(.440, .110), (.460, .110), (.456, .138), (.446, .138)], .0013, "metal", .0005, "part", side * .0085)
    bar([(.538, .0105), (.541, .0118), (.548, .0118), (.549, .0105), (.553, .0105), (.554, .0122), (.592, .0122), (.595, .0105), (.588, .0062)],
        "metal", 16, name="muzzle")
    # Front grip.
    mesh.tube([Vector((x, 0, z)) for x, z in ((.262, .056), (.262, .046), (.261, .043), (.258, .020), (.254, -.004), (.251, -.022), (.250, -.030), (.250, -.033))],
              [.0175, .0175, .0145, .0150, .0142, .0160, .0160, .0125], "black", 12, (False, True), .88, name="rifle grip")
    # Sight: a closed tube on a mount, with sunk lenses, two caps and a brightness wheel.
    box(.040, .092, .0135, .1115, .1235, "black", "part")
    box(.050, .082, .0085, .1225, .1330, "black", "part")
    for side in (-1, 1):
        mesh.tube([Vector((.066, side * .013, .1195)), Vector((.066, side * .0185, .1195))], [.0045, .0040], "metal", 8, (False, True), name="part")
    bar([(.034, .0160), (.029, .0188), (.030, .0202), (.046, .0202), (.048, .0182), (.084, .0182), (.086, .0202), (.102, .0202), (.103, .0188), (.098, .0160)],
        "black", 16, .1500, "sight")
    mesh.tube([Vector((.066, 0, .166)), Vector((.066, 0, .1735)), Vector((.066, 0, .1745))], [.0085, .0085, .0070], "black", 12, (False, True), name="part")
    mesh.tube([Vector((.066, -.016, .150)), Vector((.066, -.0255, .150)), Vector((.066, -.0265, .150))], [.0085, .0085, .0070], "black", 12, (False, True), name="part")
    # Charging handle.
    plate(mesh, [(-.062, .0975), (-.040, .0975), (-.040, .1045), (-.058, .1045)], .0190, "metal", .002, "part")
    return mesh


# The texture. Colours are sRGB, heights are metres: a height is not geometry, it is turned
# into painted light and shadow.

BASE = {
    "cloth": (.36, .37, .29), "gear": (.50, .48, .36), "helmet": (.47, .48, .40), "pad": (.48, .43, .34),
    "glove": (.44, .41, .32), "boot": (.45, .40, .31), "sole": (.25, .23, .20), "mask": (.25, .255, .26),
    "glass": (.07, .075, .085), "black": (.215, .217, .222), "metal": (.265, .268, .275), "rubber": (.16, .16, .162),
}
CAMO = {"base": (.36, .37, .295), "dark": (.255, .265, .215), "brown": (.33, .30, .235), "light": (.445, .44, .345), "black": (.19, .195, .165)}
SHIRT = (.30, .31, .255)
VELCRO = (.40, .41, .30)


def noise(p, seed):
    """Smooth value noise in 0..1 at points p (n, 3), the same on every computer."""
    cell = np.floor(p).astype(np.int64)
    f = p - cell
    f = f * f * (3 - 2 * f)

    def corner(dx, dy, dz):
        h = ((cell[:, 0] + dx) * 374761393 + (cell[:, 1] + dy) * 668265263 + (cell[:, 2] + dz) * 1440662683 + seed * 974634777) & 0xFFFFFFFF
        h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
        return ((h ^ (h >> 16)) & 0xFFFFFF) / 0xFFFFFF

    result = 0.0
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                weight = ((f[:, 0] if dx else 1 - f[:, 0]) * (f[:, 1] if dy else 1 - f[:, 1]) * (f[:, 2] if dz else 1 - f[:, 2]))
                result = result + weight * corner(dx, dy, dz)
    return result


def layered(p, seed, octaves=3):
    total, weight = 0.0, 0.0
    for n in range(octaves):
        total = total + noise(p * 2.0**n, seed + n) * .5**n
        weight += .5**n
    return total / weight


class Place:
    """The texels of one island. Painters change `colour` and `height`."""

    def __init__(self, island, points, normals, local, edge, texel):
        self.kind, self.half = island["kind"], island["half"]
        self.p, self.n, self.edge, self.texel = points, normals, edge, texel
        self.a, self.b = local[:, 0], local[:, 1]
        self.ahead, self.side = points[:, 0] / SCALE, points[:, 1] / SCALE
        self.row = GROUND_ROW - points[:, 2] / SCALE
        self.colour = np.tile(np.array(BASE.get(self.kind, (.5, .5, .5)), np.float64), (len(points), 1))
        self.height = np.zeros(len(points))

    def line(self, distance, width):
        """1 within `width` metres round distance 0, with soft edges."""
        return np.clip((width / 2 - np.abs(distance)) / self.texel + .5, 0, 1)

    def inside(self, distance):
        """1 where `distance` is positive, with a soft edge."""
        return np.clip(distance / self.texel + .5, 0, 1)

    def box(self, a0, a1, b0, b1, x=None, y=None):
        x, y = self.a if x is None else x, self.b if y is None else y
        return self.inside(np.minimum(np.minimum(x - a0, a1 - x), np.minimum(y - b0, b1 - y)))

    def paint(self, mask, colour):
        self.colour += mask[:, None] * (np.array(colour) - self.colour)

    def shade(self, mask, factor):
        self.colour *= (1 + mask * (factor - 1))[:, None]

    def lift(self, mask, height):
        self.height += mask * height

    def seam(self, distance, along, double=False):
        """A sewn seam: a groove, and stitches beside it."""
        self.shade(self.line(distance, .0016), .62)
        self.lift(self.line(distance, .003), -.0005)
        for offset in ((-.0042, .0042) if double else (.0042,)):
            dash = self.line(distance - offset, .0014) * (np.mod(along, .0056) < .0036)
            self.shade(dash, 1.28)

    def from_edge(self):
        """Distance to the edge of the top of a slab; negative on its walls."""
        return np.minimum(self.half[0] - np.abs(self.a), self.half[1] - np.abs(self.b))


def grain(c, amount=.035, size=.0016):
    c.shade(np.ones(len(c.p)), 1 + amount * 2 * (noise(c.p / size, 5) - .5))


def cloud(c, amount=.10, size=.09):
    c.shade(np.ones(len(c.p)), 1 + amount * 2 * (layered(c.p / size, 31) - .5))


def camouflage(c):
    """Blots that lie across the body, of the four colours of CAMO."""
    q = c.p / np.array([.060, .060, .030])
    warp = np.stack([layered(q * 1.7, 60 + k, 2) - .5 for k in range(3)], 1)
    q = q + warp * 1.3
    c.paint(np.ones(len(c.p)), CAMO["base"])
    for name, seed, zoom, limit in (("brown", 11, .8, .575), ("dark", 21, .95, .55), ("light", 41, 1.35, .635), ("black", 51, 1.5, .655)):
        value = layered(q * zoom + seed, seed, 3)
        c.paint(np.clip((value - limit) / .012 + .5, 0, 1), CAMO[name])


def folds(c, size=1.0, tight=1.0):
    """Creases of cloth: long across the limb, short along it."""
    q = c.p / np.array([.075, .075, .026 / tight])
    warp = layered(c.p / .06, 81, 2) - .5
    q = q + np.stack([warp * 1.2, -warp, warp * 2.6], 1)
    value = 1 - np.abs(2 * layered(q, 91, 2) - 1)
    c.lift(np.ones(len(c.p)), .0052 * size * value**2)


def bump(value, middle, wide):
    return np.exp(-((value - middle) / wide) ** 2)


def paint_torso(c):
    camouflage(c)
    trunk = c.inside((372 - c.row) * SCALE)
    c.paint(trunk, SHIRT)
    folds(c, .8)
    front = c.ahead > 5
    # The fly, the hand pockets, the seat seam and the hip pockets.
    fly = front & (c.row > 380) & (c.row < 442)
    c.seam(np.where(fly, c.side * SCALE - .001, 1), c.row * SCALE)
    c.seam(np.where(fly, (c.side - 11) * SCALE, 1), c.row * SCALE)
    hand = np.where(front & (c.row > 380) & (c.row < 425), (np.abs(c.side) - 68 + (425 - c.row) * .42) * SCALE, 1)
    c.seam(hand, c.row * SCALE, True)
    back = ~front & (c.row > 378)
    c.seam(np.where(back, c.side * SCALE, 1), c.row * SCALE, True)
    pocket = np.maximum(np.abs(np.abs(c.side) - 38) - 20, np.abs(c.row - 400 - np.abs(np.abs(c.side) - 38) * -.12) - 9) * SCALE
    c.seam(np.where(back, pocket, 1), (c.side + c.row) * SCALE)
    c.lift(back * c.inside(-pocket), .0015)
    # The zip of the shirt.
    zipped = front & (c.row < 215)
    c.shade(zipped * c.line(c.side * SCALE, .006), .7)
    c.shade(zipped * c.line(c.side * SCALE, .002) * (np.mod(c.row * SCALE, .004) < .002), 1.8)


def paint_neck(c):
    c.paint(np.ones(len(c.p)), SHIRT)
    folds(c, .7, 1.6)
    c.shade(c.inside((165 - c.row) * SCALE), .72)
    c.seam((c.row - 166.5) * SCALE, c.a)
    zipped = c.ahead > 20
    c.shade(zipped * c.line(c.side * SCALE, .006), .65)


def paint_arm(c):
    camouflage(c)
    along = c.row
    folds(c, .75 + .9 * bump(along, 292, 22) + .5 * bump(along, 360, 14), 1.1)
    # The elbow patch, the seams of the sleeve and the cuff.
    elbow = np.sqrt(((c.ahead + 12) / 22) ** 2 + ((c.row - 296 + .2 * c.side) / 36) ** 2 * 1.0)
    patch = (c.ahead < 2) * c.inside((1 - elbow) * .06)
    c.paint(patch * .8, SHIRT)
    c.seam(np.where(c.ahead < 2, (1 - elbow) * .06, 1), c.row * SCALE)
    c.seam((c.row - 364 - .45 * (c.side - 146)) * SCALE, c.a, True)
    around = c.a / c.a.max()
    c.seam((around - .75) * c.a.max(), c.b)


def paint_leg(c):
    camouflage(c)
    folds(c, .7 + .9 * bump(c.row, 566, 26) + 1.1 * bump(c.row, 668, 22) + .5 * bump(c.row, 455, 18))
    # The plain panel of the knee, side seams, the front pocket and the hem.
    front = c.ahead > np.interp(c.row, [440, 520, 600, 690], [8, 6, -8, -8])
    knee = front * c.inside(np.minimum(c.row - 500, 592 - c.row) * SCALE)
    c.paint(knee * .75, (.225, .235, .185))
    c.seam(np.where(front, (c.row - 500) * SCALE, 1), c.a)
    c.seam(np.where(front, (c.row - 592) * SCALE, 1), c.a)
    around = c.a / c.a.max()
    c.seam((around - .375) * c.a.max(), c.b, True)
    c.seam((around - .875) * c.a.max(), c.b)
    c.seam((c.row - 677) * SCALE, c.a)
    # Dust above the boots.
    c.paint(np.clip((c.row - 600) / 90, 0, 1) * .30 * layered(c.p / .05, 77), (.42, .37, .28))


def sewn(c, inset=.004):
    c.seam(-(c.from_edge() - inset), c.a + c.b)


def paint_pocket(c):
    camouflage(c)
    folds(c, .35)
    sewn(c)
    c.seam(c.a, c.b)
    c.lift(c.line(c.a, .012), .001)


def paint_flap(c):
    camouflage(c)
    sewn(c)
    c.shade(c.inside(-c.from_edge()), .85)


def paint_sleeve_pocket(c):
    camouflage(c)
    folds(c, .3)
    sewn(c)
    patch = c.box(-.030, .030, -.046, .012)
    velcro(c, patch)
    c.seam(np.maximum(np.abs(c.a) - .030, np.abs(c.b + .017) - .029), c.a + c.b)


def velcro(c, mask):
    c.paint(mask, VELCRO)
    c.shade(mask, .90 + .22 * noise(c.p / .0022, 7))
    c.lift(mask, .0008)


def webbing(c, mask, period=.034, wide=.024, start=0.0):
    """Rows of webbing sewn down every 38 mm."""
    row = np.mod(c.b - start, period) - period / 2
    band = c.line(row, wide) * mask
    c.lift(band, .0022)
    c.shade(band, 1.07)
    c.shade(band * c.line(row, wide - .004) * (np.mod(c.b, .0021) < .0008), .93)
    c.shade(mask * (1 - c.line(row, wide)), .80)
    tack = np.mod(c.a + .019, .038) - .019
    c.lift(band * c.line(tack, .005), -.0016)
    c.shade(band * c.line(tack, .0032) * (np.mod(c.b, .0024) < .0014), 1.18)
    c.shade(band * c.line(np.abs(tack) - .0028, .0012), .72)


def cordura(c):
    cloud(c)
    grain(c, .05)


def paint_carrier_front(c):
    cordura(c)
    webbing(c, c.inside(-c.b - .018))
    velcro(c, c.box(-.088, .088, .064, .136))
    patch = c.box(-.036, .036, .078, .120)  # a blank patch
    c.paint(patch, (.44, .43, .30))
    c.lift(patch, .0018)
    c.seam(np.maximum(np.abs(c.a) - .034, np.abs(c.b - .099) - .019), c.a + c.b)
    webbing(c, c.inside(c.b - .026) * c.inside(.062 - c.b), start=.027)
    sewn(c, .006)


def paint_carrier_back(c):
    cordura(c)
    webbing(c, c.inside(c.half[0] - .006 - np.abs(c.a)) * c.inside(.052 - c.b) * c.inside(c.b + c.half[1] - .010), start=.018)
    velcro(c, c.box(-.095, .095, .056, .120))
    c.seam(np.maximum(np.abs(c.a) - .095, np.abs(c.b - .088) - .032), c.a + c.b)
    sewn(c, .006)
    c.seam(np.where(c.from_edge() < 0, c.from_edge() + .024, 1), c.a + c.b)


def paint_cummerbund(c):
    cordura(c)
    webbing(c, np.ones(len(c.p)), start=(332 - 279) * SCALE * .08)


def paint_magazine_pouch(c):
    cordura(c)
    webbing(c, c.inside(-c.b + .020) * c.inside(c.b + c.half[1] - .008), start=-.012)
    c.lift(c.line(c.b - .044, .018), .0018)
    c.seam(c.b - .032, c.a)
    # The elastic band and its pull tab.
    tab = c.box(-.009, .009, .018, .075)
    c.lift(tab, .0022)
    c.shade(tab, .80)
    sewn(c)


def paint_pouch(c):
    cordura(c)
    webbing(c, c.inside(-c.b - .006) * c.inside(c.half[0] - .004 - np.abs(c.a)), start=-.003)
    sewn(c)
    c.shade(c.inside(-c.from_edge() - .006) * c.line(-c.from_edge() - .012, .007), .72)  # the zip or binding


def paint_lid(c):
    cordura(c)
    sewn(c)
    tab = c.box(-.011, .011, -c.half[1] - .02, c.half[1] * .2)
    c.lift(tab, .002)
    c.shade(tab, .88)
    snap = np.hypot(c.a, c.b + c.half[1] * .35)
    c.paint(c.inside(.0062 - snap), (.20, .20, .19))
    c.shade(c.line(snap - .0045, .0014), 1.7)


def paint_strap(c):
    grain(c, .05)
    cloud(c, .06)
    c.shade((np.mod(c.a, .0042) < .0014) * 1.0, .90)
    c.shade((np.mod(c.b, .0026) < .0010) * 1.0, .94)


def paint_shoulder_strap(c):
    paint_strap(c)
    webbing(c, np.ones(len(c.p)), .036, .026)


def paint_belt(c):
    paint_strap(c)
    middle = (c.row - 366) * SCALE
    c.lift(c.line(middle, .030), .0020)
    c.shade(c.line(middle, .030), .90)
    for side in (-1, 1):
        c.seam(middle - side * .0135, c.a)
        c.seam(middle - side * .031, c.a)
    tack = np.mod(c.a, .046) - .023
    c.shade(c.line(middle, .030) * c.line(tack, .003), .65)


def paint_holster(c):
    cloud(c, .08)
    worn(c)
    rim = c.from_edge()
    c.shade(c.line(rim - .007, .0016), .6)
    for a, b in ((-.7, .7), (.7, .7), (-.7, -.75), (.7, -.75)):
        screw = np.hypot(c.a - a * c.half[0], c.b - b * c.half[1])
        c.paint(c.inside(.0042 - screw), (.15, .15, .15))
        c.shade(c.line(screw - .0036, .001), 1.8)


def worn(c, width=.0022, amount=.45):
    """Edges rubbed lighter."""
    if c.half:
        distance = np.abs(c.from_edge())
    else:
        distance = c.edge
    rub = np.clip(1 - distance / width, 0, 1) * (.35 + .65 * noise(c.p / .012, 13))
    c.shade(np.ones(len(c.p)), 1 + amount * rub)


def paint_helmet(c):
    cloud(c, .07)
    grain(c, .05, .0022)
    rim = (c.row - np.interp(np.abs(np.arctan2(c.side, c.ahead - HELMET_AXIS)), [0, .9, 1.35, 1.9, 2.35, math.pi],
                             [119, 118, 114.5, 116, 134, 139])) * SCALE
    c.paint(c.inside(rim + .009), (.15, .15, .14))  # the rubber edge
    c.shade(c.line(rim + .010, .002), .6)
    outer = c.row < 112
    # Velcro on the top and at the sides, with a sewn look.
    strip = np.maximum(np.abs(c.side) - 9, np.abs(c.ahead + 6) - 30)
    side = np.maximum(np.abs(c.ahead - 2) - 15, np.abs(np.abs(c.side) - 25) - 6) + (c.row > 98) * 50
    rear = np.maximum(np.abs(c.side) - 17, np.abs(c.row - 96) - 5) + (c.ahead > -10) * 50
    for shape in (strip, side, rear):
        mask = c.inside(-shape * SCALE) * outer
        velcro(c, mask)
        c.shade(outer * c.line(shape * SCALE, .0016), .55)
    for side_, ahead_, row_ in ((37, 30, 108), (37, -14, 110), (20, -26, 112), (14, 55, 109)):
        screw = np.sqrt((np.abs(c.side) - side_) ** 2 + (c.ahead - ahead_) ** 2 + (c.row - row_) ** 2) * SCALE
        near = c.inside(.0085 - screw)
        c.paint(near, (.17, .17, .16))
        c.shade(c.line(screw - .0085, .0016), 1.5)
    vent = np.hypot((c.ahead - 14) / 4, (c.row - 90) / 3) * 3 * SCALE
    c.paint((np.abs(c.side) > 10) * c.inside(.008 - vent), (.09, .09, .09))


def paint_ear_cup(c):
    cloud(c, .06)
    grain(c, .04)
    cushion = c.inside((32.5 - c.side) * SCALE)
    c.paint(cushion, (.13, .13, .13))
    c.shade(c.line((c.side - 34) * SCALE, .0024), .55)
    worn(c)


def paint_ear_cap(c):
    cloud(c, .06)
    c.shade(c.line(np.hypot(c.a, c.b) - .022, .002), .6)


def paint_head(c):
    grain(c, .06, .0018)
    folds(c, .28, 1.4)
    c.shade((np.mod(c.a, .0034) < .0011) * 1.0, .92)
    front = c.ahead > 30
    c.seam(np.where(front, (c.row - 150 - .010 * c.side**2) * SCALE, 1), c.a)
    c.lift(front * bump(c.side, 0, 7) * bump(c.row, 146, 7), .005)
    # Breathing holes.
    hole = np.hypot(np.mod(c.side, 3.2) - 1.6, np.mod(c.row, 3.2) - 1.6) * SCALE
    c.shade(front * (np.abs(c.side) < 8) * (np.abs(c.row - 160) < 4.8) * c.inside(.0018 - hole), .45)


def paint_goggles(c):
    worn(c, .003, .5)
    grain(c, .03)
    c.shade(c.line(c.from_edge() - .004, .0018), .55)
    c.shade(c.inside(np.abs(c.a) - c.half[0] * .93) * (np.mod(c.b, .006) < .003), .6)


def paint_lens(c):
    """Dark glass with the sky in its upper part, as the engine has no reflections."""
    high = np.clip((c.b + c.half[1]) / (2 * c.half[1]), 0, 1)
    c.paint(high**1.6 * .55, (.30, .36, .42))
    streak = c.a + c.b * .9
    for middle, wide, amount in ((-.050, .022, .30), (-.024, .006, .22), (.052, .014, .16)):
        c.paint(c.line(streak - middle, wide) * amount * (.4 + .6 * high), (.62, .70, .76))
    c.paint(np.clip(1 - c.from_edge() / .003, 0, 1) * .8, (.05, .05, .055))


def paint_nvg(c):
    worn(c, .003, .3)
    grain(c, .05)
    ridge = (np.mod(c.a, .0052) < .0026) * 1.0
    band = c.line(c.b - c.b.max() * .22, .016) + c.line(c.b - c.b.max() * .80, .014)
    c.lift(band * ridge, .0012)
    c.shade(band * (1 - ridge), .65)


def paint_nvg_cap(c):
    far = np.hypot(c.a, c.b)
    c.paint(np.ones(len(c.p)), (.05, .07, .09))
    c.paint(c.inside(.0105 - far) * .7, (.16, .22, .30))
    glint = np.hypot(c.a - .003, c.b - .004)
    c.paint(c.inside(.0032 - glint) * .7, (.62, .74, .80))
    c.paint(c.inside(far - .0118), (.13, .13, .135))


def paint_sight_cap(c):
    far = np.hypot(c.a, c.b)
    c.paint(np.ones(len(c.p)), (.06, .075, .085))
    c.paint(np.clip(1 - far / .015, 0, 1), (.20, .29, .30))
    c.paint(c.line(c.a + c.b * .8 - .004, .0035) * .5, (.60, .72, .72))
    c.paint(c.inside(far - .0142), (.11, .11, .115))


def paint_palm(c):
    cloud(c, .10, .05)
    grain(c, .06)
    folds(c, .25, 2)
    round_ = c.a / c.a.max()
    inner = c.inside((np.abs(round_ - .75) - .21) * -c.a.max()) * c.inside(c.b - .030)
    c.paint(inner * .7, (.27, .245, .19))
    c.seam((np.abs(round_ - .75) - .21) * c.a.max(), c.b)
    c.seam(c.b - .008, c.a)
    cuff = c.box(c.a.max() * .05, c.a.max() * .45, .006, .032)
    c.lift(cuff, .002)
    c.shade(cuff, .72)


def paint_finger(c):
    cloud(c, .10, .04)
    grain(c, .06)
    c.shade(c.line(c.a - c.a.max() * .5, .0014), .7)
    for t in (.30, .62):
        c.lift(c.line(c.b - c.b.max() * t, .003), -.0012)
        c.shade(c.line(c.b - c.b.max() * t, .0024), .75)
    c.shade(c.inside(c.b - c.b.max() * .80), .82)


def paint_knuckles(c):
    worn(c, .003, .5)
    c.shade(c.line(np.mod(c.a + .0125, .025) - .0125, .002), .6)


def paint_knee_pad(c):
    cloud(c, .12, .05)
    grain(c, .04)
    c.shade(c.line(c.from_edge() - .010, .0022), .62)
    c.lift(c.inside(c.from_edge() - .010), .0015)
    c.paint(c.inside(-c.from_edge() - .004), (.17, .165, .14))
    scuffs(c)


def paint_knee_cap(c):
    cloud(c, .12, .05)
    for b in (.018, .008, -.002):
        groove = c.line(c.b - b + 6 * c.a**2, .0034) * c.inside(c.half[0] * .62 - np.abs(c.a))
        c.shade(groove, .50)
        c.lift(groove, -.0015)
    c.shade(c.line(c.from_edge() - .005, .0018), .7)
    worn(c, .003, .3)
    scuffs(c)


def scuffs(c):
    q = c.p / np.array([.014, .014, .0035])
    c.shade(np.clip((layered(q, 17) - .62) * 8, 0, 1), 1.16)


def paint_boot(c):
    cloud(c, .14, .04)
    grain(c, .07, .002)
    x, y = c.ahead - BOOT_AHEAD, c.side - BOOT_SIDE
    ahead = x * math.cos(BOOT_YAW) + y * math.sin(BOOT_YAW)
    side = -x * math.sin(BOOT_YAW) + y * math.cos(BOOT_YAW) + 3 * np.clip(ahead / 74, 0, 1) ** 2
    # Toe cap, heel counter, side panels, the strip over the sole.
    toe = (ahead - 52 + .02 * side**2) * SCALE
    c.seam(-toe, side * SCALE, True)
    c.shade(c.inside(toe), .88)
    heel = (-ahead - 12 - (c.row - 690) * .35) * SCALE
    c.seam(-heel, c.row * SCALE, True)
    c.shade(c.inside(heel), .90)
    c.seam((np.abs(side) - 13.5) * SCALE + (ahead > 46) + (ahead < 8), ahead * SCALE, True)
    c.paint(c.inside((c.row - 706.5) * SCALE), (.27, .235, .185))
    # Tongue and laces.
    tongue = c.inside(np.minimum(np.minimum(ahead - 12, 46 - ahead), 10 - np.abs(side)) * SCALE)
    c.shade(tongue, .74)
    zig = np.mod(ahead + np.abs(side) * .35, 6.2) - 3.1
    lace = tongue * c.line(zig * SCALE, .0052)
    c.lift(lace, .0025)
    c.paint(lace, (.36, .32, .24))
    eyelet = np.hypot(zig, np.abs(side) - 11.3) * SCALE
    c.paint((ahead > 12) * (ahead < 47) * c.inside(.0038 - eyelet), (.12, .11, .10))
    c.paint(np.clip((c.row - 695) / 24, 0, 1) * .35 * layered(c.p / .03, 99), (.50, .44, .34))


def paint_sole(c):
    grain(c, .08)
    c.shade((np.mod(c.a, .017) < .0075) * c.inside((c.row - 714) * SCALE), .5)
    c.shade(c.line((c.row - 713) * SCALE, .002), .6)


def paint_sole_cap(c):
    c.shade((np.mod(c.a + .3 * np.abs(c.b), .018) < .007) * 1.0, .5)


def paint_magazine(c):
    worn(c)
    grain(c, .06)
    for a in (-.012, 0, .012):
        c.shade(c.line(c.a - a, .0022), .62)
        c.shade(c.line(c.a - a - .0022, .0012), 1.35)


def paint_black(c):
    worn(c)
    grain(c, .06)
    cloud(c, .08, .05)


def paint_grip(c):
    worn(c)
    c.shade(((np.mod(c.a + c.b, .005) < .0022) | (np.mod(c.a - c.b, .005) < .0022)) * 1.0, .70)


# The rifle's painters use its own metres.

def paint_upper(c):
    paint_black(c)
    x, z = c.p[:, 0], c.p[:, 2]
    c.shade(c.line(z - .0695, .0014), .55)
    c.shade(c.box(-.012, .052, .098, .1005, x, z), .6)
    c.shade(c.line(x - .148, .0012), .6)


def paint_lower(c):
    paint_black(c)
    x, z = c.p[:, 0], c.p[:, 2]
    well = c.box(.084, .137, .017, .056, x, z)
    c.shade(c.line(np.maximum(np.abs(x - .1105) - .024, np.abs(z - .0365) - .018), .0016), .55)
    c.shade(well, 1.07)
    c.shade(c.line(z - .0640, .0012), .6)
    for n in range(5):  # lines for the grip of the hand on the well
        c.shade(c.line(x - .090 - n * .010, .0016) * c.inside(.033 - z) * c.inside(z - .021), .6)


def paint_port(c):
    worn(c)
    x, z = c.p[:, 0], c.p[:, 2]
    c.paint(c.box(.063, .119, .0785, .0945, x, z), (.33, .335, .34))
    c.shade(c.line(z - .0865, .0012) * c.inside(x - .066), .6)
    c.shade(c.line(x - .108, .0014), .5)


def paint_hand_guard(c):
    paint_black(c)
    turn_ = np.mod(np.arctan2(c.p[:, 2] - BORE, c.p[:, 1]) / (math.pi / 2) - .5, 1) - .5  # 0 between the rails
    x = np.mod(c.p[:, 0] - .200, .026) - .013
    slot = np.hypot(np.maximum(np.abs(x) - .0055, 0), turn_ * .037) - .0042
    ok = (c.p[:, 0] > .200) & (c.p[:, 0] < .395)
    c.paint(ok * c.inside(-slot), (.045, .045, .048))
    c.shade(ok * c.line(slot - .0008, .0014), 1.5)


def paint_barrel(c):
    worn(c, .002, .3)
    grain(c, .05)


def paint_muzzle(c):
    worn(c, .002, .5)
    turn_ = np.mod(np.arctan2(c.p[:, 2] - BORE, c.p[:, 1]) / (math.pi / 3), 1) - .5
    slot = np.maximum(np.abs(c.p[:, 0] - .573) - .0125, np.abs(turn_) * .0125 - .0021)
    c.paint(c.inside(-slot), (.04, .04, .042))


def paint_bore(c):
    c.paint(np.ones(len(c.p)), (.03, .03, .03))


def paint_stock(c):
    paint_black(c)
    x, z = c.p[:, 0], c.p[:, 2]
    c.shade(c.line(np.maximum(np.abs(x + .190) - .072, np.abs(z - .084) - .015), .0020), .5)
    hollow = np.maximum(np.maximum(x + .160, -.266 - x), np.maximum(z - .056, -.045 - .87 * (x + .207) - z + .045))
    c.shade(c.inside(-hollow), .62)
    c.shade(c.line(hollow, .0018), 1.35)
    for n in range(4):
        c.shade(c.box(-.150 - n * .012, -.144 - n * .012, .078, .090, x, z), .5)


def paint_butt(c):
    c.shade((np.mod(c.p[:, 2], .007) < .003) * 1.0, .6)


def paint_rifle_magazine(c):
    worn(c)
    grain(c, .06)
    cloud(c, .08, .05)
    t = c.b / c.b.max()
    c.shade(c.line(np.mod(c.b, .016) - .008, .0020) * (t > .30) * (t < .88), .62)
    c.shade(c.line(np.mod(c.b, .016) - .0102, .0012) * (t > .30) * (t < .88), 1.4)


PAINTERS = {
    "torso": paint_torso, "neck": paint_neck, "arm": paint_arm, "leg": paint_leg, "pocket": paint_pocket, "flap": paint_flap,
    "sleeve pocket": paint_sleeve_pocket, "carrier front": paint_carrier_front, "carrier back": paint_carrier_back,
    "cummerbund": paint_cummerbund, "magazine pouch": paint_magazine_pouch, "pouch": paint_pouch, "lid": paint_lid,
    "strap": paint_strap, "thin strap": paint_strap, "shoulder strap": paint_shoulder_strap, "belt": paint_belt,
    "holster": paint_holster, "helmet": paint_helmet, "helmet cap": paint_helmet, "ear cup": paint_ear_cup, "ear cup cap": paint_ear_cap,
    "head": paint_head, "goggles": paint_goggles, "lens": paint_lens, "nvg": paint_nvg, "nvg cap": paint_nvg_cap,
    "palm": paint_palm, "finger": paint_finger, "knuckles": paint_knuckles, "knee pad": paint_knee_pad, "knee cap": paint_knee_cap,
    "boot": paint_boot, "sole": paint_sole, "sole cap": paint_sole_cap, "magazine": paint_magazine, "grip": paint_grip,
    "upper": paint_upper, "lower": paint_lower, "port": paint_port, "hand guard": paint_hand_guard, "barrel": paint_barrel,
    "muzzle": paint_muzzle, "muzzle cap": paint_bore, "stock": paint_stock, "butt": paint_butt, "butt edge": paint_butt,
    "rifle magazine": paint_rifle_magazine, "rifle grip": paint_grip, "sight cap": paint_sight_cap, "gear": paint_strap,
    "gear cap": paint_strap,
}


def pack(islands):
    """Gives every island its scale and corner in the texture (texels). A skyline packer: the
    largest scale at which all islands fit is found by halving."""
    def attempt(scale):
        sky, places = [(0, 0, TEXTURE)], {}  # (x, y, width) from left to right
        order = sorted(islands, key=lambda i: -max(i["size"]) * i["density"])
        for island in order:
            w, h = (math.ceil(s * island["density"] * scale) + 2 * GAP + 1 for s in island["size"])
            best = None
            for turned, (wide, tall) in enumerate(((w, h), (h, w))):
                for n, (x, _, _) in enumerate(sky):
                    if x + wide > TEXTURE:
                        break
                    y, reach = 0, n
                    while reach < len(sky) and sky[reach][0] < x + wide:
                        y = max(y, sky[reach][1])
                        reach += 1
                    if y + tall <= TEXTURE and (best is None or (y + tall, x) < best[0]):
                        best = ((y + tall, x), x, y, wide, tall, turned)
            if best is None:
                return None
            _, x, y, wide, tall, turned = best
            places[id(island)] = (x + GAP, y + GAP, turned)
            fresh = []
            for a, b, c in sky:
                if a < x:
                    fresh.append((a, b, min(c, x - a)))
                if a + c > x + wide:
                    start = max(a, x + wide)
                    fresh.append((start, b, a + c - start))
            fresh.append((x, y + tall, wide))
            sky = sorted(fresh)
        return places

    low, high = 50.0, 20000.0
    for _ in range(16):
        middle = math.sqrt(low * high)
        if attempt(middle):
            low = middle
        else:
            high = middle
    places = attempt(low)
    for island in islands:
        island["x"], island["y"], island["turned"] = places[id(island)]
    return low


def raster(faces, islands, scale):
    """The island, position, normal and own coordinates of every texel that a face covers."""
    owner = np.full((TEXTURE, TEXTURE), -1, np.int32)
    points = np.zeros((TEXTURE, TEXTURE, 3))
    normals = np.zeros((TEXTURE, TEXTURE, 3))
    local = np.zeros((TEXTURE, TEXTURE, 2))
    for face, coordinates, island, copy in faces:
        if copy:
            continue
        number = islands[id(island)]
        normal = np.array(area_normal(face).normalized())
        texels = [texel(island, scale, c) for c in coordinates]
        for i, j, k in corners(coordinates):
            uv = np.array([texels[i], texels[j], texels[k]])
            low = np.maximum(np.floor(uv.min(0)).astype(int) - 1, 0)
            high = np.minimum(np.ceil(uv.max(0)).astype(int) + 1, TEXTURE - 1)
            x, y = np.meshgrid(np.arange(low[0], high[0] + 1) + .5, np.arange(low[1], high[1] + 1) + .5)
            (ax, ay), (bx, by), (cx, cy) = uv
            area = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay)
            if abs(area) < 1e-9:
                continue
            v = ((x - ax) * (cy - ay) - (cx - ax) * (y - ay)) / area
            w = ((bx - ax) * (y - ay) - (x - ax) * (by - ay)) / area
            weights = np.stack([1 - v - w, v, w], -1)
            # Half a texel of slack, so that the texels on the edge are painted as well.
            slack = .75 * np.array([math.dist(uv[1], uv[2]), math.dist(uv[0], uv[2]), math.dist(uv[0], uv[1])]) / abs(area)
            free = owner[low[1]:high[1] + 1, low[0]:high[0] + 1] < 0
            hit = (weights >= 0).all(-1) | (free & (weights >= -slack).all(-1))
            rows, columns = np.nonzero(hit)
            weights = weights[hit]
            rows, columns = rows + low[1], columns + low[0]
            owner[rows, columns] = number
            points[rows, columns] = weights @ np.array([face[i], face[j], face[k]])
            local[rows, columns] = weights @ np.array([coordinates[i], coordinates[j], coordinates[k]])
            normals[rows, columns] = normal
    return owner, points, normals, local


def corners(coordinates):
    """Triangles of a face: a fan, or for the flat outlines of the rifle a real division."""
    if len(coordinates) <= 4:
        return [(0, n, n + 1) for n in range(1, len(coordinates) - 1)]
    from mathutils.geometry import tessellate_polygon
    return tessellate_polygon([[Vector((*c, 0)) for c in coordinates]])


def texel(island, scale, coordinate):
    size = island["density"] * scale
    x, y = ((c - low) * size for c, low in zip(coordinate, island["low"]))
    return (island["x"] + y, island["y"] + x) if island["turned"] else (island["x"] + x, island["y"] + y)


def blurred(image, reach):
    """A box blur, wrapped at the borders of the texture, which are empty."""
    for axis in (0, 1):
        total = np.cumsum(np.concatenate([np.take(image, range(-reach - 1, 0), axis), image,
                                          np.take(image, range(reach), axis)], axis), axis)
        size = image.shape[axis]
        image = (np.take(total, range(2 * reach + 1, size + 2 * reach + 1), axis) - np.take(total, range(size), axis)) / (2 * reach + 1)
    return image


def paint(faces, islands, scale, occlusion, painters):
    """The colour texture, bottom row first, as Blender keeps it."""
    numbers = {id(island): n for n, island in enumerate(islands)}
    owner, points, normals, local = raster(faces, numbers, scale)
    used = owner >= 0
    # Distance to the edge of the island, up to 8 texels.
    edge, shrinking = np.zeros(owner.shape), used.copy()
    for _ in range(8):
        edge += shrinking
        for axis in (0, 1):
            for step in (-1, 1):
                shrinking &= np.roll(owner, step, axis) == owner
        shrinking &= used
    colour = np.zeros((TEXTURE, TEXTURE, 3))
    height = np.zeros((TEXTURE, TEXTURE))
    size = np.ones((TEXTURE, TEXTURE))
    order = np.argsort(owner, axis=None, kind="stable")
    starts = np.searchsorted(owner.ravel()[order], np.arange(len(islands) + 1))
    for n, island in enumerate(islands):
        where = order[starts[n]:starts[n + 1]]
        if not len(where):
            continue
        per_metre = scale * island["density"]
        place = Place(island, points.reshape(-1, 3)[where], normals.reshape(-1, 3)[where], local.reshape(-1, 2)[where],
                      edge.ravel()[where] / per_metre, 1 / per_metre)
        painters.get(island["name"], paint_black if island["kind"] in ("black", "metal", "rubber") else paint_strap)(place)
        colour.reshape(-1, 3)[where] = place.colour
        height.ravel()[where] = place.height
        size.ravel()[where] = per_metre
    # Painted light from above: a slope of the height that looks up is lighter.
    slopes, rises = [], []
    for axis in (1, 0):
        ahead, behind = np.roll(owner, -1, axis) == owner, np.roll(owner, 1, axis) == owner
        whole = ahead & behind & used
        slopes.append(np.where(whole, (np.roll(height, -1, axis) - np.roll(height, 1, axis)) / 2, 0) * size)
        rises.append(np.where(whole, (np.roll(points[..., 2], -1, axis) - np.roll(points[..., 2], 1, axis)) / 2, 0) * size)
    steep = np.maximum(np.hypot(*rises), .35)
    light = -(slopes[0] * rises[0] + slopes[1] * rises[1]) / steep
    colour *= (1 + np.clip(light * .75, -.34, .34))[..., None]
    share = np.maximum(blurred(used * 1.0, 6), 1e-6)
    hollow = np.where(used, height - blurred(np.where(used, height, 0), 6) / share, 0)
    colour *= (1 + np.clip(hollow * 110, -.22, .12))[..., None]
    if occlusion is not None:
        smooth = blurred(np.where(used, occlusion, 0), 2) / np.maximum(blurred(used * 1.0, 2), 1e-6)
        colour *= (.50 + .50 * np.clip(smooth, 0, 1) ** .9)[..., None]
    colour = np.clip(colour, .02, 1)
    # Colours run out over the gaps, so that smaller mips do not mix in the background.
    filled = used.copy()
    for _ in range(3 * GAP):
        total, count = np.zeros_like(colour), np.zeros(owner.shape)
        for axis in (0, 1):
            for step in (-1, 1):
                near = np.roll(filled, step, axis)
                total += np.roll(colour, step, axis) * near[..., None]
                count += near
        fresh = ~filled & (count > 0)
        colour[fresh] = total[fresh] / count[fresh][:, None]
        filled |= fresh
    colour[~filled] = colour[used].mean(0)
    return colour, used.mean()


# Blender side.

def add_object(collection, name, faces, scale, material, sharp=38):
    """Equal positions become one vertex, so that the parts of the clothes are joined."""
    index, points, polygons, places = {}, [], [], []
    for face, coordinates, island, _ in faces:
        polygon, uv = [], []
        for p, c in zip(face, coordinates):
            key = tuple(round(v, 5) for v in p)
            if key not in index:
                index[key] = len(points)
                points.append(p)
            if index[key] not in polygon:
                polygon.append(index[key])
                uv.append(tuple(v / TEXTURE for v in texel(island, scale, c)))
        if len(polygon) >= 3:
            polygons.append(polygon)
            places += uv
    data = bpy.data.meshes.new(name)
    data.from_pydata(points, [], polygons)
    layer = data.uv_layers.new(name="UVMap")
    layer.data.foreach_set("uv", [v for uv in places for v in uv])
    data.materials.append(material)
    for polygon in data.polygons:
        polygon.use_smooth = True
    if data.validate():
        raise RuntimeError(f"{name}: invalid mesh")
    data.set_sharp_from_angle(angle=math.radians(sharp))
    obj = bpy.data.objects.new(name, data)
    collection.objects.link(obj)
    return obj


def bake_occlusion(name, faces, scale, others):
    """How much of the sky each texel sees, by Cycles on the processor. Only the owners of the
    islands are baked; their copies stand by and cast shadows."""
    scene = bpy.context.scene
    image = bpy.data.images.new(name + " occlusion", TEXTURE, TEXTURE, float_buffer=True)
    material = bpy.data.materials.new(name + " bake")
    material.use_nodes = True
    node = material.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = image
    material.node_tree.nodes.active = node
    owners = add_object(scene.collection, name + " owners", [f for f in faces if not f[3]], scale, material)
    copies = [f for f in faces if f[3]]
    if copies:
        others = [*others, add_object(scene.collection, name + " copies", copies, scale, material)]
    scene.render.engine = "CYCLES"
    scene.cycles.device, scene.cycles.samples, scene.cycles.seed = "CPU", 40, 1
    if scene.world is None:
        scene.world = bpy.data.worlds.new("World")
    scene.world.light_settings.distance = .22
    scene.render.bake.margin = 0
    for obj in scene.objects:
        obj.select_set(obj == owners)
    bpy.context.view_layer.objects.active = owners
    bpy.ops.object.bake(type="AO")
    pixels = np.empty(TEXTURE * TEXTURE * 4, np.float32)
    image.pixels.foreach_get(pixels)
    for obj in (owners, *others):
        bpy.data.objects.remove(obj)
    bpy.data.images.remove(image)
    return pixels.reshape(TEXTURE, TEXTURE, 4)[..., 0].astype(np.float64)


def textured(name, colour):
    image = bpy.data.images.new(name, TEXTURE, TEXTURE)
    pixels = np.ones((TEXTURE, TEXTURE, 4), np.float32)
    pixels[..., :3] = colour
    image.pixels.foreach_set(pixels.ravel())
    image.pack()
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    shader = material.node_tree.nodes["Principled BSDF"]
    shader.inputs["Roughness"].default_value = .85
    shader.inputs["Metallic"].default_value = 0.0
    node = material.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = image
    material.node_tree.links.new(node.outputs["Color"], shader.inputs["Base Color"])
    return material


def build(name, mesh, occluded=True, painters=PAINTERS, density=DENSITY):
    """One object with its material and texture. `painters` and `density` go by island names;
    make_raider.py has its own."""
    islands = list({id(f[2]): f[2] for f in mesh.faces}.values())
    for island in islands:
        used = np.array([c for _, uv, owner, copy in mesh.faces if owner is island for c in uv])
        island["low"] = tuple(used.min(0))
        island["size"] = tuple(used.max(0) - used.min(0))
        island["density"] = density.get(island["name"], 1.0)
    scale = pack(islands)
    occlusion = bake_occlusion(name, mesh.faces, scale, ()) if occluded else None
    colour, share = paint(mesh.faces, islands, scale, occlusion, painters)
    obj = add_object(bpy.context.scene.collection, name, mesh.faces, scale, textured(name, colour))
    print(f"{name}: {triangles(obj)} triangles, {len(islands)} islands, {scale:.0f} texels per metre, "
          f"{share:.0%} of the texture used")
    return obj


def triangles(obj):
    return sum(len(p.vertices) - 2 for p in obj.data.polygons)


def export(obj, file):
    for other in bpy.context.scene.objects:
        other.select_set(other == obj)
    bpy.ops.export_scene.gltf(filepath=file, export_format="GLB", use_selection=True, export_yup=True,
                              export_image_format="JPEG", export_image_quality=92, export_animations=False)


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    folder = os.path.dirname(os.path.abspath(__file__))
    for name, mesh in (("Soldier", soldier()), ("Rifle", rifle())):
        export(build(name, mesh, "--no-ao" not in sys.argv), os.path.join(folder, name.lower() + ".glb"))


if __name__ == "__main__":
    main()
