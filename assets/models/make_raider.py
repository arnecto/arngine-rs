"""Builds the soldier's opponent, a raider in civilian clothes with a chest rig, as one mesh with
one material and a 2048 x 2048 colour texture, and writes raider.glb next to this file.

Run: blender --background --factory-startup --python assets/models/make_raider.py
With `-- --no-ao` it leaves out the baked shading (faster, for a look at the shapes).

STAGE 1: the rough form. Each part has one plain colour; the painted texture comes later.

Frame, height, pose and the way the clothes are joined are those of make_soldier.py, whose tools
(meshes, islands of the texture, packing, baking, export) this script uses, so that both can have
the same skeleton and carry the same rifle.

The raider is measured on a sheet of its own in pixels, as the soldier is. The top of the head
is at another row there, so the finished mesh is stretched a little to 1.80 m.

To be told from the soldier at a glance: a wrapped head without a helmet, a hood, a backpack and
a jacket that hangs over the trousers; dark above and sand-coloured below, with a rust-red
scarf. The scarf has no pattern and nothing has a sign on it, so that nobody real is meant.
"""

import math
import os
import sys

import bpy
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
from make_soldier import (AHEAD, GROUND_ROW, HELMET_ROW, LEFT, SCALE, UP, Mesh, at, build, buckle, export, fold,  # noqa: E402
                          lerp, oval, table, turn)

HEAD_ROW = 83
STRETCH = (GROUND_ROW - HELMET_ROW) / (GROUND_ROW - HEAD_ROW)

COLOURS = {  # by the name of the island, else by its kind; as in the texture (sRGB)
    "jacket": (.20, .215, .245), "trousers": (.60, .52, .39), "hood": (.37, .37, .385), "scarf": (.50, .20, .14),
    "band": (.17, .16, .16), "skin": (.66, .47, .36), "rig": (.33, .25, .175), "pack": (.36, .335, .30),
    "glove": (.15, .145, .14), "black": (.11, .11, .115), "metal": (.42, .42, .42), "brass": (.62, .47, .20),
    "bottle": (.27, .30, .24), "boot": (.33, .235, .155), "sole": (.14, .125, .11),
}


# The clothes.

POINTS = 24
POWER = 2.35
JACKET = [  # row, half width, ahead, behind
    (178, 30, 38, 18), (184, 42, 36, 27), (190, 54, 37, 34), (197, 62, 39, 38), (210, 65, 45, 42), (226, 67, 51, 43),
    (244, 68, 54, 43), (262, 67, 56, 42), (285, 66, 58, 40), (310, 65, 60, 37), (335, 65, 62, 35), (355, 66, 62, 35),
    (375, 69, 61, 39), (395, 73, 59, 44), (413, 76.5, 57, 47),
]
ARM_ROWS = (3, 7)  # rows of JACKET at the top and the bottom of the arm hole
ARM_COLUMNS = (4, 8)
ARM = [  # side, row, ahead, half depth, half thickness
    (70, 226, -3, 31, 27.5), (78, 237, -3, 30.5, 28), (85, 249, -3, 30, 28), (91, 262, -3, 29.5, 27.5), (98, 278, -2, 28.5, 27),
    (103, 290, 0, 28, 26.5), (109, 300, 3, 27.5, 25.5), (116, 310, 7, 27, 24.5), (124, 323, 14, 25.5, 23), (134, 340, 23, 23.5, 21.5),
    (143, 357, 32, 21.5, 20), (149.5, 371, 40, 20, 18.5), (153, 379, 44, 19, 17.5),
]
WAIST = [(394, 68, 54, 39), (412, 70, 53, 41), (426, 73, 54, 38), (440, 75, 55, 34)]
LEG_POWER = 2.15
LEG = [  # row, side, ahead, half width, half depth
    (440, 38, 12, 38, 45), (462, 41, 14.5, 38, 40), (482, 44, 14, 36.5, 37), (500, 46, 13.5, 33.5, 34.5), (520, 46.5, 13.5, 30.5, 32.5),
    (540, 49, 13, 27, 32), (560, 52, 6, 25.5, 31), (580, 54.5, .5, 27, 30.5), (600, 54.5, -4, 27, 29), (612, 56, -5, 27.5, 28.5),
    (622, 57, -5, 29.5, 30), (630, 57, -5, 28.5, 29), (635, 57, -5, 24, 25),
]
jacket_at, waist_at, leg_at = table(JACKET), table(WAIST), table(LEG)


def around(shape, row, angle, out=0.0, power=POWER):
    half, front, back = shape(row)
    ahead, side = oval(angle, front + out, back + out, half + out, power)
    return at(side, row, ahead)


def jacket_point(row, angle, out=0.0):
    return around(jacket_at, row, angle, out)


def leg_point(row, angle, out=0.0):
    """On the left leg."""
    side, ahead, half, depth = leg_at(row)
    x, y = oval(angle, depth + out, depth + out, half + out, LEG_POWER)
    return at(side + y, row, ahead + x)


def arm_point(place, angle, out=0.0):
    """On the left arm; `place` counts rows of ARM. Angle 0 is ahead, a quarter turn is the outer side."""
    def frame(n):
        centres = [at(*row[:3]) for row in ARM]
        d = (centres[min(n + 1, len(ARM) - 1)] - centres[max(n - 1, 0)]).normalized()
        if n == 0:
            d = (d + Vector((0, 0.8, 0))).normalized()
        u = (AHEAD - d * d.x).normalized()
        return centres[n], u, u.cross(d), ARM[n][3], ARM[n][4]
    n = min(int(place), len(ARM) - 2)
    t = place - n
    (c0, u0, v0, a0, b0), (c1, u1, v1, a1, b1) = frame(n), frame(n + 1)
    a, b = (lerp(a0, a1, t) + out) * SCALE, (lerp(b0, b1, t) + out) * SCALE
    return c0.lerp(c1, t) + u0.lerp(u1, t) * (a * math.cos(angle)) + v0.lerp(v1, t) * (b * math.sin(angle))


def jacket():
    """The body with its hem, and sleeves that grow out of holes in it."""
    mesh = Mesh()
    rings = [[jacket_point(row[0], turn(i, POINTS)) for i in range(POINTS)] for row in JACKET]
    for i, p in enumerate(rings[-1]):  # an uneven hem
        p.z += 1.6 * SCALE * math.sin(5 * turn(i, POINTS) + 1)
    top, bottom = ARM_ROWS
    first, last = ARM_COLUMNS
    faces, coordinates = [], []
    step = 2 * math.pi * 60 * SCALE / POINTS
    for j, (a, b) in enumerate(zip(rings, rings[1:])):
        for i in range(POINTS):
            k = (i + 1) % POINTS
            if top <= j < bottom and (first <= i < last or first <= POINTS - 1 - i < last):
                continue
            faces.append([a[i], a[k], b[k], b[i]])
            high, low = JACKET[j][0] * SCALE, JACKET[j + 1][0] * SCALE
            coordinates.append([(i * step, high), ((i + 1) * step, high), ((i + 1) * step, low), (i * step, low)])
    mesh.add(faces, coordinates, "jacket", "jacket", lambda p: Vector((p.x, p.y, 0)))
    # The hem turns in and up, so that one does not look into the jacket.
    inner = [[p.copy() for p in rings[-1]], [jacket_point(410, turn(i, POINTS), -5) for i in range(POINTS)],
             [jacket_point(398, turn(i, POINTS), -7) for i in range(POINTS)]]
    mesh.loft(inner, "jacket", name="lining")

    half = Mesh()
    middle = (top + bottom) // 2
    hole = ([rings[j][first] for j in range(middle, top, -1)] + [rings[top][i] for i in range(first, last)]
            + [rings[j][last] for j in range(top, bottom)] + [rings[bottom][i] for i in range(last, first, -1)]
            + [rings[j][first] for j in range(bottom, middle, -1)])
    count = len(hole)
    places = [0, 1, 2, 3, 3.5, 4, 4.5, 5, 5.5, 6, 6.5, 7, 7.5, 8, 8.5, 9, 9.5, 10, 10.6, 11.1, 11.6, 12]
    half.loft([hole] + [[arm_point(n, turn(i, count), fold(n, turn(i, count), 1.5) if 1 < n < 11.5 else 0)
                         for i in range(count)] for n in places], "jacket", name="sleeve")
    half.loft([[arm_point(n, turn(i, count), out) for i in range(count)] for n, out in ((12, 0), (11.9, -3), (11, -5))],
              "jacket", name="lining")
    half.slab(lambda u, v, h: arm_point(2.7 - 1.3 * v, math.radians(90 - 44 * u), 5 * h - 1), "jacket", (3, 3), name="sleeve pocket")
    half.slab(lambda u, v, h: arm_point(1.45 - .35 * v, math.radians(90 - 47 * u), 6.8 * h - 1), "jacket", (3, 1), (.06, .16, .3), name="jacket flap")
    half.slab(lambda u, v, h: jacket_point(259 - 15 * v, math.radians(40 - 19 * u), 4 * h - 1), "jacket", (3, 2), name="chest pocket")
    half.slab(lambda u, v, h: jacket_point(240 - 6 * v, math.radians(40 - 20 * u), 5.6 * h - 1), "jacket", (3, 1), (.06, .16, .3), name="jacket flap")
    # The turned down collar in front of the hood.
    half.ribbon([at(37, 187, 20), at(35, 195, 35), at(28, 206, 47), at(18, 219, 54), at(9, 231, 57)], LEFT * .8 + UP * .5, 19, 4,
                "jacket", "collar")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


def trousers():
    mesh = Mesh()
    rings = [[around(waist_at, row[0], turn(i, POINTS)) for i in range(POINTS)] for row in WAIST]
    for p in rings[-1]:  # the lower edge hangs down to the crotch in the middle
        p.z -= 11 * SCALE * math.exp(-(p.y / (24 * SCALE)) ** 2)
    mesh.loft(rings, "trousers", name="waist")
    half = Mesh()
    edge = rings[-1]
    behind, ahead = edge[POINTS // 2], edge[0]
    crotch = [behind.lerp(ahead, t) - Vector((0, 0, drop * SCALE)) for t, drop in ((.25, 4), (.5, 5), (.75, 4))]
    leg = [edge[:POINTS // 2 + 1] + crotch]
    for row in (462, 478, 492, 506, 520, 530, 540, 550, 560, 570, 580, 590, 600, 609, 616, 622, 627, 631, 635):
        wave = 0 if row > 632 else 1.5 if row > 590 else .9 if row > 550 else .5
        angles = [math.pi / 2 + turn(i - 6, 16) for i in range(16)]
        leg.append([leg_point(row, a, fold(row / 9, a, wave)) for a in angles])
    half.loft(leg, "trousers", name="leg")

    def on_leg(row, tall, middle, wide, high):
        return lambda u, v, h: leg_point(row - tall * v, math.radians(middle - wide * u), high * h - 1)
    half.slab(on_leg(486, 29, 88, 40, 6.5), "trousers", (4, 3), name="pocket")
    half.slab(on_leg(458, 8, 88, 42, 8.5), "trousers", (4, 1), (.06, .14, .3), name="flap")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


# The head in its scarf.

FACE = [(108, 29, 60, -10), (118, 30, 61, -10), (124, 30, 61.5, -10), (130, 29.5, 58.5, -10), (136, 29.5, 59.5, -9), (142, 29, 61, -8), (150, 28, 61, -6)]
WRAP = [(118, 37, 64, -15), (130, 36.5, 64, -15), (140, 35, 64, -13), (150, 33.5, 64, -9), (158, 33, 62, -6)]
WRAP_AXIS, WRAP_BASE = 24, 118
face_at, wrap_at = table(FACE), table(WRAP)


def drape(place, angle, size):
    """Folds of the scarf, flat waves that run round it."""
    return size * (math.sin(1.9 * place + 1.3 * math.sin(angle)) + .5 * math.sin(3 * angle + 1.1 * place))


def round_head(shape, row, angle, out=0.0):
    half, front, back = shape(row)
    ahead, side = oval(angle, front - WRAP_AXIS + out, WRAP_AXIS - back + out, half + out, 2.2)
    return at(side, row, WRAP_AXIS + ahead)


def dome(angle, rise, out=0.0):
    """The scarf over the skull; `rise` is 0 at its widest line and 1 at the top."""
    power = 2.15
    z = math.sin(rise * math.pi / 2) ** (2 / power)
    wide = max(1 - z**power, 0.0) ** (1 / power)
    ahead, side = oval(angle, (40 + out) * wide, (39 + out) * wide, (37 + out) * wide, 2.15)
    return at(side, WRAP_BASE - (WRAP_BASE - HEAD_ROW + out) * z, WRAP_AXIS + ahead)


def head():
    mesh = Mesh()
    rings = [[round_head(face_at, row[0], turn(i, 24)) for i in range(24)] for row in FACE]
    for ring in rings:  # the bridge of the nose, and the sockets beside it
        for p in ring:
            row, side = GROUND_ROW - p.z / SCALE, p.y / SCALE
            if p.x > WRAP_AXIS * SCALE:
                p.x += SCALE * 6 * math.exp(-(side / 4.5) ** 2) * min(max((row - 122) / 14, 0), 1)
                p.x -= SCALE * 2.2 * math.exp(-((abs(side) - 13) / 7) ** 2 - ((row - 131) / 5) ** 2)
    mesh.loft(rings, "skin", name="face")
    count = 28
    angles = [turn(i, count) for i in range(count)]
    # Over the skull; its edge runs over the brows and down at the temples, behind the mask.
    rim = table([(0, 122.5), (.75, 123.5), (.98, 127), (1.12, 140), (1.3, 152), (math.pi, 156)])
    edge = [rim(abs(math.remainder(a, 2 * math.pi)))[0] for a in angles]
    shell = [[round_head(wrap_at, r - 1, a, -4) for a, r in zip(angles, edge)]]
    for t in (1, .66, .33, 0):
        shell.append([round_head(wrap_at, lerp(WRAP_BASE, r, t), a, drape(5 * t, a, .6 if t else 0)) for a, r in zip(angles, edge)])
    shell += [[dome(a, r, drape(9 * r, a, .3)) for a in angles] for r in (.14, .30, .46, .62, .78, .92)]
    mesh.loft(shell, "scarf", (False, True), name="head scarf")
    # The mask: over the nose, tight round the chin, then loose down to the chest.
    mask = [  # row in front, row behind, half width, ahead, behind, folds
        (143, 150, 31, 60, -5, 0), (140.5, 149, 33.5, 64, -9, 0), (148, 153, 34.5, 66.5, -9, .4), (157, 158, 34, 66, -7, .7), (166, 163, 33, 62.5, -5, .8),
        (174, 168, 33, 57, -4, 1.0), (181, 173, 34, 54, -4, 1.3), (188, 178, 36, 55, -5, 1.5), (196, 182, 37, 57.5, -5, 1.5), (204, 186, 34, 60, -4, 1.2),
        (211, 190, 27, 61, 0, .6), (217, 192, 19, 42, 6, 0)]
    rings = []
    for n, (front, back, half, ahead, behind, wave) in enumerate(mask):
        ring = []
        for a in angles:
            x, y = oval(a, ahead - WRAP_AXIS + drape(n, a, wave), WRAP_AXIS - behind + drape(n, a, wave), half + drape(n, a, wave), 2.1)
            nose = 5 * math.exp(-(y / 5) ** 2 - ((front - 145) / 9) ** 2) if x > 0 else 0
            lift = 3.5 * math.exp(-(y / 7) ** 2) if n in (0, 1) and x > 0 else 0  # up on the nose
            ring.append(at(y, lerp(front, back, (1 - math.cos(a)) / 2) - lift, WRAP_AXIS + x + nose))
        rings.append(ring)
    mesh.loft(rings, "scarf", name="mask")

    def hoop(front, back, out, tall, thick, name, kind, skew=0.0):
        """A band round the head, lower behind."""
        profile = ((-.55, -2), (-.40, .6), (0, 1), (.40, .6), (.55, -2))
        rings = []
        for t, o in profile:
            ring = []
            for a in angles:
                row = lerp(front, back, (1 - math.cos(a)) / 2) + tall * t + skew * math.sin(a)
                p = dome(a, min(max((WRAP_BASE - row) / 34, 0), 1) ** 1.0 * .62, out + thick * o) if row < WRAP_BASE else round_head(wrap_at, row, a, out + thick * o)
                p.z = at(0, row, 0).z
                ring.append(p)
            rings.append(ring)
        mesh.loft(rings, kind, name=name)
    hoop(106, 127, 1.0, 11, 1.1, "band", "band", -2.5)
    hoop(116.5, 131, 1.2, 9, 1.5, "scarf roll", "scarf", 2)
    # The knot behind with its two ends.
    mesh.pouch(at(0, 130, -15), -AHEAD, (15, 15, 9), "scarf", (3, 3), rounded=.8, name="knot")
    for s in (-1, 1):
        mesh.ribbon([at(3 * s, 131, -20), at(9 * s, 137, -24), at(14 * s, 147, -25), at(17 * s, 158, -23)], LEFT, 13, 4, "scarf", "end")
    return mesh


def hood():
    """The hood of a sweater, lying round the neck; it runs out in front under the collar."""
    mesh = Mesh()
    path, radii = [], []
    for i in range(-9, 10):
        a = math.pi + i * math.radians(17.2)
        t = abs(i) / 9
        x, y = oval(a, 45, 36, 41 - 14 * t**4, 2.0)
        path.append(at(y, lerp(184, 188, t) + 22 * t**5, x + 3 + 5 * t))
        radii.append(SCALE * lerp(15.5, 6.5, t))
    mesh.tube(path, radii, "hood", 10, flat=1.0, across=UP, name="hood")
    mesh.slab(lambda u, v, h: at(47 * u, 194 - 21 * v, -33 - (17 - 6 * u * u - 3 * v) * h), "hood", (8, 5), (.16, .22, .55), rounded=.9, name="hood")
    return mesh


# What is carried.

def rig():
    """The chest rig with its pouches, straps, the cartridge belt and a radio."""
    mesh = Mesh()
    band = [(282, 1), (281, 5), (305, 7), (334, 5), (335, 1)]
    mesh.loft([[jacket_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "rig", name="rig band")
    row = Mesh()
    row.pouch(at(0, 309, 62), AHEAD, (29, 67, 23), "rig", (3, 4), name="magazine pouch")
    row.pouch(at(0, 296, 64), AHEAD, (30.5, 43, 24), "rig", (3, 3), name="lid", bevel=(.08, .08, .15), corner=.12)
    row.pouch(at(0, 322, 86), AHEAD, (8, 13, 3.5), "rig", (1, 2), name="tab")
    mesh.extend(row.repeated([at(side, GROUND_ROW, 0) for side in (-31.5, 0, 31.5)]))
    for side in (-15.8, 15.8):  # magazines between the pouches
        mesh.pouch(at(side, 290, 58), AHEAD, (6, 22, 18), "black", (1, 2), name="part")
    half = Mesh()
    out = AHEAD * .72 + LEFT * .7
    half.pouch(at(58, 314, 43), out, (31, 50, 20), "rig", (3, 3), lid=.5, name="pouch")
    half.pouch(at(57.5, 322, 42.5) + out.normalized() * 21 * SCALE, out, (8, 14, 3), "rig", (1, 2), name="tab")
    half.ribbon([at(41, 279, 62), at(42, 256, 60), at(44, 232, 57), at(47, 210, 51), at(50, 196, 40), at(51, 188, 22), at(51, 185, 2), at(50, 189, -18),
                 at(46, 199, -36), at(39, 214, -47)], LEFT, 21, 6, "rig", "shoulder strap")
    buckle(half, at(41.5, 263, 63), AHEAD, UP, 16, 13)
    mesh.extend(half)
    mesh.extend(half.mirrored())
    mesh.pouch(at(46, 232, 60), AHEAD, (17, 28, 11), "black", (2, 3), name="radio")
    mesh.tube([at(51, 219, 65), at(51, 211, 65), at(52, 196, 62)], [.0045, .003, .0022], "black", 6, name="part")

    # The cartridge belt over the right shoulder.
    path = [at(-50, 190, 30), at(-46, 200, 47), at(-32, 219, 57), at(-14, 238, 62), at(6, 256, 65), at(26, 270, 66), at(38, 279, 65)]
    along = (path[4] - path[2]).normalized()
    mesh.ribbon(path, AHEAD.cross(along), 18, 5, "rig", "cartridge belt")
    ahead = (AHEAD - along * along.x).normalized()
    up = ahead.cross(along).normalized()
    if up.z < 0:
        up = -up
    shell = Mesh()
    start = path[2].lerp(path[3], .15) + ahead * 4.5 * SCALE
    shell.tube([start + up * h * SCALE for h in (-9, 4, 6.5, 11)], [.0066, .0066, .0042, .0012], "brass", 7, (True, False), name="cartridge")
    gap = (path[4] + ahead * 4.5 * SCALE - start) / 9
    mesh.extend(shell.repeated([gap * i for i in range(10)]))
    mesh.ribbon([p + ahead * 6.4 * SCALE for p in (start - gap * .6, start + gap * 4.5, start + gap * 9.6)], up, 6, 1.6, "rig", "thin strap")
    return mesh


def backpack():
    mesh = Mesh()
    mesh.pouch(at(0, 280, -37), -AHEAD, (100, 134, 50), "pack", (6, 7), name="pack", bevel=(.16, .12, .45), rounded=.3)
    mesh.pouch(at(0, 249, -85), -AHEAD, (76, 58, 7), "pack", (4, 3), name="pack pocket", bevel=(.10, .10, .4), corner=.18)
    mesh.pouch(at(0, 311, -85), -AHEAD, (82, 62, 14), "pack", (4, 4), name="pack pocket", bevel=(.10, .10, .4), corner=.14)
    mesh.ribbon([at(-20, 216, -60), at(-17, 206, -62), at(-9, 200, -63), at(9, 200, -63), at(17, 206, -62), at(20, 216, -60)], AHEAD, 8, 4, "pack", "strap")
    half = Mesh()
    for row in (256, 312):
        half.ribbon([at(47, row + 4, -36), at(52, row + 2, -50), at(51, row, -72), at(42, row - 1, -86)], UP, 8, 3, "rig", "strap")
        half.pouch(at(51, row + 1, -62), LEFT, (13, 11, 4), "black", (1, 1), name="part")
    half.ribbon([at(21, 340, -66), at(21, 348, -62), at(21, 364, -58)], LEFT, 8, 3, "rig", "strap")
    half.pouch(at(47, 322, -58), LEFT, (26, 44, 7), "pack", (2, 2), name="side pocket")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    # A snap hook on the lower pocket.
    ring = [at(28 + 6 * math.cos(turn(i, 10)), 318 + 14 * math.sin(turn(i, 10)), -101) for i in range(11)]
    mesh.tube(ring, [.0032] * 11, "metal", 5, (False, False), across=AHEAD, name="hook")
    return mesh


def belt():
    mesh = Mesh()
    band = [(355, 0), (354, 4), (366, 5.5), (379, 4), (378, 0)]
    mesh.loft([[jacket_point(row, turn(i, 24), out) for i in range(24)] for row, out in band], "rig", name="belt")
    mesh.pouch(at(0, 366, 66), AHEAD, (24, 21, 4), "black", (2, 2), name="part")
    mesh.pouch(at(0, 366, 66), AHEAD, (12, 14, 6), "black", (1, 2), name="part")
    half = Mesh()
    half.pouch(at(69, 370, 16), LEFT + AHEAD * .35, (29, 50, 16), "rig", (2, 3), lid=.5, name="pouch")
    mesh.extend(half)
    mesh.extend(half.mirrored())
    mesh.pouch(at(47, 370, -39), LEFT * .42 - AHEAD, (45, 50, 20), "rig", (3, 3), lid=.5, name="pouch")
    # The water bottle in its cover, behind on the right.
    middle = at(-52, GROUND_ROW, -51)
    bottle = [middle + Vector((0, 0, at(0, row, 0).z)) for row in (394, 391, 384, 368, 358, 353, 350, 349.5, 342, 341)]
    mesh.tube(bottle, [r * SCALE for r in (11, 14.5, 16, 16, 14.5, 10, 7, 8, 8, 6.5)], "bottle", 12, flat=.75, across=LEFT * .85 + AHEAD * .5, name="bottle")

    # The holster on the right thigh: hanger, body, pistol, and two straps round the leg.
    right, down = -LEFT, Vector((-.05, 0, 1)).normalized()
    mesh.ribbon([at(-74, 376, 6), at(-80, 396, 7), at(-82, 416, 8), at(-82, 430, 8)], AHEAD, 17, 4, "rig")
    mesh.pouch(at(-79, 459, 8), right, (35, 66, 12), "rig", (2, 4), up=down, name="holster")
    mesh.pouch(at(-80, 456, 10), right, (24, 56, 17), "rig", (2, 3), up=down, name="holster", rounded=.15)
    grip = Vector((.35, 0, 1)).normalized()
    mesh.pouch(at(-83, 424, -6), right, (13, 28, 10), "black", (2, 3), up=grip, name="grip")
    mesh.pouch(at(-83, 426, 8), right, (28, 11, 10), "black", (2, 1), up=down, name="part")
    part = Mesh()
    for row in (459, 486):
        rings = []
        for r, o in ((-.5, .5), (-.5, 3.4), (.5, 3.4), (.5, .5)):
            rings.append([leg_point(row + r * 10 - 9 * math.sin(turn(i, 16)), turn(i, 16), o + (3 if math.sin(turn(i, 16)) > .6 else 0)) for i in range(16)])
        part.loft(rings, "rig", name="thigh strap")
        part.pouch(leg_point(row - 4, math.radians(28), 2), AHEAD + LEFT * .4, (15, 13, 4), "black", (2, 1), name="part")
    mesh.extend(part.mirrored(copy=False))
    return mesh


def hands():
    """Gloves without finger tips. d towards the tips, f towards the thumb, n out of the back of the hand."""
    half = Mesh()
    wrist = at(150.5, 376, 42.5)
    d = (at(170, 440, 62) - at(152, 377, 44)).normalized()
    f = Vector((1, -.30, 0))
    f = (f - d * f.dot(d)).normalized()
    n = d.cross(f)
    if n.y < 0:
        n = -n

    def hand(along, wide, out):
        return wrist + (d * along + f * wide + n * out) * SCALE
    palm = [(-10, 0, 14, 13), (-2, 0, 14.5, 13), (4, 0, 16, 13), (7, 0, 15.5, 12), (14, 1, 17.5, 10.5), (24, 1, 19.5, 9.5), (33, 0, 19, 8.5), (37, 0, 18, 6.5)]
    half.loft([[hand(t, c + oval(turn(i, 14), w, w, th, 2.4)[0], oval(turn(i, 14), w, w, th, 2.4)[1]) for i in range(14)]
               for t, c, w, th in palm], "glove", (False, True), "palm")
    radii = [.0140, .0136, .0140, .0128, .0131, .0116, .0065]
    for wide, length, start in ((14, 29, 33), (4.7, 33, 34), (-4.7, 31, 34), (-13.6, 25, 32)):
        path, along, out = [], start, 0.0
        for step, bend in ((0, 0), (.34, 6), (.08, 14), (.24, 24), (.08, 32), (.18, 38), (.08, 42)):
            along += length * step * math.cos(math.radians(bend))
            out -= length * step * math.sin(math.radians(bend))
            path.append(hand(along, wide * (1 - .04 * len(path)), out))
        half.tube(path[:3] + [path[2].lerp(path[3], .3)], [r * 1.05 for r in radii[:3]] + [.0118], "glove", 8, (False, True), across=f, name="finger")
        half.tube(path[2:], [r * .90 for r in radii[2:]], "skin", 8, (False, True), across=f, name="finger tip")
    half.tube([hand(9, 9, -4), hand(18, 17, -9), hand(27, 20.5, -13), hand(29, 21, -14)], [.0165, .0170, .0158, .0125], "glove", 8, (False, True),
              across=f, name="finger")
    half.tube([hand(27, 20.5, -13), hand(33, 21.5, -16), hand(39, 22, -18), hand(42, 22, -19)], [.0136, .0132, .0120, .0062], "skin", 8, (False, True),
              across=f, name="finger tip")
    half.slab(lambda u, v, h: hand(31 - 6.5 * v, 18 * u, 5 + (7 + 1.2 * math.cos(u * 7.5)) * h - 2 * u * u), "black", (8, 2), (.10, .25, .5), .15, "knuckles")
    mesh = Mesh()
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


def boots():
    half = Mesh()
    yaw, middle = math.radians(16), at(61, 0, -6)

    def sole_point(row, angle, front, back, wide, power, shift=0.0):
        ahead, side = oval(angle, front, back, wide, power)
        side *= 1 - .16 * max(-ahead / 30, 0) - .10 * max(ahead / 74, 0) ** 2
        side -= 3 * max(ahead / 74, 0) ** 2
        x = ahead * math.cos(yaw) - side * math.sin(yaw)
        y = ahead * math.sin(yaw) + side * math.cos(yaw) - shift
        return at(0, row, 0) + Vector((middle.x + x * SCALE, middle.y + y * SCALE, 0))
    upper = [(627, 19, 21, 18, 2.1, 3), (638, 19, 21.5, 18, 2.1, 3), (641, 18, 21, 17.2, 2.1, 3), (652, 18.5, 21, 17, 2.1, 2), (664, 20.5, 22, 17, 2.1, 1),
             (675, 23, 23, 17.8, 2.1, 0), (683, 29, 24.5, 19.5, 2.1), (689, 38, 26.5, 20.5, 2.1), (693, 48, 27, 21, 2.1), (697, 59, 28, 22, 2.2),
             (701, 67, 29, 23.2, 2.3), (706, 71.5, 29.5, 24.2, 2.35), (711, 72, 30, 24.5, 2.4)]
    half.loft([[sole_point(row, turn(i, 20), *shape) for i in range(20)] for row, *shape in upper], "boot")
    sole = [(709.5, 72, 30, 24.5, 2.4), (710, 74, 31.5, 26, 2.4), (715.5, 74, 31.5, 26, 2.4), (719, 71, 30, 24.5, 2.4)]
    half.loft([[sole_point(row, turn(i, 20), *shape) for i in range(20)] for row, *shape in sole], "sole", (False, True))
    mesh = Mesh()
    mesh.extend(half)
    mesh.extend(half.mirrored())
    return mesh


def raider():
    mesh = Mesh()
    for part in (jacket(), trousers(), head(), hood(), rig(), backpack(), belt(), hands(), boots()):
        mesh.extend(part)
    mesh.faces = [([p * STRETCH for p in points], uv, island, copy) for points, uv, island, copy in mesh.faces]
    return mesh


def plain(mesh):
    """For stage 1: a painter for every island that fills it with the colour of its part."""
    def painter(colour):
        def fill(c):
            c.colour[:] = colour
        return fill
    return {f[2]["name"]: painter(COLOURS.get(f[2]["name"], COLOURS[f[2]["kind"]])) for f in mesh.faces}


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    mesh = raider()
    obj = build("Raider", mesh, "--no-ao" not in sys.argv, plain(mesh), {"face": 1.4, "lining": .3, "sole": .6})
    export(obj, os.path.join(os.path.dirname(os.path.abspath(__file__)), "raider.glb"))


if __name__ == "__main__":
    main()
