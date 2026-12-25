"""Builds a soldier and a rifle from nothing, each as one mesh.

Stage 1: the rough form, one flat colour for each kind of surface. The texture and the
export to soldier.glb and rifle.glb come with stage 2.

Frames, as the engine has them after the export: +x forward, +y up, +z right. Here, in
Blender's Z-up frame, that is +x forward, +y left, +z up. The soldier's origin is on the
ground between the feet; the rifle's is in the middle of its pistol grip.

The soldier is measured on the reference sheet: `at(side, row, ahead)` takes pixels of the
sheet, `side` from the centre line to the soldier's left, `row` down the picture, `ahead` from
the axis of the side view. SCALE brings the top of the helmet to 1.80 m; the night vision
device stands above it.

The clothes are one closed surface: the arms grow out of holes in the grid of the torso and
the legs out of its lower edge, so a skeleton can bend it without gaps. Shoulders, elbows, hips
and knees have extra rings.
"""

import math

import bpy
from mathutils import Vector

GROUND_ROW, HELMET_ROW = 719, 78
HEIGHT = 1.80
SCALE = HEIGHT / (GROUND_ROW - HELMET_ROW)

COLOURS = {  # linear; the flat colours of stage 1
    "camo": (0.110, 0.118, 0.075),
    "shirt": (0.070, 0.076, 0.056),
    "gear": (0.215, 0.195, 0.105),
    "helmet": (0.190, 0.195, 0.130),
    "pad": (0.200, 0.165, 0.105),
    "glove": (0.150, 0.135, 0.085),
    "boot": (0.170, 0.135, 0.090),
    "sole": (0.070, 0.058, 0.042),
    "mask": (0.055, 0.057, 0.060),
    "glass": (0.012, 0.013, 0.015),
    "black": (0.028, 0.028, 0.030),
    "metal": (0.050, 0.050, 0.054),
}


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
    """Faces as (points, kind of surface)."""

    def __init__(self):
        self.faces = []

    def add(self, faces, kind, outwards):
        """Adds faces, all turned so that most of them look along `outwards(centre)`."""
        faces = [f for f in faces if len({tuple(p) for p in f}) >= 3]
        score = 0.0
        for f in faces:
            centre = sum(f, Vector()) / len(f)
            score += area_normal(f).dot(outwards(centre))
        for f in faces:
            self.faces.append((f if score >= 0 else f[::-1], kind))

    def loft(self, rings, kind, caps=(False, False), closed=True):
        """A skin over rings of equal length."""
        faces, count = [], len(rings[0])
        middles = [sum(r, Vector()) / count for r in rings]
        for a, b in zip(rings, rings[1:]):
            for i in range(count if closed else count - 1):
                k = (i + 1) % count
                faces.append([a[i], a[k], b[k], b[i]])

        def outwards(p):
            return p - min(middles, key=lambda m: (m - p).length)

        self.add(faces, kind, outwards)
        for wanted, ring, inner in ((caps[0], rings[0], middles[1]), (caps[1], rings[-1], middles[-2])):
            if wanted:
                centre = sum(ring, Vector()) / count
                fan = [[ring[i], ring[(i + 1) % count], centre] for i in range(count)]
                self.add(fan, kind, lambda p, d=centre - inner: d)

    def slab(self, place, kind, cells=(2, 2), bevel=(0.1, 0.1, 0.35), corner=0.08):
        """A raised patch: `place(u, v, h)` maps u, v in -1..1 and the height h in 0..1. Its
        edge is bevelled and its corners are cut; it has no underside."""
        across, up = cells

        def point(i, j, inset, h):
            u, v = 2 * i / across - 1, 2 * j / up - 1
            if i in (0, across) and j in (0, up):
                u, v = u * (1 - corner), v * (1 - corner)
            return place(u * (1 - bevel[0] * inset), v * (1 - bevel[1] * inset), h)

        border = ([(i, 0) for i in range(across)] + [(across, j) for j in range(up)]
                  + [(i, up) for i in range(across, 0, -1)] + [(0, j) for j in range(up, 0, -1)])
        faces = []
        loops = [[point(i, j, inset, h) for i, j in border]
                 for inset, h in ((0, 0.0), (0, 1 - bevel[2]), (1, 1.0))]
        for a, b in zip(loops, loops[1:]):
            for i in range(len(border)):
                k = (i + 1) % len(border)
                faces.append([a[i], a[k], b[k], b[i]])
        top = [[point(i, j, 1, 1.0) for i in range(across + 1)] for j in range(up + 1)]
        for j in range(up):
            for i in range(across):
                faces.append([top[j][i], top[j][i + 1], top[j + 1][i + 1], top[j + 1][i]])
        inside = place(0, 0, -0.5)
        self.add(faces, kind, lambda p: p - inside)

    def pouch(self, base, out, size, kind="gear", cells=(2, 2), up=Vector((0, 0, 1)), **shape):
        """A box on the point `base` (the centre of its back), standing out along `out`; `size`
        is width, height and depth in pixels."""
        out = out.normalized()
        across = up.cross(out).normalized()
        upwards = out.cross(across)
        w, h, d = (value * SCALE for value in size)
        self.slab(lambda u, v, t: base + across * (u * w / 2) + upwards * (v * h / 2) + out * (t * d),
                  kind, cells, **shape)

    def tube(self, path, radii, kind, count=8, caps=(True, True), flat=1.0, across=None):
        """A round bar along `path`; `flat` squeezes it along the second axis."""
        rings = []
        for n, (p, r) in enumerate(zip(path, radii)):
            d = (path[min(n + 1, len(path) - 1)] - path[max(n - 1, 0)]).normalized()
            u = across or (Vector((1, 0, 0)) if abs(d.x) < 0.8 else Vector((0, 1, 0)))
            u = (u - d * u.dot(d)).normalized()
            v = d.cross(u)
            rings.append([p + u * (r * math.cos(turn(i, count))) + v * (r * flat * math.sin(turn(i, count)))
                          for i in range(count)])
        self.loft(rings, kind, caps)

    def ribbon(self, path, across, width, thick, kind):
        """A strap: a flat box along `path`, `across` is the direction of its width."""
        rings = []
        for n, p in enumerate(path):
            d = (path[min(n + 1, len(path) - 1)] - path[max(n - 1, 0)]).normalized()
            w = (across - d * across.dot(d)).normalized()
            v = d.cross(w)
            w, v = w * (width * SCALE / 2), v * (thick * SCALE / 2)
            rings.append([p - w - v * 0.4, p - w * 0.8 - v, p + w * 0.8 - v, p + w - v * 0.4,
                          p + w * 0.8 + v, p - w * 0.8 + v])
        self.loft(rings, kind, (True, True))

    def mirrored(self):
        """The same on the soldier's right side."""
        other = Mesh()
        other.faces = [([Vector((p.x, -p.y, p.z)) for p in reversed(f)], kind) for f, kind in self.faces]
        return other

    def extend(self, other):
        self.faces += other.faces

    def triangles(self):
        return sum(len(f) - 2 for f, _ in self.faces)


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


def clothes():
    mesh = Mesh()
    rings = [[torso_point(row[0], turn(i, TORSO_POINTS)) for i in range(TORSO_POINTS)] for row in TORSO]
    for p in rings[-1]:  # the lower edge hangs down to the crotch in the middle
        p.z -= 11 * SCALE * math.exp(-(p.y / (24 * SCALE)) ** 2)
    top, bottom = ARM_ROWS
    first, last = ARM_COLUMNS
    faces = []
    for j, (a, b) in enumerate(zip(rings, rings[1:])):
        for i in range(TORSO_POINTS):
            k = (i + 1) % TORSO_POINTS
            # The holes of both arms.
            if top <= j < bottom and (first <= i < last or first <= TORSO_POINTS - 1 - i < last):
                continue
            faces.append(([a[i], a[k], b[k], b[i]], "shirt" if TORSO[j][0] < 380 else "camo"))
    for kind in ("shirt", "camo"):
        mesh.add([f for f, k in faces if k == kind], kind, lambda p: Vector((p.x, p.y, 0)))

    half = Mesh()
    # The edge of the arm hole, from the middle of its front edge upwards and round.
    middle = (top + bottom) // 2
    hole = ([rings[j][first] for j in range(middle, top, -1)]
            + [rings[top][i] for i in range(first, last)]
            + [rings[j][last] for j in range(top, bottom)]
            + [rings[bottom][i] for i in range(last, first, -1)]
            + [rings[j][first] for j in range(bottom, middle, -1)])
    count = len(hole)
    arm = [hole] + [[c + u * (a * math.cos(turn(i, count))) + v * (b * math.sin(turn(i, count)))
                     for i in range(count)] for c, u, v, a, b in arm_frames()]
    half.loft(arm, "camo")
    # The leg: half of the lower edge of the torso, closed by three points at the crotch.
    edge = rings[-1]
    behind, ahead = edge[TORSO_POINTS // 2], edge[0]
    crotch = [behind.lerp(ahead, t) - Vector((0, 0, drop * SCALE)) for t, drop in ((.25, 4), (.5, 5), (.75, 4))]
    leg = [edge[:TORSO_POINTS // 2 + 1] + crotch]
    for row in LEG[1:]:
        leg.append([leg_point(row[0], math.pi / 2 + turn(i - 6, 16)) for i in range(16)])
    half.loft(leg, "camo")

    # Pockets on the thigh and the sleeve.
    half.slab(lambda u, v, h: leg_point(468 - 31 * v, math.radians(88 - 36 * u), 5.5 * h - 1), "camo", (3, 3))
    half.slab(lambda u, v, h: arm_point(2.4 - 1.3 * v, math.radians(90 - 48 * u), 4.5 * h - 1), "camo", (3, 3))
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
    mesh.loft(rings, "mask", (False, True))
    neck = [(156, 26, 40, -2), (166, 29, 40, 4), (174, 31, 38, 11), (181, 36, 35, 20), (190, 41, 32, 27)]
    mesh.loft([[at(oval(turn(i, 20), f - 16, b + 16, h, 2.1)[1], row, 16 + oval(turn(i, 20), f - 16, b + 16, h, 2.1)[0])
                for i in range(20)] for row, h, f, b in neck], "shirt")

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
    shell = rim + [[helmet_point(a, r) for a in angles] for r in (0.0, .16, .32, .48, .64, .8, .92)]
    mesh.loft(shell, "helmet", (False, True))
    # The nape bag, the mount in front and the night vision device, turned up.
    mesh.pouch(at(0, 117, -28), Vector((-1, 0, 0.1)), (32, 27, 10))
    mesh.pouch(at(0, 100, 53), Vector((1, 0, 0.35)), (20, 24, 9), "black")
    mesh.tube([at(0, 98, 60), at(0, 92, 68), at(0, 84, 70)], [.016, .014, .013], "black", 8, flat=1.4)
    mesh.tube([at(-15, 80, 71), at(15, 80, 71)], [.012, .012], "black", 8)

    half = Mesh()
    axis = (at(15, 60, 65) - at(15, 95, 82)).normalized()
    middle = at(14.5, 75.5, 73)
    stops = ((-.052, .017), (-.050, .0205), (-.028, .0205), (-.022, .017), (.012, .017), (.018, .020), (.046, .020), (.050, .016))
    half.tube([middle + axis * t for t, _ in stops], [r for _, r in stops], "black", 12)
    # Side rail, ear cup with its arm, chin strap.
    half.slab(lambda u, v, h: helmet_point(math.radians(86 - 34 * u), .20 + .10 * v, 4 * h - 1), "black", (4, 1), corner=.05)
    cup = [(26, .86), (34, 1.0), (41, 1.0), (45, .82), (46, .5)]
    half.loft([[at(side, 137 + 18.5 * r * math.sin(turn(i, 14)), 5 + 15.5 * r * math.cos(turn(i, 14)))
                for i in range(14)] for side, r in cup], "helmet", (False, True))
    half.ribbon([at(43, 128, 5), at(45, 116, 6), at(42, 106, 7)], Vector((1, 0, 0)), 8, 4, "black")
    half.ribbon([at(33, 118, 32), at(29, 142, 37), at(24, 160, 40), at(12, 172.5, 44), at(0, 175, 45)],
                Vector((1, 0, 0)), 5, 2.4, "gear")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    # Goggles: the frame and the lens in it.
    mesh.slab(lambda u, v, h: head_point(131.5 - 11.5 * v, math.radians(-74 * u), 6 * h - 1), "black", (10, 2), (.04, .12, .4), .05)
    mesh.slab(lambda u, v, h: head_point(131.5 - 8 * v, math.radians(-62 * u), 4 + 3.2 * h), "glass", (10, 2), (.05, .2, .5), .05)
    # The microphone of the headset, on the left.
    mesh.tube([at(40, 146, 14), at(36, 157, 34), at(24, 162, 53), at(12, 161, 60)], [.0025] * 4, "black", 5)
    mesh.tube([at(14, 161, 59.5), at(5, 160.5, 62)], [.006, .006], "black", 6)
    return mesh


# The armour carrier, the belt and what hangs on them.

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

    mesh.slab(front, "gear", (6, 6), (.07, .05, .3), .1)
    mesh.slab(back, "gear", (6, 6), (.09, .06, .35), .12)
    # The cummerbund.
    band = [(279, 7), (278, 11), (305, 13), (332, 11), (331, 7)]
    mesh.loft([[torso_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "gear")

    for side in (-29.5, 0, 29.5):  # three magazine pouches with their magazines
        mesh.pouch(at(side, 309, 60), Vector((1, 0, 0)), (27.5, 49, 24), cells=(2, 3))
        mesh.pouch(at(side, 276, 66), Vector((1, 0, 0)), (22, 30, 13), "black", (1, 1))
    ahead, left = Vector((1, 0, 0)), Vector((0, 1, 0))
    half = Mesh()
    half.pouch(at(55, 306, 45), ahead * .75 + left * .66, (26, 53, 19), cells=(2, 3))
    half.pouch(at(71, 307, 6), left, (32, 50, 11), cells=(2, 3))
    half.ribbon([at(33, 222, 57), at(35, 206, 54), at(39, 191, 40), at(41, 181, 20), at(41, 178, 2), at(41, 182, -16),
                 at(39, 193, -34), at(33, 208, -46), at(31, 222, -52)], left, 21, 7, "gear")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    # The radio's button on the chest and its antenna.
    mesh.pouch(at(35, 230, 59), ahead, (15, 21, 9), "black")
    mesh.tube([at(59, 222, -22), at(59, 206, -22), at(60, 204, -22), at(60, 164, -23)], [.0045, .0045, .0025, .002], "black", 6)
    mesh.pouch(at(58, 228, -20), left * .8 - ahead * .6, (16, 28, 9))
    return mesh


def belt():
    mesh = Mesh()
    band = [(353, 1), (352, 5), (366, 6.5), (380, 5), (379, 1)]
    mesh.loft([[torso_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "gear")
    ahead, left = Vector((1, 0, 0)), Vector((0, 1, 0))
    mesh.pouch(at(0, 366, 62), ahead, (24, 20, 6), "black")
    mesh.pouch(at(66, 367, 18), left + ahead * .35, (27, 47, 14), cells=(2, 3))  # left hip
    mesh.pouch(at(47, 367, -37), left * .45 - ahead, (43, 48, 17), cells=(3, 3))
    mesh.pouch(at(-43, 362, -39), left * -.45 - ahead, (27, 34, 13))

    # The holster on the right: hanger, body, pistol, and the strap round the thigh.
    down = Vector((-.10, 0, 1)).normalized()
    right = Vector((0, -1, 0))
    mesh.ribbon([at(-71, 366, 2), at(-76, 384, 3), at(-78, 400, 5)], ahead, 22, 4, "gear")
    mesh.pouch(at(-76, 418, 9), right, (29, 60, 17), cells=(2, 3), up=down)
    mesh.pouch(at(-81, 385, 6), right, (24, 16, 9), "black", (1, 1), up=down)
    grip = Vector((.42, 0, 1)).normalized()
    mesh.pouch(at(-80.5, 379, -10), right, (13, 30, 10), "black", (1, 2), up=grip)

    def strap(row, height, out, tilt, right_leg):
        rings = []
        for r, o in ((-.5, out - 2), (-.5, out), (.5, out), (.5, out - 2)):
            ring = []
            for i in range(16):
                a = turn(i, 16)
                p = leg_point(row + r * height - tilt * math.sin(a), a, o)
                ring.append(Vector((p.x, -p.y, p.z)) if right_leg else p)
            rings.append(ring)
        mesh.loft(rings, "gear")

    strap(453, 11, 4, 22, True)
    for right_leg in (False, True):
        strap(531, 9, 2.2, 0, right_leg)
        strap(558, 9, 2.2, 0, right_leg)
    return mesh


def limbs():
    """Knee pads, gloves and boots."""
    half = Mesh()
    half.slab(lambda u, v, h: leg_point(546 - 29 * v, math.radians(-6 - 54 * u * (1 - .22 * v**4)), 7.5 * h - 1), "pad",
              (6, 5), (.12, .10, .45), .2)
    half.slab(lambda u, v, h: leg_point(544 - 16 * v, math.radians(-6 - 34 * u), 6 + 3.5 * h), "pad", (4, 3), (.14, .14, .4), .2)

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
    half.loft([[hand(t, c + oval(turn(i, 12), w, w, th, 2.4)[0], oval(turn(i, 12), w, w, th, 2.4)[1]) for i in range(12)]
               for t, c, w, th in palm], "glove", (False, True))
    for wide, length, start in ((14, 29, 33), (4.7, 33, 34), (-4.7, 31, 34), (-13.6, 25, 32)):
        path, along, out = [], start, 0.0
        for step, bend in ((0, 0), (.36, 6), (.30, 20), (.24, 34), (.10, 40)):
            along += length * step * math.cos(math.radians(bend))
            out -= length * step * math.sin(math.radians(bend))
            path.append(hand(along, wide * (1 - .06 * len(path)), out))
        half.tube(path, [.0140, .0140, .0132, .0120, .0065], "glove", 7, (False, True), across=f)
    half.tube([hand(9, 9, -4), hand(18, 17, -9), hand(29, 21, -14), hand(39, 22, -18), hand(42, 22, -19)],
              [.0165, .0170, .0150, .0125, .0065], "glove", 7, (False, True), across=f)
    half.slab(lambda u, v, h: hand(31 - 6 * v, 17 * u, 5 + 7.5 * h - 2 * u * u), "black", (4, 2), (.12, .25, .5), .15)

    # The boot, turned outwards.
    yaw = math.radians(16)
    middle = at(62, 0, -9)

    def sole_point(row, angle, front, back, wide, power):
        ahead, side = oval(angle, front, back, wide, power)
        # Narrower at the heel, and the toes lean inwards.
        side *= 1 - .16 * max(-ahead / 30, 0) - .10 * max(ahead / 74, 0) ** 2
        side -= 3 * max(ahead / 74, 0) ** 2
        x = ahead * math.cos(yaw) - side * math.sin(yaw)
        y = ahead * math.sin(yaw) + side * math.cos(yaw)
        return at(0, row, 0) + Vector((middle.x + x * SCALE, middle.y + y * SCALE, 0))

    upper = [(668, 21, 21, 17, 2.1), (679, 23, 23, 18.5, 2.1), (686, 31, 26, 20.5, 2.1),
             (692, 41, 27, 21, 2.1), (697, 56, 28, 22, 2.2), (703, 68, 29, 24, 2.3), (711, 71, 30, 24.5, 2.4)]
    half.loft([[sole_point(row, turn(i, 18), *shape) for i in range(18)] for row, *shape in upper], "boot")
    sole = [(710, 71, 30, 24.5, 2.4), (710.5, 73, 31.5, 26, 2.4), (719, 72, 31, 26, 2.4)]
    half.loft([[sole_point(row, turn(i, 18), *shape) for i in range(18)] for row, *shape in sole], "sole", (False, True))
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


def rifle():
    mesh = Mesh()

    def plate(outline, half, kind, bevel=.0025):
        """An outline of (x, z) points with a thickness, its edges bevelled."""
        centre = Vector((sum(p[0] for p in outline), 0, sum(p[1] for p in outline))) / len(outline)
        rings = []
        for y, inset in ((-half, bevel), (-half + bevel, 0), (half - bevel, 0), (half, bevel)):
            ring = []
            for x, z in outline:
                p = Vector((x, 0, z))
                p += (centre - p).normalized() * inset
                ring.append(Vector((p.x, y, p.z)))
            rings.append(ring)
        mesh.loft(rings, kind, (True, True))

    def bar(stops, kind, count=12, z=BORE):
        mesh.tube([Vector((x, 0, z)) for x, _ in stops], [r for _, r in stops], kind, count)

    def box(x0, x1, half, z0, z1, kind):
        plate([(x0, z0), (x1, z0), (x1, z1), (x0, z1)], half, kind)

    # Upper and lower receiver, magazine well.
    plate([(-.045, .066), (.165, .066), (.165, .108), (-.030, .108), (-.045, .100)], .0165, "metal")
    plate([(-.052, .048), (.010, .040), (.076, .040), (.078, .006), (.140, .006), (.142, .068), (-.052, .068)], .0145, "metal")
    # Grip.
    plate([(-.018, .044), (.022, .044), (.016, .010), (.000, -.052), (-.036, -.052), (-.028, -.020)], .0140, "black", .005)
    # Trigger and its guard.
    path = [(.020, .041), (.024, .020), (.034, .012), (.062, .012), (.078, .016)]
    mesh.ribbon([Vector((x, 0, z)) for x, z in path], Vector((0, 1, 0)), .010 / SCALE, .003 / SCALE, "metal")
    mesh.tube([Vector((.044, 0, .042)), Vector((.041, 0, .030)), Vector((.046, 0, .019))], [.003] * 3, "metal", 6)
    # Magazine, bent forwards.
    rings = []
    for t in (0, .25, .5, .75, 1):
        x, z, lean = .108 + .020 * t * t, .012 - .135 * t, .25 * t
        across = Vector((math.cos(lean), 0, math.sin(lean)))
        rings.append([Vector((x, 0, z)) + across * (a * .029) + Vector((0, b * .0115, 0))
                      for a, b in ((1, .6), (.85, 1), (-.85, 1), (-1, .6), (-1, -.6), (-.85, -1), (.85, -1), (1, -.6))])
    mesh.loft(rings, "black", (False, True))
    # Stock on its tube.
    bar([(-.045, .0165), (-.215, .0165)], "metal", 12, .083)
    plate([(-.110, .104), (-.120, .062), (-.165, .050), (-.255, -.020), (-.285, -.020), (-.285, .106)], .0170, "black", .005)
    # Hand guard with rails, barrel, gas block, muzzle device.
    bar([(.165, .0245), (.168, .0265), (.420, .0265), (.423, .0230)], "black", 8)
    box(-.030, .418, .0105, .108, .1165, "black")
    box(.180, .418, .0085, .052, .061, "black")
    for side in (-1, 1):
        mesh.pouch(Vector((.30, side * .024, BORE)), Vector((0, side, 0)), (.236 / SCALE, .016 / SCALE, .008 / SCALE), "black", (1, 1),
                   bevel=(.02, .15, .3), corner=0)
    bar([(.42, .0095), (.545, .0085)], "metal")
    box(.432, .462, .0115, .076, .112, "metal")
    bar([(.540, .0110), (.543, .0125), (.590, .0125), (.594, .0105)], "metal")
    # Front grip.
    mesh.tube([Vector((.262, 0, .054)), Vector((.258, 0, .020)), Vector((.252, 0, -.022)), Vector((.251, 0, -.028))],
              [.0155, .0150, .0165, .0120], "black", 10, flat=.85)
    # Sight: a closed tube on a mount.
    box(.040, .090, .0130, .116, .130, "black")
    bar([(.028, .0185), (.030, .0205), (.050, .0205), (.054, .0185), (.078, .0185), (.082, .0205), (.104, .0205), (.106, .0185)],
        "black", 14, .147)
    # Charging handle and forward assist.
    box(-.062, -.040, .0200, .096, .104, "metal")
    mesh.tube([Vector((-.022, -.014, .092)), Vector((-.036, -.026, .092))], [.006, .006], "metal", 8)
    return mesh


# Blender side.

def materials():
    result = {}
    for name, colour in COLOURS.items():
        material = bpy.data.materials.get("Stage1 " + name) or bpy.data.materials.new("Stage1 " + name)
        material.diffuse_color = (*colour, 1.0)
        result[name] = material
    return result


def add_object(collection, name, mesh, kinds, sharp=38):
    """Equal positions become one vertex, so that the parts of the clothes are joined."""
    index, points, polygons, slots = {}, [], [], []
    names = list(COLOURS)
    for face, kind in mesh.faces:
        polygon = []
        for p in face:
            key = tuple(round(c, 5) for c in p)
            if key not in index:
                index[key] = len(points)
                points.append(p)
            if index[key] not in polygon:
                polygon.append(index[key])
        if len(polygon) >= 3:
            polygons.append(polygon)
            slots.append(names.index(kind))
    data = bpy.data.meshes.new(name)
    data.from_pydata(points, [], polygons)
    for kind in names:
        data.materials.append(kinds[kind])
    for polygon, slot in zip(data.polygons, slots):
        polygon.material_index = slot
        polygon.use_smooth = True
    if data.validate():
        raise RuntimeError(f"{name}: invalid mesh")
    data.set_sharp_from_angle(angle=math.radians(sharp))
    obj = bpy.data.objects.new(name, data)
    collection.objects.link(obj)
    return obj


def build(collection):
    """Makes both models in `collection`."""
    kinds = materials()
    return (add_object(collection, "Soldier", soldier(), kinds), add_object(collection, "Rifle", rifle(), kinds))


def triangles(obj):
    return sum(len(p.vertices) - 2 for p in obj.data.polygons)


if __name__ == "__main__":
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    for made in build(bpy.context.scene.collection):
        print(f"{made.name}: {triangles(made)} triangles")
