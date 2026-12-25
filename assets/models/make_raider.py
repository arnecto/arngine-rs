"""Builds the soldier's opponent, a raider in civilian clothes with a chest rig, as one mesh with
one material and a 2048 x 2048 colour texture, and writes raider.glb next to this file.

Run: blender --background --factory-startup --python assets/models/make_raider.py
With `-- --no-ao` it leaves out the baked shading (faster, for a look at the shapes).

The texture is painted by the functions in the second half of this file: a plain colour for each
part, then weave, folds, seams, wear and dust on it.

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
import numpy as np
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
from make_soldier import (AHEAD, GROUND_ROW, HELMET_ROW, LEFT, SCALE, UP, Mesh, at, build, buckle, bump, cloud, export,  # noqa: E402
                          fold, grain, layered, lerp, noise, oval, paint_belt, paint_black, paint_grip, paint_knuckles,
                          paint_sole, paint_sole_cap, paint_strap, sewn, table, turn, webbing, worn)

HEAD_ROW = 83
STRETCH = (GROUND_ROW - HELMET_ROW) / (GROUND_ROW - HEAD_ROW)

COLOURS = {  # by the name of the island, else by its kind; as in the texture (sRGB)
    "jacket": (.20, .215, .245), "trousers": (.60, .52, .39), "hood": (.37, .37, .385), "scarf": (.45, .20, .155),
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
    mesh.slab(lambda u, v, h: at(47 * u, 194 - 21 * v, -33 - (17 - 6 * u * u - 3 * v) * h), "hood", (8, 5), (.16, .22, .55), rounded=.9, name="hood back")
    for s in (-1, 1):  # the string of the hood
        mesh.tube([at(s * 8, 210, 50), at(s * 8, 222, 54), at(s * 8.5, 236, 57.5), at(s * 9, 248, 58.5), at(s * 9, 252, 58.5)],
                  [.0022, .0022, .0022, .0034, .0024], "band", 5, (False, True), across=LEFT, name="string")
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
    straps = Mesh()  # each side has its own texels, as the radio shades only one
    straps.ribbon([at(41, 279, 62), at(42, 256, 60), at(44, 232, 57), at(47, 210, 51), at(50, 196, 40), at(51, 188, 22), at(51, 185, 2), at(50, 189, -18),
                 at(46, 199, -36), at(39, 214, -47)], LEFT, 21, 6, "rig", "shoulder strap")
    buckle(half, at(41.5, 263, 63), AHEAD, UP, 16, 13)
    mesh.extend(straps)
    mesh.extend(straps.mirrored(copy=False))
    mesh.extend(half)
    mesh.extend(half.mirrored())
    mesh.pouch(at(46, 232, 60), AHEAD, (17, 28, 11), "black", (2, 3), name="radio")
    mesh.tube([at(51, 219, 65), at(51, 211, 65), at(52, 196, 62)], [.0045, .003, .0022], "black", 6, name="part")
    mesh.tube([at(41, 219, 65), at(41, 214, 65), at(41, 213, 65)], [.0052, .0052, .004], "black", 7, (False, True), name="part")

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
        half.ribbon([at(53, row + 5, -65), at(54.5, row + 14, -65), at(54, row + 25, -64)], AHEAD, 6, 1.6, "rig", "strap")  # its loose end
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
    # The bow of the laces, on the front of the shaft under the trousers.
    knot = sole_point(645, 0, 20, 21, 17, 2.1, 3)
    for s in (-1, 1):
        half.tube([knot + Vector(p) * SCALE for p in ((.6, 0, 0), (1.0, s * 4, 0), (.2, s * 7.5, -4), (.2, s * 6.5, -8.5), (1.0, s * 1.5, -2))],
                  [.0028] * 5, "sole", 5, (False, False), across=AHEAD, name="lace")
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


# The texture. The painters get the texels of one island in the measures of the raider's sheet.

CLOTH = np.array(COLOURS["jacket"])
BACK_OF_HAND = (.2, .95, .25)  # of the left hand


def everywhere(c):
    return np.ones(len(c.p))


def creases(c, size, long=.085, short=.034, seed=191):
    """Soft folds of cloth, longer and fewer than the soldier's."""
    q = c.p / np.array([long, long, short])
    warp = layered(c.p / .08, seed + 7, 2) - .5
    q = q + np.stack([warp, -warp, warp * 2.2], 1)
    value = 1 - np.abs(2 * layered(q, seed, 2) - 1)
    c.lift(everywhere(c), .0045 * size * value**2)


def cloth(c, size=.5):
    """Plain woven cloth, faded in places."""
    c.shade((np.mod(c.a + c.b, .0032) < .0014) * 1.0, .95)
    grain(c, .05)
    cloud(c, .13, .07)
    creases(c, size)


def dust(c, amount, colour=(.50, .43, .32), seed=77):
    c.paint(np.clip(amount, 0, 1) * layered(c.p / .045, seed), colour)


def button(c, a, b, size=.0062, colour=(.13, .125, .12)):
    far = np.hypot(c.a - a, c.b - b)
    c.shade(c.line(far - size - .001, .0022), .60)
    c.paint(c.inside(size - far), colour)
    c.shade(c.line(far - size * .7, .0012), 1.6)


def paint_jacket(c):
    cloth(c, .75)
    front, across = c.ahead > 20, c.side * SCALE
    # The sweater in the open neck, with its zip.
    neck = front * c.inside(((233 - c.row) * .55 - np.abs(c.side)) * SCALE)
    c.paint(neck, np.array(COLOURS["hood"]) * .9)
    c.shade(neck * c.line(across, .009), .65)
    c.shade(neck * c.line(across, .003) * (np.mod(c.row * SCALE, .004) < .002), 2.0)
    # The strip of buttons, the yokes, the side seams and the hem.
    below = front & (c.row > 233)
    c.lift(below * c.line(across, .036), .0014)
    for side in (-1, 1):
        c.seam(np.where(below, across * side - .017, 1), c.row * SCALE)
    for row in (246, 272, 298, 345, 388):
        far = np.hypot(across, (c.row - row) * SCALE)
        c.paint(front * c.inside(.0066 - far), (.12, .115, .11))
        c.shade(front * c.line(far - .0045, .0012), 1.7)
    c.seam(np.where(c.ahead < 0, (c.row - 222 - .03 * np.abs(c.side)) * SCALE, 1), across, True)
    c.seam(np.where(front & (np.abs(c.side) > 14), (c.row - 219 + .12 * np.abs(c.side)) * SCALE, 1), across, True)
    c.seam(np.where(c.row > 300, (c.ahead - 6) * SCALE, 1), c.row * SCALE, True)
    c.seam((c.row - 406) * SCALE, c.a, True)
    c.shade(np.clip((c.row - 403) / 10, 0, 1) * (.4 + .6 * noise(c.p / .010, 3)), 1.30)
    dust(c, (c.row - 340) / 75 * .30)


def paint_sleeve(c):
    t = c.b / c.b.max()
    cloth(c, .60 + 1.0 * bump(t, .52, .10) + .7 * bump(t, .88, .08))
    round_ = c.a / c.a.max()
    c.seam((round_ - .75) * c.a.max(), c.b, True)
    c.seam(c.b - .004, c.a, True)
    # The rubbed elbow, and a cuff with a button.
    elbow = np.sqrt(((c.ahead + 14) / 20) ** 2 + ((c.row - 300) / 26) ** 2)
    c.paint((c.ahead < 4) * np.clip(1 - elbow, 0, 1) * .55 * (.4 + .6 * layered(c.p / .012, 9)), CLOTH * 1.75)
    cuff = (t - .925) * c.b.max()
    c.lift(c.inside(cuff), .0016)
    c.seam(-cuff, c.a, True)
    button(c, c.a.max() * .32, c.b.max() * .965)
    c.shade(np.clip((t - .975) / .025, 0, 1) * (.4 + .6 * noise(c.p / .008, 3)), 1.35)
    dust(c, (t - .55) * .5)


def paint_cloth_pocket(c):
    cloth(c, .35)
    sewn(c)
    c.lift(c.line(c.a, .016), .0010)
    c.shade(c.line(np.abs(c.a) - .008, .0014), .72)
    dust(c, everywhere(c) * .14)


def paint_cloth_flap(c):
    cloth(c, .2)
    sewn(c)
    button(c, 0, -c.half[1] * .25)
    worn(c, .003, .35)


def paint_collar(c):
    cloth(c, .2)
    c.seam(c.edge - .0065, c.a + c.b)


def paint_lining(c):
    grain(c, .05)
    c.shade(everywhere(c), .55)


def paint_waist(c):
    cloth(c, .5)
    front, across = c.ahead > 10, c.side * SCALE
    c.seam(np.where(front, across, 1), c.row * SCALE, True)
    c.seam(np.where(front, across - .030, 1), c.row * SCALE)
    c.seam(np.where(c.ahead < 0, across, 1), c.row * SCALE, True)
    c.seam(np.where(front, (np.abs(c.side) - 58 - (440 - c.row) * -.35) * SCALE, 1), c.row * SCALE, True)
    c.shade(np.clip((428 - c.row) / 14, 0, 1), .80)


def paint_leg(c):
    cloth(c, .50 + .8 * bump(c.row, 556, 24) + 1.0 * bump(c.row, 612, 16) + .5 * bump(c.row, 450, 14))
    round_, wide = c.a / c.a.max(), c.a.max()
    c.seam((round_ - .5) * wide, c.b, True)
    # The second layer of cloth on the knee, rubbed and dirty.
    front = c.ahead > np.interp(c.row, [440, 540, 600], [12, 10, -6])
    knee = front * c.inside(np.minimum(c.row - 508, 590 - c.row) * SCALE)
    c.lift(knee, .0016)
    c.shade(knee, .91)
    for row in (508, 590):
        c.seam(np.where(front, (c.row - row) * SCALE, 1), c.a, True)
    middle = np.hypot((c.row - 545) / 24, (c.side - 49) / 20)
    c.paint(front * np.clip(1 - middle, 0, 1) * (.3 + .7 * layered(c.p / .02, 15)) * .75, (.36, .29, .20))
    c.shade(front * bump(c.row, 480, 26) * np.clip(layered(c.p / .03, 19) - .35, 0, 1), 1.22)
    dust(c, (c.row - 560) / 75 * .65, (.34, .27, .19))
    stain = np.clip((layered(c.p / .055, 23) - .60) * 7, 0, 1)
    c.shade(stain, .88)
    c.seam((c.row - 626) * SCALE, c.a)


def paint_hood(c):
    c.shade((np.mod(c.a, .0030) < .0012) * 1.0, .92)
    grain(c, .10, .0022)
    cloud(c, .08)
    creases(c, .55, .06, .022)


def paint_hood_back(c):
    paint_hood(c)
    c.seam(c.a, c.b, True)
    c.seam(c.from_edge() - .008, c.a + c.b)


def paint_scarf(c):
    """One colour, thin cloth in many folds."""
    c.shade((np.mod(c.a, .0034) < .0013) * 1.0, .92)
    c.shade((np.mod(c.b, .0034) < .0013) * 1.0, .94)
    grain(c, .08)
    cloud(c, .14, .05)
    creases(c, .75, .13, .026, 143)
    creases(c, .22, .05, .011, 157)


def paint_head_scarf(c):
    paint_scarf(c)
    # Folds that gather towards the knot.
    behind = np.clip(-(c.ahead - 10) / 24, 0, 1)
    ray = np.arctan2(c.row - 130, np.abs(c.side) + 1) * 5.5
    c.lift(behind * (.5 + .5 * np.sin(ray * 2 + 2 * layered(c.p / .03, 5))), .0030)


def paint_scarf_end(c):
    paint_scarf(c)
    c.shade(c.line(c.edge - .005, .0018), .72)


def paint_band(c):
    grain(c, .10)
    cloud(c, .10, .04)
    creases(c, .3, .09, .012)
    c.shade(c.line(c.edge - .004, .0014) * (np.mod(c.a, .0056) < .0036), 1.5)


def paint_face(c):
    cloud(c, .07, .03)
    grain(c, .04)
    front = c.ahead > 30
    x, y = np.abs(c.side) - 12.6, c.row - 131
    c.paint(front * np.exp(-((x / 8) ** 2 + (y / 5.5) ** 2)) * .42, (.36, .215, .16))
    c.paint(front * bump(c.side, 0, 3) * .25, (.80, .60, .48))
    c.paint(front * np.clip((c.row - 136) / 4, 0, 1) * .4, (.40, .24, .18))
    c.paint(np.clip((124.5 - c.row) / 3, 0, 1) * .5, (.30, .18, .13))
    half = 1.75 * np.clip(1 - (x / 5.2) ** 2, 0, 1) ** .8
    eye = front * c.inside((half - np.abs(y)) * SCALE)
    c.paint(eye, (.58, .53, .49))
    iris = np.hypot(np.abs(c.side) - 12.5, y + .45)
    c.paint(eye * c.inside((2.0 - iris) * SCALE), (.24, .155, .09))
    c.paint(eye * c.inside((1.0 - iris) * SCALE), (.03, .03, .03))
    c.paint(eye * c.inside((.45 - np.hypot(np.abs(c.side) - 13.2, y + 1.1)) * SCALE), (.85, .85, .85))
    c.paint(eye * np.clip((-y - .1) / 1.6, 0, 1) * .65, (.2, .15, .13))
    near = front * np.clip((5.2 - np.abs(x)) / 1.2, 0, 1)
    c.paint(near * c.line((y + half) * SCALE, .0024) * .95, (.08, .055, .045))
    c.paint(near * c.line((y - half) * SCALE, .0012) * .6, (.25, .13, .10))
    c.paint(near * c.line((y + half + 1.7) * SCALE, .0012) * .5, (.25, .14, .10))
    # Eyebrows, of short hairs.
    line = y + 5.0 + .03 * (x + 1.5) ** 2 + .10 * x
    thick = 1.35 * np.clip(1 - np.abs(x + .3) / 8.2, 0, 1) ** .5
    hair = .6 + .4 * noise(c.p / np.array([.004, .0012, .003]), 3)
    c.paint(front * c.inside((thick - np.abs(line)) * SCALE) * hair, (.10, .07, .05))


def paint_fingertip(c):
    cloud(c, .08, .02)
    t = c.b / c.b.max()
    outer = c.n @ np.array(BACK_OF_HAND) > .55
    nail = outer * c.inside(np.minimum(t - .62, .93 - t) * c.b.max())
    c.paint(nail * .8, (.76, .60, .52))
    c.shade(outer * c.line((t - .60) * c.b.max(), .0014), .72)
    c.shade(c.line((t - .28) * c.b.max(), .0018), .80)
    c.paint(np.clip((.12 - t) / .12, 0, 1) * .5, (.30, .19, .14))


def paint_glove(c):
    grain(c, .10)
    cloud(c, .12, .04)
    creases(c, .35, .03, .014)
    c.seam(c.b - .010, c.a)
    strap = c.box(c.a.max() * .02, c.a.max() * .52, .012, .034)
    c.lift(strap, .002)
    c.shade(strap, 1.35)


def paint_glove_finger(c):
    grain(c, .10)
    cloud(c, .12, .03)
    c.shade(c.line(c.a - c.a.max() * .5, .0014), .6)
    c.shade(c.line(c.b - c.b.max() + .004, .0020), 1.7)


# Canvas: the rig, the backpack, the straps.

def canvas(c, rubbed=.35):
    c.shade((np.mod(c.a, .0036) < .0015) * 1.0, .94)
    c.shade((np.mod(c.b, .0036) < .0015) * 1.0, .95)
    grain(c, .06)
    cloud(c, .16, .06)
    worn(c, .0035, rubbed)


def bar(c, a, b, wide, tall):
    """A short strap sewn on."""
    mask = c.box(a - wide / 2, a + wide / 2, b - tall / 2, b + tall / 2)
    c.lift(mask, .0020)
    c.shade(mask, .86)
    rim = np.maximum(np.abs(c.a - a) - wide / 2 + .003, np.abs(c.b - b) - tall / 2 + .003)
    c.shade(c.line(rim, .0012) * (np.mod(c.a + c.b, .0056) < .0036), 1.45)


def paint_rig_band(c):
    canvas(c)
    for row in (290, 308, 326):
        d = (c.row - row) * SCALE
        c.lift(c.line(d, .026), .0018)
        c.shade(c.line(d, .026), 1.08)
        c.shade(c.line(np.mod(c.a, .040) - .020, .003) * c.line(d, .022), .70)


def paint_rig_pouch(c):
    canvas(c)
    creases(c, .3)
    sewn(c, .005)
    bar(c, 0, -c.half[1] * .35, .024, c.half[1] * .8)
    c.shade(c.inside(-c.from_edge() - .008) * c.line(-c.from_edge() - .016, .003), .65)
    dust(c, np.clip(-c.b / c.half[1], 0, 1) * .25)


def paint_rig_lid(c):
    canvas(c, .5)
    creases(c, .25)
    sewn(c, .005)
    bar(c, 0, -c.half[1] * .55, .024, c.half[1] * .9)


def paint_tab(c):
    canvas(c, .3)
    c.shade(everywhere(c), .85)
    snap = np.hypot(c.a, c.b + c.half[1] * .35)
    c.paint(c.inside(.0050 - snap), (.16, .15, .14))
    c.shade(c.line(snap - .0036, .0012), 1.9)


def paint_webbing(c):
    paint_strap(c)
    c.shade(c.line(c.edge - .0045, .0014) * (np.mod(c.a + c.b, .0056) < .0036), 1.4)
    cloud(c, .14, .04)


def paint_cartridge(c):
    t = c.b / c.b.max()
    c.shade(.5 + .5 * np.sin(c.a / c.a.max() * 4 * math.pi), 1.25)
    c.paint(c.inside((t - .70) * c.b.max()), (.55, .31, .19))
    c.shade(c.line((t - .70) * c.b.max(), .0016), .5)
    c.shade(c.line(c.b - .003, .0016), .5)
    grain(c, .08)


def paint_pack(c):
    canvas(c)
    creases(c, .5)
    wall = -c.from_edge()
    c.shade(c.line(wall - .034, .010), .55)  # the zip round the main bag
    c.shade(c.line(wall - .034, .003) * (np.mod(c.a + c.b, .005) < .0025), 2.2)
    c.seam(wall - .046, c.a + c.b)
    c.seam(wall - .022, c.a + c.b)
    c.seam(wall + .006, c.a + c.b)
    dust(c, np.clip(-c.b / c.half[1], 0, 1) * .35)


def paint_pack_pocket(c):
    canvas(c)
    creases(c, .35)
    sewn(c, .006)
    top = c.half[1] * .55
    c.shade(c.line(c.b - top, .008) * c.inside(c.half[0] * .86 - np.abs(c.a)), .50)
    c.shade(c.line(c.b - top, .0026) * (np.mod(c.a, .005) < .0025) * c.inside(c.half[0] * .84 - np.abs(c.a)), 2.4)
    rows = c.inside(top - .016 - c.b) * c.inside(c.b + c.half[1] * .82) * c.inside(c.half[0] * .82 - np.abs(c.a))
    webbing(c, rows, .036, .024, top - .016)
    dust(c, np.clip(-c.b / c.half[1], 0, 1) * .25)


def paint_canvas_pouch(c):
    canvas(c)
    sewn(c, .005)


def paint_bottle(c):
    cloud(c, .12, .04)
    grain(c, .06)
    cap = c.inside((350.5 - c.row) * SCALE)
    c.paint(cap, (.12, .12, .115))
    c.shade(cap * (np.mod(c.a, .006) < .003), .65)
    for row in (361, 384):
        d = (c.row - row) * SCALE
        c.lift(c.line(d, .016), .002)
        c.paint(c.line(d, .016), COLOURS["rig"])
        c.shade(c.line(np.abs(d) - .006, .0012) * (np.mod(c.a, .0056) < .0036), 1.4)


def paint_radio(c):
    paint_black(c)
    w, h = c.half
    c.shade(c.line(c.from_edge() - .0035, .0014), .55)
    screen = c.box(-w * .62, w * .62, h * .35, h * .72)
    c.paint(screen, (.20, .235, .19))
    c.shade(c.line(np.maximum(np.abs(c.a) - w * .62, np.abs(c.b - h * .535) - h * .185), .0016), .5)
    holes = np.hypot(np.mod(c.a, .0050) - .0025, np.mod(c.b, .0050) - .0025)
    c.shade(c.box(-w * .6, w * .6, -h * .75, h * .1) * c.inside(.0016 - holes), .35)
    c.shade(c.inside(-c.from_edge() - .006) * c.box(-w * 2, w * 2, -h * .3, h * .3), 1.35)


def paint_shaft_boot(c):
    cloud(c, .20, .04)
    grain(c, .10, .0022)
    creases(c, .35 + .8 * bump(c.row, 668, 10), .05, .016)
    x, y, yaw = c.ahead + 6, c.side - 61, math.radians(16)
    ahead = x * math.cos(yaw) + y * math.sin(yaw)
    side = -x * math.sin(yaw) + y * math.cos(yaw) + np.interp(c.row, [652, 675], [2.5, 0]) + 3 * np.clip(ahead / 74, 0, 1) ** 2
    toe = (ahead - 50 + .02 * side**2) * SCALE
    c.seam(-toe, side * SCALE, True)
    c.shade(c.inside(toe), 1.10)
    heel = (-ahead - 6 - (c.row - 690) * .30) * SCALE
    c.seam(np.where(c.row > 655, -heel, 1), c.row * SCALE, True)
    c.shade(c.inside(heel) * (c.row > 655), .88)
    c.seam(np.where(ahead < 8, (c.row - 655) * SCALE, 1), side * SCALE, True)
    # The tongue with its laces, from the top of the shaft down to the toe cap.
    front = ahead > np.interp(c.row, [627, 675, 690, 706], [8, 10, 14, 60])
    tongue = front * (ahead < 47) * c.inside((7.5 - np.abs(side)) * SCALE)
    c.shade(tongue, .70)
    c.seam(np.where(front & (ahead < 47), (np.abs(side) - 11.5) * SCALE, 1), c.b)
    along = np.where(c.row < 680, c.row, 680 + (ahead - 24) * .9)
    zig = np.mod(along + np.abs(side) * .30, 6.4) - 3.2
    lace = front * (ahead < 47) * c.inside((9 - np.abs(side)) * SCALE) * c.line(zig * SCALE, .0058)
    c.lift(lace, .003)
    c.paint(lace, (.19, .14, .10))
    eyelet = np.hypot(zig, np.abs(side) - 9.3) * SCALE
    c.paint(front * (ahead < 47) * c.inside(.0042 - eyelet), (.42, .37, .27))
    c.paint(front * (ahead < 47) * c.inside(.0020 - eyelet), (.08, .07, .06))
    c.shade(np.clip((layered(c.p / .018, 29) - .58) * 7, 0, 1), 1.25)
    c.paint(np.clip((c.row - 680) / 36, 0, 1) * .60 * layered(c.p / .03, 99), (.50, .42, .31))
    c.shade(c.line((c.row - 707) * SCALE, .003), .55)


def paint_lace(c):
    grain(c, .1)


PAINTERS = {
    "jacket": paint_jacket, "sleeve": paint_sleeve, "sleeve pocket": paint_cloth_pocket, "chest pocket": paint_cloth_pocket,
    "jacket flap": paint_cloth_flap, "collar": paint_collar, "lining": paint_lining, "waist": paint_waist, "leg": paint_leg,
    "pocket": paint_cloth_pocket, "flap": paint_cloth_flap, "hood": paint_hood, "hood back": paint_hood_back, "string": paint_lace,
    "head scarf": paint_head_scarf, "mask": paint_scarf, "scarf roll": paint_scarf, "knot": paint_scarf, "end": paint_scarf_end, "band": paint_band,
    "face": paint_face, "finger tip": paint_fingertip, "palm": paint_glove, "finger": paint_glove_finger, "knuckles": paint_knuckles,
    "rig band": paint_rig_band, "magazine pouch": paint_rig_pouch, "pouch": paint_rig_pouch, "lid": paint_rig_lid, "tab": paint_tab,
    "shoulder strap": paint_webbing, "thigh strap": paint_webbing, "strap": paint_webbing, "thin strap": paint_webbing, "cartridge belt": paint_webbing,
    "cartridge": paint_cartridge, "belt": paint_belt, "holster": paint_canvas_pouch, "grip": paint_grip, "pack": paint_pack,
    "pack pocket": paint_pack_pocket, "side pocket": paint_canvas_pouch, "bottle": paint_bottle, "radio": paint_radio, "boot": paint_shaft_boot,
    "lace": paint_lace, "sole": paint_sole, "sole cap": paint_sole_cap,
}
DENSITY = {"face": 2.6, "finger tip": 1.3, "lining": .25, "jacket": .95, "sole cap": .5, "head scarf": 1.1, "mask": 1.1, "radio": 1.4}


def painters(mesh):
    """For every island its painter, which starts with the plain colour of the part."""
    def ready(name, kind):
        painter = PAINTERS.get(name) or PAINTERS.get(name.removesuffix(" cap")) or (paint_black if kind in ("black", "metal") else paint_webbing)
        if name.endswith(" cap") and name not in PAINTERS:
            painter = grain  # the end of a tube has no length to go by

        def work(c):
            c.colour[:] = COLOURS.get(name, COLOURS[kind])
            c.ahead, c.side, c.row = c.ahead / STRETCH, c.side / STRETCH, GROUND_ROW - (GROUND_ROW - c.row) / STRETCH
            painter(c)
        return work
    return {f[2]["name"]: ready(f[2]["name"], f[2]["kind"]) for f in mesh.faces}


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    mesh = raider()
    obj = build("Raider", mesh, "--no-ao" not in sys.argv, painters(mesh), DENSITY)
    export(obj, os.path.join(os.path.dirname(os.path.abspath(__file__)), "raider.glb"))


if __name__ == "__main__":
    main()
