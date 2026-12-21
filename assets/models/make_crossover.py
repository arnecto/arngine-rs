"""Builds a compact five-door crossover and writes crossover.blend and crossover.glb next to
this file.

Run: blender --background --factory-startup --python assets/models/make_crossover.py

It is built the same way as make_sedan.py, from which it takes its method and most of its
helpers, and follows the conventions of crates/engine/src/car_model.rs: the car frame is +x
forward, +y up, +z right with the origin at the body centre (the same height above the wheels
as the sedan's, so the wheels and their constants are unchanged), parts are separate nodes,
and the outer surface of all body parts is one closed surface when welded by position. Under
the hood, the tailgate and the bumpers, the body carries a sunk "Inner" copy of the part; under
the doors it carries frames (jambs and B pillars), so that a missing door leaves an open
doorway. Each door has a card on its inner side, and the cabin, with a luggage area behind the
rear seats, is the rigid node "Interior". The underside is the nodes "Underbody",
"RunningGear" and "Caliper_*", the engine bay the nodes "EngineBay" and "Engine".

The shape is its own: a short nose with a tall, blunt front, a high beltline, a tall
greenhouse with three side windows and a long roof with roof rails, a near-vertical tailgate
hinged at its top edge (the node "Trunk", the name the engine uses for the boot lid), and
dark cladding on the sills, round the wheel arches and on the lower bumpers. The wheels are
the sedan's (radius 0.32 m, axles at +1.397 and -1.308 m, track 1.55 m); the raised ride
height shows in the body: a floor 6 cm higher, tall sills and a taller body side.

The body is a box grid: columns along the car, rows up the side, and the same number of
cells across the roof, the floor and the two end faces. Each row is a feature line given by
curves over x (heights and half widths below, in metres above the ground). Columns may bend
(per row) so that they follow door edges and window bases. The cells are about 4 cm, so that
dents have enough points to crease smoothly; borders between zones are given as positions,
not as cell numbers, so that the density can change without moving them.

The body is not one node: it is split into its sheet-metal panels, the nodes "Body_Front",
"Body_Rear", "Body_Roof", "Body_Side_L", "Body_Side_R" and "Body_Floor" (`split_body`), by
the bands of crates/engine/src/car_type.rs, so that the engine reads each face's panel from
its node. The triangles, their corners and normals are those of the whole body.
"""

import bisect
import math
import os
import struct

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree

# The wheels and their mountings are the sedan's (crates/engine/src/vehicle.rs).
FRONT_AXLE, REAR_AXLE = 1.397, -1.308  # wheelbase 2.705
WHEEL_RADIUS, WHEEL_WIDTH, WHEEL_Z = 0.32, 0.22, 0.775
RIM_RADIUS = 0.232
ARCH_RADIUS = 0.385
ARCH_BLEND = 0.12  # length over which the shape of the body side changes into an arch (m)
GROUND = 0.845  # y = height - GROUND, so the wheel centres are at y = -0.525 as for the sedan
FLOOR_LIFT = 0.06  # the floor and what hangs under it stand this much higher than the sedan's
INNER_DEPTH, INNER_EDGE = 0.05, 0.012
CELL = 0.044  # spacing of the columns along the car (m)
ARCH_CELLS = (26, 13)  # columns round a wheel arch: the front one, each half of the rear one
CLADDING = 0.085  # width of the dark band round the wheel arches (m)


def spaced(stops, counts):
    """Values from stop to stop, each interval divided into its count of equal cells."""
    result = [stops[0]]
    for a, b, count in zip(stops, stops[1:], counts):
        result += [a + (b - a) * n / count for n in range(1, count + 1)]
    return result


# Positions across the roof, floor and end faces: s = z / half width, from -1 to 1. The stops
# are the borders of the zones: number plate recess, lamps and fenders, tailgate gap.
HALF_ACROSS = spaced((0.0, 0.375, 0.75, 0.875, 1.0), (5, 5, 2, 2))
ACROSS_S = [-s for s in HALF_ACROSS[:0:-1]] + HALF_ACROSS
ACROSS = len(HALF_ACROSS) - 1  # cells on each side of the centre line
RAIL = 0.875  # the windscreen and the tailgate end here
REAR_GLASS = 0.75  # the rear window ends here, inside the tailgate
# The rows between level lines n and n + 1, as fractions of the way. The window frame is
# the top part of level 5 (above GLASS_TOP).
GLASS_TOP = 0.82
ROWS = {1: spaced((0, 1), (3,)), 2: spaced((0, 1), (6,)), 3: spaced((0, 1), (10,)),
        4: spaced((0, 1), (3,)), 5: spaced((0, GLASS_TOP, 1), (9, 2))}
# The end faces rise towards the roof by row; this weighs the levels.
END_WEIGHTS = {1: 1, 2: 3, 3: 4, 4: 2, 5: 6}
BULGE = {1: 0.0, 2: 0.006, 3: -0.005, 4: 0.003, 5: 0.013}


def curve(points):
    """Monotone cubic interpolation through (x, value) points, clamped at the ends."""
    points = sorted(points)
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    slopes = [(ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]) for i in range(len(xs) - 1)]
    tangents = [slopes[0]]
    for a, b in zip(slopes, slopes[1:]):
        tangents.append(0.0 if a * b <= 0 else 2 * a * b / (a + b))
    tangents.append(slopes[-1])

    def at(x):
        if x <= xs[0]:
            return ys[0]
        if x >= xs[-1]:
            return ys[-1]
        i = bisect.bisect_right(xs, x) - 1
        h = xs[i + 1] - xs[i]
        t = (x - xs[i]) / h
        return ((2 * t**3 - 3 * t**2 + 1) * ys[i] + (t**3 - 2 * t**2 + t) * h * tangents[i]
                + (-2 * t**3 + 3 * t**2) * ys[i + 1] + (t**3 - t**2) * h * tangents[i + 1])

    return at


# Heights of the level lines: 1 floor edge, 2 sill top (top of the cladding), 3 mid door
# (top of the bumpers at the ends), 4 shoulder, 5 window base (hood edge at the front, base of
# the rear window at the tail), 6 roof rail, 7 centre line.
H1 = curve([(-2.25, .34), (-2.15, .315), (-1.9, .275), (0, .26), (1.9, .265), (2.15, .29), (2.25, .31)])
H2 = curve([(-2.25, .44), (-2.1, .43), (-1.7, .41), (0, .40), (1.8, .405), (2.12, .42), (2.25, .43)])
H3 = curve([(-2.25, .72), (-2.1, .72), (-1.75, .66), (0, .62), (1.75, .635), (2.12, .655), (2.25, .66)])
H4 = curve([(-2.25, .985), (-2.12, .995), (-1.9, 1.03), (-1.5, 1.045), (-1.0, 1.04), (0, 1.01),
            (1.0, .985), (1.4, .955), (1.8, .905), (2.1, .87), (2.25, .86)])
H5 = curve([(-2.25, 1.12), (-2.15, 1.13), (-1.9, 1.16), (-1.5, 1.175), (-1.0, 1.17), (0, 1.145),
            (.8, 1.115), (1.0, 1.10), (1.15, 1.08), (1.4, 1.035), (1.7, .985), (2.0, .935),
            (2.15, .91), (2.25, .90)])
H6 = curve([(-2.25, 1.52), (-2.1, 1.54), (-1.9, 1.555), (-1.6, 1.565), (-1.0, 1.57), (0, 1.565),
            (.14, 1.56), (.35, 1.505), (.6, 1.40), (.8, 1.29), (.97, 1.17), (1.15, 1.14),
            (1.4, 1.11), (1.8, 1.075), (2.1, 1.03), (2.25, 1.005)])
H7 = curve([(-2.25, 1.585), (-2.15, 1.615), (-2.0, 1.637), (-1.6, 1.655), (-1.0, 1.664), (-.2, 1.665),
            (.1, 1.66), (.27, 1.64), (.45, 1.59), (.7, 1.48), (.95, 1.33), (1.1, 1.22),
            (1.15, 1.165), (1.3, 1.155), (1.6, 1.14), (1.9, 1.11), (2.1, 1.07), (2.2, 1.04),
            (2.25, 1.02)])
# Half widths: the body side, the window base and the roof rail.
WIDTH = curve([(-2.27, .66), (-2.22, .73), (-2.12, .80), (-1.9, .865), (-1.6, .895), (-1.0, .905),
               (1.0, .905), (1.6, .895), (1.9, .875), (2.05, .85), (2.18, .80), (2.27, .73), (2.31, .68)])
W5 = curve([(-2.25, .70), (-2.0, .795), (-1.6, .83), (-1.0, .84), (1.0, .835), (1.6, .81),
            (1.9, .79), (2.1, .745), (2.25, .70)])
W6 = curve([(-2.25, .60), (-2.05, .655), (-1.6, .695), (-1.0, .70), (.1, .70), (.5, .735),
            (.9, .775), (1.1, .785), (1.4, .77), (1.8, .735), (2.1, .68), (2.25, .64)])
# x of the two end faces by height: a tall, blunt front and a tailgate that leans forward a
# little above the window base.
NOSE_X = curve([(.30, 2.255), (.40, 2.285), (.50, 2.30), (.70, 2.30), (.85, 2.293), (.93, 2.28),
                (.98, 2.258), (1.02, 2.228), (1.05, 2.198), (1.07, 2.17)])
TAIL_X = curve([(.33, -2.18), (.45, -2.235), (.60, -2.252), (.70, -2.25), (.74, -2.225),
                (.85, -2.215), (1.0, -2.205), (1.13, -2.185), (1.35, -2.14), (1.55, -2.095),
                (1.66, -2.07)])
NOSE_ROUND, TAIL_ROUND = 0.10, 0.08  # how far the end faces curve back towards the sides


# The columns behind TAIL_SQUEEZE are pressed together, where needed, so that the last one
# before the tail stays TAIL_CORNER ahead of the edge of the tail face: the corner is
# rounded and no column sticks out behind the edge as a ridge.
TAIL_SQUEEZE, TAIL_CORNER = -1.90, 0.034
# The same at the nose, which is rounded more than the sedan's at its top.
NOSE_SQUEEZE, NOSE_CORNER = 1.95, 0.03


def arch(x):
    """Height of the wheel arch opening at x, or zero."""
    for axle in (FRONT_AXLE, REAR_AXLE):
        dx = abs(x - axle)
        if dx <= ARCH_RADIUS + 1e-6:
            return WHEEL_RADIUS + math.sqrt(max(ARCH_RADIUS**2 - dx**2, 0.0))
    return 0.0


def smooth_step(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3 - 2 * t)


def arch_weight(x):
    """1 over a wheel arch, fading to 0 over ARCH_BLEND beyond its ends."""
    dx = min(abs(x - FRONT_AXLE), abs(x - REAR_AXLE))
    return smooth_step((ARCH_RADIUS + ARCH_BLEND - dx) / ARCH_BLEND)


def section(x):
    """The level lines 1..6 at station x: {level: (height, half width)}."""
    h1, h2, h3, h4 = H1(x), H2(x), H3(x), H4(x)
    opening = arch(x)
    if opening:
        h1 = max(h1, opening)
        h2 = max(h2, h1 + 0.03)
    # Over the arches the body side stays nearly flat down to the edge of the opening. The
    # changes fade in, so that no crease or step shows at the ends of an arch.
    flare = arch_weight(x)
    if flare:
        # The mid door line makes room for the arch with a soft maximum, without a kink.
        room, k = h2 + 0.35 * (h4 - h2), 0.08
        t = min(max(0.5 + 0.5 * (h3 - room) / k, 0.0), 1.0)
        soft = h3 * t + room * (1 - t) + k * t * (1 - t)
        h3 = min(h3 + (soft - h3) * flare, h4 - 0.02)
    w = WIDTH(x)
    low, sill = 0.935 + 0.045 * flare, 0.972 + 0.018 * flare
    return {1: (h1, w * low), 2: (h2, w * sill), 3: (h3, w),
            4: (h4, w * 0.987), 5: (H5(x), min(W5(x), w * 0.97)), 6: (H6(x), W6(x))}


def side_point(x, level, u):
    """(height, half width) at fraction u of the way from a level line to the next."""
    lines = section(x)
    (h0, w0), (h1, w1) = lines[level], lines[level + 1]
    return h0 + (h1 - h0) * u, w0 + (w1 - w0) * u + BULGE[level] * 4 * u * (1 - u)


def surface_z(x, height):
    """Half width of the body side at a height."""
    lines = section(x)
    for level in range(1, 6):
        if height <= lines[level + 1][0]:
            span = lines[level + 1][0] - lines[level][0]
            return side_point(x, level, max(height - lines[level][0], 0.0) / max(span, 1e-6))[1]
    return lines[6][1]


def top_height(x, s):
    """Height of the roof or hood at s = z / half width of the rail, in -1..1."""
    return H7(x) - (H7(x) - H6(x)) * abs(s) ** 2.4


# Columns, from the nose to the tail. Each key is x at the level lines
# (floor and sill, mid door, shoulder, window base, roof rail, centre line).
def straight(x):
    return (x,) * 6


def keys():
    """The key columns: (name, x per level, arch fractions). The fractions space the low
    rows of the columns since the previous key, so that they follow a wheel arch."""
    front, rear = ARCH_CELLS

    # Cosine spacing keeps the arch round where it is steep; mixed with even spacing, so that
    # no column is narrower than a panel gap.
    def even(fractions):
        return [(f + n / (len(fractions) - 1)) / 2 for n, f in enumerate(fractions)]

    front_arch = even([(1 - math.cos(math.pi * n / front)) / 2 for n in range(front + 1)])
    front_a, front_b = FRONT_AXLE + ARCH_RADIUS, FRONT_AXLE - ARCH_RADIUS
    rear_a, rear_b = REAR_AXLE + ARCH_RADIUS, REAR_AXLE - ARCH_RADIUS
    cowl = (.94, .945, .95, .94, .97, 1.15)
    wind_top = (.24, .23, .22, .21, .14, .27)

    def between(a, b, t):
        return tuple(p + (q - p) * t for p, q in zip(a, b))

    return [
        ("nose", straight(2.20), None),
        ("end_f", straight(2.12), None),
        ("pre_f", straight(front_a + 0.015), None),
        ("arch_f0", straight(front_a), None),
        ("arch_f1", (front_b, front_b, front_b + .005, front_b + .02, front_b + .05, front_b + .25), front_arch),
        ("post_f", (front_b - .02, front_b - .02, front_b - .015, front_b - .02, front_b + .025, 1.215), None),
        ("cowl", cowl, None),
        ("a_post", between(cowl, wind_top, 1 / 12), None),  # the rear edge of the A pillar
        ("wind_top", wind_top, None),
        ("b_front", (-.13, -.14, -.15, -.16, -.16, -.17), None),
        ("b_rear", (-.22, -.23, -.24, -.25, -.25, -.26), None),
        ("door_r", (-.79, -.875, -1.14, -1.15, -1.13, -1.21), None),
        ("c_rear", (-.85, -.90, -1.20, -1.235, -1.215, -1.29), None),  # the quarter window starts
        ("arch_r0", (rear_a, rear_a, -1.28, -1.31, -1.29, -1.37), None),
        ("rear_mid", (REAR_AXLE, REAR_AXLE, -1.55, -1.58, -1.56, -1.64),
         even([1 - math.cos(math.pi * n / (2 * rear)) for n in range(rear + 1)])),
        ("arch_r1", (rear_b, rear_b, -1.80, -1.83, -1.80, -1.86),
         even([math.sin(math.pi * n / (2 * rear)) for n in range(rear + 1)])),
        ("post_r", (rear_b - .02, rear_b - .02, -1.825, -1.855, -1.82, -1.88), None),
        ("q_end", (-1.86, -1.87, -1.98, -2.00, -1.955, -1.95), None),  # the quarter window ends
        ("end_r", (-2.115, -2.115, -2.115, -2.095, -2.025, -2.015), None),  # the tailgate's top lip
        ("tail", (-2.185, -2.185, -2.185, -2.165, -2.085, -2.075), None),
    ]


def columns():
    """All columns as x per level, and the column index of every key."""
    result, index = [], {}
    previous = None
    for name, values, fractions in keys():
        if previous is None:
            result.append(values)
        else:
            if fractions is None:
                span = max(abs(a - b) for a, b in zip(values, previous))
                count = max(1, math.ceil(span / CELL - 0.15))
                steps = [(n / count, n / count) for n in range(1, count + 1)]
            else:
                # Arch columns: the low rows follow the circle, the high rows stay even.
                count = len(fractions) - 1
                steps = [(fractions[n], n / count) for n in range(1, count + 1)]
            for low, high in steps:
                result.append(tuple(a + (b - a) * (low if level < 2 else high)
                                    for level, (a, b) in enumerate(zip(previous, values))))
        index[name] = len(result) - 1
        previous = values
    return result, index


# The rear shut line of the rear doors: x by height. It runs down from the C pillar, round the
# front of the cladding of the rear wheel arch, and into the sill.
REAR_SHUT = curve([(.40, -.80), (.50, -.82), (.58, -.85), (.66, -.905), (.74, -.99), (.82, -1.075),
                   (.90, -1.12), (1.00, -1.14), (1.15, -1.15), (1.40, -1.14), (1.56, -1.13)])
SHUT_CLEARANCE = 0.008  # how far behind the line the next columns stay, each (m)


# Positions of level lines in a column tuple.
LEVEL_SLOT = {1: 0, 2: 0, 3: 1, 4: 2, 5: 3, 6: 4}


class Grid:
    """Points of the body surface, one per place, and its quads."""

    def __init__(self):
        self.columns, self.key = columns()
        self.rows = [(1, 0.0)]
        for level, fractions in ROWS.items():
            self.rows += [(level, u) for u in fractions[1:]]
        self.points, self.index, self.faces = [], {}, []

    def along_shut_line(self, i, level, u, x, height):
        """x of a flank point near the rear shut line, which keeps its height. The door's
        rear column lies on the line, the columns ahead fan out to it and those behind are
        held clear of it, so that no cell folds over between the line and the wheel arch."""
        before, at, after = (self.key[name] for name in ("b_rear", "door_r", "arch_r0"))
        if level < 2 or i <= before:
            return x
        if i > at:
            # Less room for each column past the arch column, but never none: cells keep a width.
            clear = SHUT_CLEARANCE * (min(i - at, after - at) + 0.4 * max(i - after, 0))
            return min(x, REAR_SHUT(height) - clear)
        line = self.columns[at]
        start = line[LEVEL_SLOT[level]]
        straight_x = start + (line[LEVEL_SLOT[level + 1]] - start) * u
        on_line = REAR_SHUT(side_point(straight_x, level, u)[0])
        if i == at:
            return on_line
        return x + (on_line - straight_x) * (i - before) / (at - before)

    def behind_tail_corner(self, i, x, height):
        """x of a point of column i, moved ahead where the tail corner needs room."""
        if self.is_end(i) or x >= TAIL_SQUEEZE:
            return x
        edge = TAIL_X(height) + TAIL_ROUND + TAIL_CORNER
        scale = min((TAIL_SQUEEZE - edge) / (TAIL_SQUEEZE - self.columns[-2][0]), 1.0)
        return TAIL_SQUEEZE + (x - TAIL_SQUEEZE) * scale

    def before_nose_corner(self, i, x, height):
        """x of a point of column i, moved back where the nose corner needs room."""
        if self.is_end(i) or x <= NOSE_SQUEEZE:
            return x
        edge = NOSE_X(height) - NOSE_ROUND - NOSE_CORNER
        scale = min((edge - NOSE_SQUEEZE) / (self.columns[1][0] - NOSE_SQUEEZE), 1.0)
        return NOSE_SQUEEZE + (x - NOSE_SQUEEZE) * scale

    def vertex(self, key, position):
        if key not in self.index:
            self.index[key] = len(self.points)
            self.points.append(Vector(position()))
        return self.index[key]

    def is_end(self, i):
        return i in (0, len(self.columns) - 1)

    def end_point(self, i, height, z, half):
        front = i == 0
        curve_x = NOSE_X if front else TAIL_X
        bend = -NOSE_ROUND if front else TAIL_ROUND
        x = curve_x(height) + bend * min(abs(z / half), 1.0) ** 3
        return (x, height, z)

    def side(self, i, side, j):
        """Point on the left (side -1) or right (side 1) flank; row 0..len(rows)-1."""
        def position():
            level, u = self.rows[j]
            if u == 1.0 and level < 5:
                level, u = level + 1, 0.0
            column = self.columns[i]
            a = column[LEVEL_SLOT[level]]
            x = a + (column[LEVEL_SLOT[level + 1]] - a) * u
            height, half = side_point(x, level, u)
            moved = self.along_shut_line(i, level, u, x, height)
            if moved != x:
                x, half = moved, surface_z(moved, height)
            if self.is_end(i):
                return self.end_point(i, height, side * half, half)
            ahead = self.behind_tail_corner(i, x, height)
            if ahead == x:
                ahead = self.before_nose_corner(i, x, height)
            if ahead != x:
                x, (height, half) = ahead, side_point(ahead, level, u)
            return (x, height, side * half)

        return self.vertex(("s", i, side, j), position)

    def top(self, i, k):
        """Point across the top, k = 0 (left rail) .. 2 * ACROSS (right rail)."""
        if k in (0, 2 * ACROSS):
            return self.side(i, -1 if k == 0 else 1, len(self.rows) - 1)

        def position():
            s = ACROSS_S[k]
            column = self.columns[i]
            x = column[5] + (column[4] - column[5]) * s * s
            height, half = top_height(x, s), W6(x)
            if self.is_end(i):
                return self.end_point(i, height, s * half, half)
            x += (self.behind_tail_corner(i, x, height) - x) * abs(s) ** 4
            x += (self.before_nose_corner(i, x, height) - x) * abs(s) ** 4
            return (x, height, s * half)

        return self.vertex(("t", i, k), position)

    def bottom(self, i, k):
        if k in (0, 2 * ACROSS):
            return self.side(i, -1 if k == 0 else 1, 0)

        def position():
            s = ACROSS_S[k]
            x = self.columns[i][0]
            height, half = section(x)[1]
            # The floor stays low between the wheel wells.
            rise = min(max((abs(s) - 0.625) / 0.125, 0.0), 1.0)
            height = H1(x) + (height - H1(x)) * rise
            if self.is_end(i):
                return self.end_point(i, height, s * half, half)
            x += (self.behind_tail_corner(i, x, height) - x) * abs(s) ** 4
            x += (self.before_nose_corner(i, x, height) - x) * abs(s) ** 4
            return (x, height, s * half)

        return self.vertex(("b", i, k), position)

    def end(self, i, k, j):
        """Point of an end face at cell position k across and row j."""
        last = len(self.rows) - 1
        if k in (0, 2 * ACROSS):
            return self.side(i, -1 if k == 0 else 1, j)
        if j == 0:
            return self.bottom(i, k)
        if j == last:
            return self.top(i, k)

        def position():
            s = ACROSS_S[k]
            level, u = self.rows[j]
            t = ((sum(END_WEIGHTS[n] for n in range(1, level)) + u * END_WEIGHTS[level])
                 / sum(END_WEIGHTS.values()))
            corner = self.points[self.side(i, 1, j)]
            height, half = corner.y, abs(corner.z)
            x = self.columns[i][0]
            lines = section(x)
            height += (top_height(x, s) - lines[6][0]) * t**3
            return self.end_point(i, height, s * half, half)

        return self.vertex(("e", i, k, j), position)


def classify_side(grid, i, side, j):
    """(part, look) of the flank quad between columns i, i+1 and rows j, j+1."""
    level, u = grid.rows[j + 1]
    key = grid.key
    letter = "R" if side > 0 else "L"
    part, look = "Body", "paint"
    if i < key["arch_f0"] and level <= 2:
        part = "Bumper_F"
    elif i >= key["post_r"] and level <= 2:
        part = "Bumper_R"
    elif i < key["cowl"] and level >= 2:
        part = "Fender_F" + letter
    elif key["cowl"] <= i < key["b_front"] and level >= 2:
        part = "Door_" + letter
    elif key["b_front"] <= i < key["door_r"] and level >= 2:
        part = "Door_R" + letter

    if level == 5 and u <= GLASS_TOP + 1e-6:
        if key["a_post"] <= i < key["b_front"]:
            look = "glass"
        elif key["b_front"] <= i < key["b_rear"]:
            look = "pillar"
        elif key["b_rear"] <= i < key["door_r"]:
            look = "glass"
        elif key["c_rear"] <= i < key["q_end"]:
            look = "quarter"
    # Dark cladding: the sills, and the lower half of the bumpers.
    lower_bumper = part.startswith("Bumper") and level == 2 and u <= 0.5 + 1e-6
    if level == 1 or lower_bumper:
        look = "trim"
    return part, look


def classify_top(grid, i, k):
    key = grid.key
    part, look = "Body", "paint"
    inner_k = abs(ACROSS_S[k] + ACROSS_S[k + 1]) / 2 < RAIL
    if key["end_f"] <= i < key["cowl"]:
        part = "Hood"
    elif i >= key["end_r"] and inner_k:
        # The tailgate reaches over the top edge by its lip; its hinge is at the lip's front.
        part = "Trunk"
    if key["cowl"] <= i < key["wind_top"] and inner_k:
        look = "glass"
    return part, look


def classify_end(grid, front, k, j):
    level, u = grid.rows[j + 1]
    across = abs(ACROSS_S[k] + ACROSS_S[k + 1]) / 2
    letter = "R" if k >= ACROSS else "L"
    part, look = "Body", "paint"
    if level <= 2:
        part = "Bumper_F" if front else "Bumper_R"
    elif front and across > 0.75:
        part = "Fender_F" + letter
    elif not front and across < RAIL:
        part = "Trunk"
        if level == 5 and u <= GLASS_TOP + 1e-6 and across < REAR_GLASS:
            look = "glass"
    # Lamps, grilles and intakes are separate pieces laid on the paint (`front_details`
    # and `rear_details`); the lower half of the bumpers is dark cladding.
    if level == 1 or (level == 2 and u <= 0.5 + 1e-6):
        look = "trim"
    return part, look


def body_surface():
    """The closed body surface: points and (corner indices, part, look)."""
    grid = Grid()
    count, last = len(grid.columns), len(grid.rows) - 1
    faces = []
    for i in range(count - 1):
        for side in (-1, 1):
            for j in range(last):
                quad = [grid.side(i, side, j), grid.side(i + 1, side, j),
                        grid.side(i + 1, side, j + 1), grid.side(i, side, j + 1)]
                faces.append((quad if side < 0 else quad[::-1], *classify_side(grid, i, side, j)))
        for k in range(2 * ACROSS):
            quad = [grid.top(i, k), grid.top(i + 1, k), grid.top(i + 1, k + 1), grid.top(i, k + 1)]
            faces.append((quad, *classify_top(grid, i, k)))
            quad = [grid.bottom(i, k), grid.bottom(i + 1, k), grid.bottom(i + 1, k + 1), grid.bottom(i, k + 1)]
            faces.append((quad[::-1], "Body", "under"))
    for i, front in ((0, True), (count - 1, False)):
        for k in range(2 * ACROSS):
            for j in range(last):
                quad = [grid.end(i, k, j), grid.end(i, k + 1, j),
                        grid.end(i, k + 1, j + 1), grid.end(i, k, j + 1)]
                faces.append((quad[::-1] if front else quad, *classify_end(grid, front, k, j)))
    points = grid.points
    # The recess for the number plate on the tailgate: deepest in the middle of level 3,
    # fading out sideways and towards the bumper and the lamps.
    for k in range(1, 2 * ACROSS):
        sideways = min(max((0.5 - abs(ACROSS_S[k])) / 0.125, 0.0), 1.0)
        for j, (level, u) in enumerate(grid.rows):
            if level == 3 and 0.1 < u < 0.9:
                depth = 1 - abs((u - 0.5) / 0.4)
                points[grid.end(count - 1, k, j)].x += 0.025 * sideways * min(2 * depth, 1.0)
    if signed_volume(points, [f[0] for f in faces]) < 0:
        faces = [(quad[::-1], part, look) for quad, part, look in faces]
    return points, faces


def signed_volume(points, polygons):
    total = 0.0
    for poly in polygons:
        for n in range(1, len(poly) - 1):
            total += points[poly[0]].dot(points[poly[n]].cross(points[poly[n + 1]])) / 6
    return total


def vertex_normals(points, faces):
    normals = [Vector() for _ in points]
    for quad, *_ in faces:
        p = [points[i] for i in quad]
        normal = (p[2] - p[0]).cross(p[3] - p[1])
        for index in quad:
            normals[index] += normal
    return [n.normalized() for n in normals]


LOOK_MATERIAL = {"paint": "Paint", "glass": "Glass", "quarter": "Glass", "pillar": "Trim",
                 "trim": "Trim", "under": "Trim", "chrome": "Chrome",
                 "headlight": "Headlight", "taillight": "Taillight"}
GROOVED = ("glass", "quarter", "headlight", "taillight")


def add_gaps(points, faces):
    """Cuts panel gaps and window seals: along a border between zones the shared vertices
    sink, each zone gets its own edge just inside, and a dark strip joins the two. The
    surface stays closed. Returns faces as (corners, part, material) and sharp edges."""
    normals = vertex_normals(points, faces)

    def zone(face):
        part, look = face[1], face[2]
        # The front fenders are not detachable and meet the body without a visible joint.
        if part.startswith("Fender"):
            part = "Body"
        return (part, look if look in GROOVED else "")

    edges = {}
    for number, face in enumerate(faces):
        quad = face[0]
        for n in range(4):
            edges[(quad[n], quad[(n + 1) % 4])] = number
    # A fan is a run of faces of one zone round a vertex. A zone may touch a vertex twice
    # (the body and a fender across the hood and door gaps), and each fan has its own lip.
    fans = {(i, number): number for number, face in enumerate(faces) for i in face[0]}

    def fan(v, number):
        while fans[(v, number)] != number:
            number = fans[(v, number)]
        return number

    for (a, b), number in edges.items():
        other = edges[(b, a)]
        if zone(faces[number]) == zone(faces[other]):
            for v in (a, b):
                fans[(v, fan(v, number))] = fan(v, other)
    borders, depth, width = [], {}, {}
    for (a, b), number in edges.items():
        face, other = faces[number], faces[edges[(b, a)]]
        if zone(face) == zone(other):
            continue
        borders.append((a, b, number))
        gap = zone(face)[0] != zone(other)[0]
        for v in (a, b):
            depth[v] = max(depth.get(v, 0.0), 0.006 if gap else 0.003)
            key = (v, fan(v, number))
            width[key] = max(width.get(key, 0.0), 0.0032 if gap else 0.008)
    around = {}
    for number, (quad, *_) in enumerate(faces):
        centre = sum((points[i] for i in quad), Vector()) / 4
        for i in quad:
            around.setdefault((i, fan(i, number)), []).append(centre)
    original = [p.copy() for p in points]
    lips = {}
    for (v, run), wide in width.items():
        inward = sum(around[(v, run)], Vector()) / len(around[(v, run)]) - original[v]
        inward -= normals[v] * inward.dot(normals[v])
        step = min(wide, 0.35 * inward.length)
        lips[(v, run)] = len(points)
        points.append(original[v] + inward.normalized() * step)
    for v, sink in depth.items():
        points[v] = original[v] - normals[v] * sink
    result = [([lips.get((i, fan(i, n)), i) for i in f[0]], f[1], LOOK_MATERIAL[f[2]])
              for n, f in enumerate(faces)]
    sharp = set()
    for a, b, number in borders:
        la, lb = lips[(a, fan(a, number))], lips[(b, fan(b, number))]
        result.append(([lb, la, a, b], faces[number][1], "Trim"))
        sharp.add(frozenset((la, lb)))
        sharp.add(frozenset((a, b)))
    return result, sharp


def inner_surfaces(points, faces):
    """A sunk copy of every removable part but the doors, as engine-frame polygons."""
    normals = vertex_normals(points, faces)
    owners = {}
    for quad, part, _ in faces:
        for i in quad:
            owners.setdefault(i, set()).add(part)
    result = []
    for quad, part, look in faces:
        if part == "Body" or part.startswith("Door") or look == "under":
            continue
        sunk = []
        for i in quad:
            inside = len(owners[i]) == 1
            sunk.append(points[i] - normals[i] * (INNER_DEPTH if inside else INNER_EDGE))
        result.append((sunk, "Inner"))
    return result


# Separate closed pieces: each returns a list of (polygon points, material).

def oriented(points, polygons):
    """Turns a closed piece outwards. `polygons` is a list of (indices, material)."""
    centre = sum(points, Vector()) / len(points)
    moved = [p - centre for p in points]
    flip = signed_volume(moved, [p for p, _ in polygons]) < 0
    return [([points[i] for i in (poly[::-1] if flip else poly)], material) for poly, material in polygons]


def tube(rings, materials, closed_ends=True):
    """A loft through rings of equal length; materials(ring, segment) names each quad."""
    n = len(rings[0])
    points = [Vector(p) for ring in rings for p in ring]
    polygons = []
    for r in range(len(rings) - 1):
        for s in range(n):
            a, b = r * n + s, r * n + (s + 1) % n
            polygons.append(([a, b, b + n, a + n], materials(r, s)))
    if closed_ends:
        polygons.append(([s for s in range(n)][::-1], materials(0, 0)))
        polygons.append(([(len(rings) - 1) * n + s for s in range(n)], materials(len(rings) - 2, 0)))
    return oriented(points, polygons)


def superellipse(a, b, segments, power):
    def bend(v):
        return math.copysign(abs(v) ** (2 / power), v)

    return [(a * bend(math.cos(2 * math.pi * s / segments)), b * bend(math.sin(2 * math.pi * s / segments)))
            for s in range(segments)]


def disc(centre, radius, depth, material, segments=20):
    """A short cylinder along x."""
    x, h, z = centre
    rings = [[(x + dx, h + radius * scale * math.sin(2 * math.pi * s / segments),
               z + radius * scale * math.cos(2 * math.pi * s / segments)) for s in range(segments)]
             for dx, scale in ((-depth / 2, 1.0), (depth / 2 - .004, 1.0), (depth / 2, .86))]
    return tube(rings, lambda r, s: material)


def handle(x, height, side):
    rings = []
    for offset, scale in ((-.095, .35), (-.08, .8), (-.04, 1.0), (.04, 1.0), (.08, .8), (.095, .35)):
        z = side * (surface_z(x + offset, height) + 0.004)
        rings.append([(x + offset, height + v * scale, z + side * u * scale)
                      for u, v in superellipse(.022, .019, 10, 2.6)])
    return tube(rings, lambda r, s: "Paint")


def mirror(side):
    """A tall housing on a stem from the front corner of the front door, below the window."""
    rings = []
    profile = ((.09, .25), (.082, .62), (.062, .86), (.028, 1.0), (-.022, 1.0), (-.058, .96), (-.066, .9))
    for dx, scale in profile:
        rings.append([(.80 + dx - .22 * abs(u), 1.215 + v * scale, side * (.925 + u * scale))
                      for u, v in superellipse(.105, .078, 16, 3.2)])
    housing = tube(rings, lambda r, s: "Trim" if s >= 10 or r == 0 else "Paint")
    glass = [[(x - .001, h, z) for x, h, z in rings[-1]],
             [(x - .006, 1.215 + (h - 1.215) * .9, side * .925 + (z - side * .925) * .9) for x, h, z in rings[-1]]]
    stem = []
    for z, hx, hh in ((surface_z(.82, 1.155) - .03, .055, .024), (.86, .04, .022)):
        stem.append([(.82 + u, 1.16 + (z > .84) * .03 + v, side * z) for u, v in superellipse(hx, hh, 8, 2.5)])
    return housing + tube(glass, lambda r, s: "Chrome") + tube(stem, lambda r, s: "Trim")


def wiper(z_from, z_to, x_from, x_to):
    rings = []
    for n in range(9):
        t = n / 8
        z = z_from + (z_to - z_from) * t
        x = x_from + (x_to - x_from) * t
        s = z / W6(x)
        h = top_height(x, s) + 0.012
        rings.append([(x + .011, h, z), (x, h + .012, z), (x - .011, h, z), (x, h - .012, z)])
    return tube(rings, lambda r, s: "Trim")


def tail_x(height, z):
    """x of the tail face at a height and z, as the body grid has it."""
    half = W5(-2.17) if height > H5(-2.17) else WIDTH(-2.17)
    return TAIL_X(height) + TAIL_ROUND * min(abs(z / half), 1.0) ** 3


def rear_wiper():
    """The tailgate's wiper, resting along the base of the rear window, with its pivot cap."""
    rings = []
    for n in range(9):
        z = .03 - .45 * n / 8
        h = H5(-2.17) + .045 + .012 * n / 8
        x = tail_x(h, z) - .012
        rings.append([(x - .006, h, z), (x, h + .01, z), (x + .006, h, z), (x, h - .01, z)])
    faces = tube(rings, lambda r, s: "Trim")
    h = H5(-2.17) + .045
    faces += disc((tail_x(h, 0.03) - .008, h, .03), .022, .026, "Trim", 16)
    return faces


def exhaust(z):
    def ring(x, r):
        return [(x, .30 + r * math.sin(a), z + r * math.cos(a)) for a in (2 * math.pi * s / 16 for s in range(16))]

    rings = [ring(-2.05, .036), ring(-2.215, .038), ring(-2.215, .028), ring(-2.17, .026)]
    return tube(rings, lambda r, s: "Trim" if r == 2 else "Chrome")


def roof_rail(side):
    """A rail along the roof edge: a flat oval bar that stands on the roof at its ends and in
    the middle."""
    z = side * .555

    def roof(x):
        return top_height(x, z / W6(x))

    front, rear, high = .06, -1.86, .072
    path = []
    count = 48
    for n in range(count + 1):
        x = front + (rear - front) * n / count
        ends = min(x - rear, front - x)
        lift = high * smooth_step(ends / .14)
        path.append((x, roof(x) + max(lift, .006), z))
    rings = []
    for n, (x, h, zz) in enumerate(path):
        before, after = path[max(n - 1, 0)], path[min(n + 1, count)]
        dx, dh = after[0] - before[0], after[1] - before[1]
        length = math.hypot(dx, dh)
        # Across the path in the (x, height) plane, and along z.
        nx, nh = -dh / length, dx / length
        rings.append([(x + nx * v, h + nh * v, zz + u) for u, v in superellipse(.017, .011, 12, 2.6)])
    faces = tube(rings, lambda r, s: "Trim")
    foot = -.90
    faces += pad((foot, roof(foot) + high * .5, z), (.05, high * .5 + .004, .016), "Trim", segments=12)
    return faces


def spoiler():
    """A short roof spoiler over the rear window, with the third brake lamp under it."""
    rings = []
    half = .60
    for n in range(13):
        z = -half + 2 * half * n / 12
        taper = 1.0 - .55 * (abs(z) / half) ** 6
        top = H6(-2.17) + .055 + .012 * (1 - (z / half) ** 2)
        x = tail_x(top - .02, z) + .01
        out = .075 * taper
        rings.append([(x, top, z), (x - out, top - .008, z), (x - out + .01, top - .026, z),
                      (x + .005, top - .034, z)])
    faces = tube(rings, lambda r, s: "Paint")
    top = H6(-2.17) + .067
    x = tail_x(top - .02, 0.0) + .01
    faces += box((x - .062, x - .05), (top - .04, top - .03), (-.13, .13), "Taillight")
    return faces


# The body surface before the panel gaps are cut: (points, faces, vertex normals).
SKIN = []


def clip(polygon, a, b, along="z"):
    """The part of a polygon of (position, normal) left of the line a -> b in (along, height)."""
    edge = b - a

    def inside(vertex):
        p = vertex[0]
        offset = Vector((getattr(p, along), p.y)) - a
        return edge.x * offset.y - edge.y * offset.x

    result = []
    for n, current in enumerate(polygon):
        following = polygon[(n + 1) % len(polygon)]
        here, there = inside(current), inside(following)
        if here >= 0:
            result.append(current)
        if (here >= 0) != (there >= 0):
            t = here / (here - there)
            result.append((current[0].lerp(following[0], t), current[1].lerp(following[1], t)))
    return result


def slab(front, corners, material, lift, stand=0.008):
    """A thin closed plate cut out of an end of the body surface, so that it follows the
    paint exactly. `corners` are (z, height) of a convex outline, anticlockwise as seen in
    the (z, height) plane; the plate stands `lift + stand` proud of the paint."""
    return plate(front, [corners], material, lift, stand)


def plate(front, regions, material, lift, stand, side=0):
    """One plate from several convex outlines that share edges but do not overlap. On an end
    face (`side` 0) the outlines are in (z, height); on a flank (`side` -1 or 1) they are in
    (x, height), and `front` is unused."""
    points, faces, normals = SKIN
    sign = 1.0 if front else -1.0
    along = "x" if side else "z"
    outlines = [[Vector(corner) for corner in corners] for corners in regions]
    verts, polys = [], []

    def weld(position, normal):
        # A wider merge would move the outline and make straight edges ragged.
        for number, (other, _) in enumerate(verts):
            if (other - position).length < 0.0004:
                return number
        verts.append((position, normal.normalized()))
        return len(verts) - 1

    for quad, *_ in faces:
        for corner in (quad[:3], (quad[0], quad[2], quad[3])):
            a, b, c = (points[i] for i in corner)
            facing = (b - a).cross(c - a)
            if facing.length < 1e-9:
                continue
            if side:
                if side * facing.normalized().z < 0.25:
                    continue
            elif sign * a.x < 1.5 or sign * facing.normalized().x < 0.12:
                continue
            for outline in outlines:
                polygon = [(points[i], normals[i]) for i in corner]
                for n, start in enumerate(outline):
                    end = outline[(n + 1) % len(outline)]
                    polygon = clip(polygon, start, end, along) if polygon else []
                poly = []
                for position, normal in polygon:
                    number = weld(position, normal)
                    if number not in poly:
                        poly.append(number)
                if len(poly) >= 3:
                    polys.append(poly)
    # Two faces on the same corners are a collapsed fold: neither belongs to the surface.
    seen = {}
    for poly in polys:
        seen.setdefault(frozenset(poly), []).append(poly)
    polys = [same[0] for same in seen.values() if len(same) == 1]
    layer = len(verts)
    solid = [position + normal * (lift + stand) for position, normal in verts]
    # Plates lie on each other: each needs a back of its own depth, or faces coincide.
    solid += [position - normal * (0.003 + 0.4 * lift) for position, normal in verts]
    edges = {(poly[n], poly[(n + 1) % len(poly)]) for poly in polys for n in range(len(poly))}
    result = []
    for poly in polys:
        result.append((poly, material))
        result.append(([n + layer for n in poly[::-1]], material))
    for a, b in edges:
        if (b, a) not in edges:
            result.append(([b, a, a + layer, b + layer], material))
    return oriented(solid, result)


def anticlockwise(corners):
    """A convex outline turned anticlockwise."""
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(corners, corners[1:] + corners[:1]))
    return corners if area > 0 else corners[::-1]


def arch_cladding(axle, side):
    """The dark band round a wheel arch: a strip that follows the body side, standing proud
    of the paint, with its inner edge just inside the opening."""
    count, stand, back = 40, .014, .003
    # The ends stop at the floor edge, so that the band does not hang below the sill.
    low, high = math.radians(-6), math.radians(186)
    radii = (ARCH_RADIUS - .008, ARCH_RADIUS + .5 * CLADDING, ARCH_RADIUS + CLADDING)
    rings = []
    for n in range(count + 1):
        t = low + (high - low) * n / count
        ring = []
        for depth in (stand, -back):
            for r in (radii if depth > 0 else radii[::-1]):
                x, h = axle + r * math.cos(t), WHEEL_RADIUS + r * math.sin(t)
                # The outer edge stands a little less proud, so the band is rounded.
                lift = depth * (.6 if r == radii[-1] and depth > 0 else 1.0)
                ring.append((x, h, side * (surface_z(x, h) + lift)))
        rings.append(ring)
    return tube(rings, lambda r, s: "Trim")


def mirrored(corners, side):
    """Corners given for the +z side, on either side, still anticlockwise."""
    if side > 0:
        return corners
    return tuple((-z, h) for z, h in reversed(corners))


def offset(corners, distance):
    """A convex anticlockwise outline with every edge moved outwards by `distance`."""
    points = [Vector(corner) for corner in corners]
    lines = []
    for n, start in enumerate(points):
        along = (points[(n + 1) % len(points)] - start).normalized()
        lines.append((start + Vector((along.y, -along.x)) * distance, along))
    result = []
    for n, (start, along) in enumerate(lines):
        other, before = lines[n - 1]
        step = (other - start).x * before.y - (other - start).y * before.x
        t = step / (along.x * before.y - along.y * before.x)
        result.append(tuple(start + along * t))
    return result


def bands(outer, inner, edges):
    """The strips between two outlines with matching corners, along the given edges."""
    count = len(outer)
    return [(outer[n], outer[(n + 1) % count], inner[(n + 1) % count], inner[n]) for n in edges]


def circle(z, height, radius, segments=20):
    return [(z + radius * math.cos(2 * math.pi * s / segments),
             height + radius * math.sin(2 * math.pi * s / segments)) for s in range(segments)]


def stadium(z, height, half_width, half_height, segments=10):
    """A convex outline of two half circles joined by straight sides."""
    r = half_height
    result = []
    for end, start in ((1, -math.pi / 2), (-1, math.pi / 2)):
        for n in range(segments + 1):
            a = start + math.pi * n / segments
            result.append((z + end * (half_width - r) + r * math.cos(a), height + r * math.sin(a)))
    return result


# Lamps lie almost flush: their layers differ by millimetres.
FLUSH = 0.0025
# A slim headlight that rises a little towards the corner of the car.
HEADLIGHT_OUTLINE = ((.47, .80), (.70, .815), (.752, .862), (.732, .932), (.49, .914), (.452, .852))


def headlight(side):
    """A dark lens flush with the nose, a thin chrome frame standing just proud of it, a
    light strip along its top edge and two projectors that stay below the frame."""
    def cut(regions, material, lift):
        return plate(True, [mirrored(region, side) for region in regions], material, lift, FLUSH)

    outline = HEADLIGHT_OUTLINE
    every = range(len(outline))
    lamp = cut([offset(outline, -.006)], "Headlight", 0.0)
    lamp += cut(bands(outline, offset(outline, -.008), every), "Chrome", .004)
    lamp += cut(bands(offset(outline, -.014), offset(outline, -.024), (2, 3)), "Taillight", .0012)
    for z, height, radius in ((.645, .858, .034), (.54, .85, .031)):
        rim = circle(z, height, radius)
        lamp += cut([circle(z, height, radius * .80)], "Trim", .0006)
        lamp += cut(bands(rim, circle(z, height, radius * .72), range(len(rim))), "Chrome", .0018)
        lamp += cut([circle(z, height, radius * .48)], "Glass", .0023)
    return lamp


def front_details(tree, pieces):
    bar = lambda half, low, high, material, lift: slab(
        True, ((-half, low), (half, low), (half, high), (-half, high)), material, lift)
    # Upper grille: a wide, flat hexagonal opening between the headlights with three slats, a
    # chrome bar along its top and a blank badge.
    outline = ((-.40, .69), (.40, .69), (.432, .76), (.405, .918), (-.405, .918), (-.432, .76))
    body = slab(True, outline, "Trim", .001, .004)
    body += plate(True, bands(outline, offset(outline, -.012), (2, 3, 4)), "Chrome", .006, .004)
    for height in (.725, .76, .795, .83, .865):
        half = .392 + .03 * (1 - abs(height - .76) / .16) - .022
        body += slab(True, ((-half, height - .005), (half, height - .005), (half, height + .005),
                            (-half, height + .005)), "Inner", .005, .004)
    body += slab(True, stadium(0.0, .885, .085, .026), "Chrome", .009, .004)
    body += slab(True, stadium(0.0, .885, .072, .016), "Trim", .0125, .004)
    pieces["Body"] = pieces.get("Body", []) + body
    # Lower intake with two bars, fog lamps in the corners and a bright skid strip.
    low = slab(True, ((-.48, .405), (.48, .405), (.54, .575), (-.54, .575)), "Trim", .001, .004)
    for h in (.45, .515):
        low += slab(True, ((-.47, h), (.47, h), (.47, h + .014), (-.47, h + .014)), "Inner", .004, .004)
    low += bar(.52, .335, .362, "Chrome", .006)
    for side in (-1, 1):
        rim = circle(side * .655, .49, .036)
        low += slab(True, circle(side * .655, .49, .046), "Inner", .002, .004)
        low += plate(True, bands(rim, circle(side * .655, .49, .028), range(len(rim))), "Chrome", .006, .004)
        low += slab(True, circle(side * .655, .49, .0285), "Headlight", .0045, .004)
    pieces["Bumper_F"] = low
    for letter, side in (("L", -1), ("R", 1)):
        pieces["Fender_F" + letter] = headlight(side)


def tailgate_gap():
    """The tailgate's side gap (the +z one) on the end face, the centre line of the groove in
    the paint: a lookup of z by height and the (height, z) points it runs through."""
    points, faces, _ = SKIN
    used = {part: {i for quad, owner, _ in faces if owner == part for i in quad}
            for part in ("Body", "Trunk")}
    line = sorted((points[i].y, points[i].z) for i in used["Body"] & used["Trunk"]
                  if points[i].x < -2.0 and points[i].z > 0 and .74 < points[i].y < 1.40)

    def at(height):
        for (h0, z0), (h1, z1) in zip(line, line[1:]):
            if h0 <= height <= h1 and h1 > h0:
                return z0 + (z1 - z0) * (height - h0) / (h1 - h0)
        raise RuntimeError(f"no tailgate gap at height {height}")

    return at, line


# The top and bottom edge of a whole tail lamp: height by z. The tailgate gap cuts across.
LAMP_TOP = curve([(.33, 1.068), (.38, 1.09), (.48, 1.10), (.60, 1.105), (.69, 1.10), (.72, 1.09),
                  (.738, 1.068)])
LAMP_BOTTOM = curve([(.33, 1.042), (.38, 1.02), (.48, 1.0), (.60, .982), (.69, .97), (.72, .978),
                     (.738, 1.0)])
LAMP_ENDS = (.33, .738)
LAMP_HEIGHTS = (.96, 1.11)
GAP_EDGE = .0031  # from the centre of the tailgate gap to a lamp's edge: where the paint ends (m)


def left_of(polygon, a, b):
    """The part of a (z, height) polygon left of the line a -> b."""
    flat = [(Vector((0.0, h, z)), Vector()) for z, h in polygon]
    return [(p.z, p.y) for p, _ in clip(flat, Vector(a), Vector(b))]


def lamp_regions(line, inner, inset, clearance, steps=6):
    """Convex pieces of the inner (tailgate) or outer part of the +z tail lamp, shrunk by
    `inset` except along the tailgate gap. There the edge runs `clearance` from the centre
    line of the gap, through the same points as the gap itself."""
    first, last = LAMP_ENDS[0] + inset, LAMP_ENDS[1] - inset
    side = -1 if inner else 1
    low, high = LAMP_HEIGHTS
    bends = [(h, z) for h, z in line if low - .05 < h < high + .05]
    result = []
    for n in range(steps * 2):
        a, b = (first + (last - first) * (1 - math.cos(math.pi * m / (steps * 2))) / 2 for m in (n, n + 1))
        strip = [(a, LAMP_BOTTOM(a) + inset), (b, LAMP_BOTTOM(b) + inset),
                 (b, LAMP_TOP(b) - inset), (a, LAMP_TOP(a) - inset)]
        # One band of heights for each straight run of the gap.
        for (h0, z0), (h1, z1) in zip(bends, bends[1:]):
            piece = left_of(strip, (0.0, h0), (1.0, h0))
            piece = left_of(piece, (1.0, h1), (0.0, h1))
            ends = (z0 + side * clearance, h0), (z1 + side * clearance, h1)
            piece = left_of(piece, *(ends if inner else ends[::-1]))
            if len(piece) >= 3:
                result.append(piece)
    return result


def rear_details(tree, pieces):
    bumper = slab(False, ((-.46, .372), (.46, .372), (.46, .398), (-.46, .398)), "Chrome", .006)
    lamps, outer = [], []
    _, line = tailgate_gap()
    for side in (-1, 1):
        bumper += slab(False, mirrored(((.56, .612), (.74, .616), (.74, .638), (.57, .634)), side),
                       "Taillight", .008)
        # Split by the tailgate gap: the outer piece stays on the body, the inner one is on
        # the tailgate. Their edges along the gap continue the edges of the groove in the paint.
        for target, inner in ((lamps, True), (outer, False)):
            frame = [mirrored(region, side) for region in lamp_regions(line, inner, 0.0, GAP_EDGE)]
            lens = [mirrored(region, side) for region in lamp_regions(line, inner, .005, GAP_EDGE + .0002)]
            target += plate(False, frame, "Trim", 0.0, FLUSH)
            target += plate(False, lens, "Taillight", .0015, FLUSH)
    pieces["Bumper_R"] = bumper
    pieces["Body"] += outer
    # A chrome strip across the tailgate between the lamps, and the number plate field.
    lamps += slab(False, ((-.332, 1.050), (.332, 1.050), (.332, 1.061), (-.332, 1.061)), "Chrome", .003, FLUSH)
    lamps += slab(False, ((-.26, .785), (.26, .785), (.26, .925), (-.26, .925)), "Paint", .008)
    pieces["Trunk"] = lamps + rear_wiper() + spoiler()


def details(points, faces):
    """Extra pieces per node, placed on the body surface."""
    tree = BVHTree.FromPolygons(points, [f[0] for f in faces])
    pieces = {}
    pieces["Door_R"] = handle(-.03, .965, 1)
    pieces["Door_L"] = handle(-.03, .965, -1)
    pieces["Door_RR"] = handle(-.98, .985, 1)
    pieces["Door_RL"] = handle(-.98, .985, -1)
    body = wiper(-.55, .04, 1.07, 1.135) + wiper(.10, .62, 1.125, 1.02)
    body += exhaust(-.48) + exhaust(-.60)
    for side in (-1, 1):
        body += roof_rail(side)
        for axle in (FRONT_AXLE, REAR_AXLE):
            body += arch_cladding(axle, side)
    pieces["Body"] = body
    front_details(tree, pieces)
    rear_details(tree, pieces)
    return pieces


def wheel_faces(side, segments=40):
    """A wheel around its own centre; `side` is the z sign of the outer face."""
    half = WHEEL_WIDTH / 2
    faces = []

    def ring(radius, z, count=segments):
        return [Vector((radius * math.cos(2 * math.pi * s / count), radius * math.sin(2 * math.pi * s / count), z * side))
                for s in range(count)]

    def band(a, b, material):
        n = len(a)
        for s in range(n):
            quad = [a[s], a[(s + 1) % n], b[(s + 1) % n], b[s]]
            faces.append((quad if side > 0 else quad[::-1], material))

    # Tyre, from the outer side of the rim round the tread to the inner side.
    profile = [(RIM_RADIUS, half - .022), (RIM_RADIUS + .02, half - .004), (WHEEL_RADIUS - .035, half),
               (WHEEL_RADIUS - .008, half - .018), (WHEEL_RADIUS, half - .04), (WHEEL_RADIUS, -half + .04),
               (WHEEL_RADIUS - .008, -half + .018), (WHEEL_RADIUS - .035, -half), (RIM_RADIUS, -half + .02)]
    rings = [ring(r, z) for r, z in profile]
    for a, b in zip(rings, rings[1:]):
        band(b, a, "Tyre")
    # Rim lip and a deep barrel, which leaves room for the brake behind the spokes, and
    # the closed inner side.
    lip = [ring(RIM_RADIUS, half - .022), ring(RIM_RADIUS - .006, half - .012),
           ring(RIM_RADIUS - .028, half - .018), ring(RIM_RADIUS - .034, half - .075),
           ring(RIM_RADIUS - .034, -half + .05)]
    for a, b in zip(lip, lip[1:]):
        band(a, b, "Hub")
    faces.append((lip[-1][:] if side > 0 else lip[-1][::-1], "Tyre"))
    faces.extend(brake_disc(side))
    inner = ring(RIM_RADIUS * .7, -half + .035)
    band(inner, rings[-1], "Hub")
    faces.append((inner[::-1] if side > 0 else inner[:], "Hub"))

    # Five pairs of spokes.
    for pair in range(5):
        for spread in (-1, 1):
            outer = math.pi / 2 + 2 * math.pi * pair / 5 + spread * math.radians(17)
            root = math.pi / 2 + 2 * math.pi * pair / 5 + spread * math.radians(9)
            sections = []
            for radius, angle, wide, z in ((.055, root, .030, half - .02), (.13, (root + outer) / 2, .024, half - .033),
                                           (RIM_RADIUS - .022, outer, .032, half - .022)):
                centre = Vector((radius * math.cos(angle), radius * math.sin(angle), z * side))
                across = Vector((-math.sin(angle), math.cos(angle), 0)) * wide / 2
                down = Vector((0, 0, -.025 * side))
                sections.append([centre - across, centre + across,
                                 centre + across * 1.35 + down, centre - across * 1.35 + down])
            faces.extend(tube(sections, lambda r, s: "Hub"))
    cap = [ring(.075, half - .06, 20), ring(.072, half - .02, 20), ring(.036, half - .012, 20),
           ring(.030, half - .004, 20)]
    faces.extend(tube(cap, lambda r, s: "Hub"))
    for n in range(5):
        angle = math.pi / 2 + 2 * math.pi * (n + .5) / 5
        cx, cy = .052 * math.cos(angle), .052 * math.sin(angle)
        nut = [[Vector((cx + r * math.cos(a), cy + r * math.sin(a), z * side))
                for a in (2 * math.pi * s / 8 for s in range(8))]
               for r, z in ((.012, half - .03), (.010, half - .008))]
        faces.extend(tube(nut, lambda r, s: "Tyre"))
    return faces


def brake_disc(side):
    """A vented disc with its hat, around the wheel's centre; it turns with the wheel."""
    def turned(z0, z1, profile, material):
        return lathe((0.0, 0.0, z0 * side), (0.0, 0.0, z1 * side), profile, material, 32)

    # The two friction rings, the dark vanes between them and the hat.
    faces = turned(.001, .009, ((0, .172), (.15, .175), (.85, .175), (1, .172)), "Disc")
    faces += turned(.017, .025, ((0, .172), (.15, .175), (.85, .175), (1, .172)), "Disc")
    faces += turned(.008, .018, ((0, .150), (1, .150)), "Tyre")
    faces += turned(.022, .049, ((0, .084), (.2, .078), (.9, .076), (1, .070)), "Disc")
    return faces


# Cabin. The frames and cards deform with the car; the rest is rigid. The driver sits on the
# left (-z). Heights are above the ground, as everywhere in this file.

JAMB_DEPTH, JAMB_FLANGE = 0.085, 0.045


def door_frames(points, faces):
    """Body pieces around the door openings: a jamb going inwards from the outline of the two
    doors of each side, with a flange facing outwards, and the B pillar between them."""
    normals = vertex_normals(points, faces)
    result = []
    for letter, side in (("L", -1), ("R", 1)):
        doors = ("Door_" + letter, "Door_R" + letter)
        edges = {}
        for quad, part, _ in faces:
            if part in doors:
                corners = [points[i] for i in quad]
                normal = (corners[2] - corners[0]).cross(corners[3] - corners[1]).normalized()
                for n in range(4):
                    edges[(quad[n], quad[(n + 1) % 4])] = normal
        outline = {edge: normal for edge, normal in edges.items() if edge[::-1] not in edges}
        # Across each outline vertex, the direction into the opening, in the side plane.
        into = {}
        for (a, b), normal in outline.items():
            towards = normal.cross(points[b] - points[a])
            towards.z = 0.0
            for v in (a, b):
                into[v] = into.get(v, Vector()) + towards.normalized()
        rings = {}
        for v, towards in into.items():
            outer = points[v] - normals[v] * 0.012
            deep = outer - Vector((0.0, 0.0, side * JAMB_DEPTH))
            rings[v] = (outer, deep, deep + towards.normalized() * JAMB_FLANGE)
        for a, b in outline:
            jamb = [rings[a][0], rings[b][0], rings[b][1], rings[a][1]]
            flange = [rings[a][1], rings[b][1], rings[b][2], rings[a][2]]
            for quad, seen in ((jamb, into[a] + into[b]), (flange, Vector((0.0, 0.0, side)))):
                normal = (quad[2] - quad[0]).cross(quad[3] - quad[1])
                result.append((quad if normal.dot(seen) >= 0 else quad[::-1], "Jamb"))
        result += b_pillar(side)
    return result


def column_x(grid, name, height, x):
    """x of a key column of the body grid at a height; `x` is near that column."""
    if name == "door_r":
        return REAR_SHUT(height)
    values = grid.columns[grid.key[name]]
    lines = section(x)
    pairs = [(lines[level][0], values[LEVEL_SLOT[level]]) for level in range(2, 7)]
    if height <= pairs[0][0]:
        return pairs[0][1]
    for (h0, x0), (h1, x1) in zip(pairs, pairs[1:]):
        if height <= h1:
            return x0 + (x1 - x0) * (height - h0) / max(h1 - h0, 1e-6)
    return pairs[-1][1]


def b_pillar(side):
    grid = Grid()
    rings = []
    low, high = H2(-.25) + .02, H6(-.25) - .025
    for n in range(9):
        h = low + (high - low) * n / 8
        front = column_x(grid, "b_front", h, -.22) + .04
        rear = column_x(grid, "b_rear", h, -.31) - .04
        outer = surface_z((front + rear) / 2, h) - .055
        rings.append([(front, h, side * outer), (rear, h, side * outer),
                      (rear, h, side * (outer - .05)), (front, h, side * (outer - .05))])
    return tube(rings, lambda r, s: "Lining")


def door_strip(x_from, x_to, height, rise, outer, inner, side, material, count=6):
    """A bar along the door of `side`, between the depths `outer` and `inner` under the body."""
    rings = []
    for n in range(count + 1):
        x = x_from + (x_to - x_from) * n / count
        taper = .6 if n in (0, count) else 1.0
        rings.append([(x, height + dh * taper, side * (surface_z(x, height + dh) - depth))
                      for dh, depth in ((-rise, outer), (rise, outer), (rise * .6, inner), (-rise, inner))])
    return tube(rings, lambda r, s: material)


def door_card(grid, front, rear, x_front, x_rear, side):
    """The trim panel of one door with its armrest, handle and pocket, below the window."""
    across, up = 10, 6
    layers = []
    for depth in (.072, .045):
        layer = []
        for v in range(up + 1):
            for u in range(across + 1):
                x = x_rear + (x_front - x_rear) * u / across
                low, high = H2(x) + .06, H5(x) - .035
                h = low + (high - low) * v / up
                a = column_x(grid, rear, h, x_rear) + .065
                b = column_x(grid, front, h, x_front) - .065
                x = a + (b - a) * u / across
                layer.append(Vector((x, h, side * (surface_z(x, h) - depth))))
        layers += layer
    size = (across + 1) * (up + 1)
    polygons = []

    def at(u, v):
        return v * (across + 1) + u

    for v in range(up):
        for u in range(across):
            quad = [at(u, v), at(u + 1, v), at(u + 1, v + 1), at(u, v + 1)]
            polygons.append((quad, "Lining"))
            polygons.append(([n + size for n in quad[::-1]], "Lining"))
    border = ([at(u, 0) for u in range(across)] + [at(across, v) for v in range(up)]
              + [at(u, up) for u in range(across, 0, -1)] + [at(0, v) for v in range(up, 0, -1)])
    for a, b in zip(border, border[1:] + border[:1]):
        polygons.append(([b, a, a + size, b + size], "Lining"))
    faces = oriented(layers, polygons)
    length = x_front - x_rear
    middle = (x_front + x_rear) / 2
    # Armrest, a pull handle above it, the window sill roll and the map pocket.
    for x_from, x_to, height, rise, outer, inner, material in (
            (middle - .26 * length, middle + .22 * length, .70 + CABIN_LIFT, .032, .065, .13, "Dash"),
            (middle + .14 * length, middle + .30 * length, .80 + CABIN_LIFT, .014, .070, .095, "Floor"),
            (x_rear + .14, x_front - .14, H5(middle) - .065, .020, .065, .095, "Dash"),
            (middle - .30 * length, middle + .30 * length, .45 + CABIN_LIFT, .050, .065, .092, "Dash")):
        faces += door_strip(x_from, x_to, height, rise, outer, inner, side, material)
    return faces


def door_cards():
    """The card of each door, by node name."""
    grid = Grid()
    result = {}
    for letter, side in (("L", -1), ("R", 1)):
        result["Door_" + letter] = door_card(grid, "cowl", "b_front", .94, -.15, side)
        result["Door_R" + letter] = door_card(grid, "b_rear", "door_r", -.24, -1.10, side)
    return result


def pad(centre, half, material, tilt=0.0, segments=16):
    """A rounded block: `half` are its half sizes along its x, up and z; `tilt` leans its up
    axis towards the rear (radians)."""
    (cx, ch, cz), (hx, hh, hz) = centre, half
    sin, cos = math.sin(tilt), math.cos(tilt)
    rings = []
    for up, scale in ((-1.0, .78), (-.78, 1.0), (.0, 1.04), (.78, 1.0), (1.0, .78)):
        rings.append([(cx + u * scale * cos - up * hh * sin, ch + u * scale * sin + up * hh * cos, cz + w * scale)
                      for u, w in superellipse(hx, hz, segments, 4.0)])
    return tube(rings, lambda r, s: material)


def rod(start, end, radius, material, segments=8):
    start, end = Vector(start), Vector(end)
    along = (end - start).normalized()
    first = along.orthogonal().normalized()
    second = along.cross(first)
    rings = [[tuple(p + (first * math.cos(a) + second * math.sin(a)) * radius)
              for a in (2 * math.pi * s / segments for s in range(segments))] for p in (start, end)]
    return tube(rings, lambda r, s: material)


def box(x, h, z, material):
    """A box between two values of each coordinate."""
    rings = [[(a, h[0], z[0]), (a, h[1], z[0]), (a, h[1], z[1]), (a, h[0], z[1])] for a in x]
    return tube(rings, lambda r, s: material)


def lifted(faces, dx=0.0, dh=0.0):
    """Faces moved along the car and up."""
    move = Vector((dx, dh, 0.0))
    return [([Vector(p) + move for p in polygon], material) for polygon, material in faces]


# The cabin of a crossover: everything sits higher than in the sedan, and behind the rear
# seats there is a luggage area over the rear axle.
CABIN_LIFT = 0.10


def floor():
    """Floor pan with the transmission tunnel, firewall, rear seat base, and the luggage
    area: its floor, the wheel houses and the side panels."""
    low = .31 + FLOOR_LIFT
    top = ((-.74, low), (-.19, low - .01), (-.10, .52), (.10, .52), (.19, low - .01), (.74, low))
    outline = list(top) + [(z, h - .02) for z, h in reversed(top)]
    faces = tube([[(x, h, z) for z, h in outline] for x in (-1.20, .99)], lambda r, s: "Floor")
    faces += box((.97, 1.0), (low - .02, 1.0), (-.72, .72), "Floor")
    faces += box((-1.02, -.66), (low, .52), (-.56, .56), "Floor")
    # Luggage area: the load floor, its sill at the tailgate and the wheel houses.
    faces += box((-2.07, -1.16), (.66, .70), (-.62, .62), "Floor")
    faces += box((-2.11, -2.07), (.62, .715), (-.62, .62), "Dash")
    faces += box((-1.20, -1.16), (low, .66), (-.62, .62), "Floor")
    for side in (-1, 1):
        faces += box((-1.70, -.98), (.62, .86), sorted((side * .62, side * .78)), "Dash")
        faces += box((-2.06, -1.70), (.66, 1.04), sorted((side * .76, side * .78)), "Dash")
    return faces


def front_seat(z):
    faces = pad((.08, .49, z), (.25, .065, .17), "Seat")
    for edge in (-.20, .20):
        faces += pad((.08, .525, z + edge), (.25, .065, .05), "Seat", segments=12)
        faces += pad((-.22, .79, z + edge), (.06, .25, .045), "Seat", .24, segments=12)
    faces += pad((-.22, .78, z), (.065, .29, .17), "Seat", .24)
    faces += pad((-.335, 1.145, z), (.05, .075, .115), "Seat", .12)
    for edge in (-.055, .055):
        faces += rod((-.29, 1.02, z + edge), (-.325, 1.11, z + edge), .009, "Lining")
    faces += box((-.14, .28), (.27, .43), (z - .17, z + .17), "Dash")
    return faces


def rear_seats():
    """The rear bench, higher and with a taller back than the sedan's, and its headrests."""
    faces = pad((-.80, .575, 0.0), (.21, .065, .58), "Seat", segments=20)
    faces += pad((-1.16, .865, 0.0), (.07, .32, .54), "Seat", .22, segments=20)
    for z in (-.48, -.11, .11, .48):
        faces += pad((-.80, .615, z), (.20, .045, .055), "Seat", segments=12)
        faces += pad((-1.125, .87, z), (.045, .29, .055), "Seat", .22, segments=12)
    for z in (-.40, 0.0, .40):
        faces += pad((-1.255, 1.245, z), (.04, .06, .11 if z else .09), "Seat", .2, segments=12)
    return faces


def dashboard():
    """The dashboard with its instrument hood, vents and screen, and the centre console."""
    profile = ((.70, .69), (.63, .80), (.62, .90), (.66, .945), (.76, .975), (.985, .965), (.985, .69))
    rings = [[(x, h - drop, z) for x, h in profile]
             for z, drop in ((-.71, .02), (-.66, 0.0), (.66, 0.0), (.71, .02))]
    faces = tube(rings, lambda r, s: "Dash")
    faces += pad((.70, .985, -.38), (.09, .04, .17), "Dash")
    faces += box((.612, .622), (.955, 1.0), (-.50, -.26), "Floor")  # instrument glass
    faces += box((.60, .63), (.80, .93), (-.14, .14), "Floor")  # screen
    for z in (-.60, -.20, .20, .60):
        faces += box((.605, .635), (.855, .885), (z - .055, z + .055), "Floor")
    faces += box((.612, .618), (.775, .79), (.24, .62), "Lining")  # glovebox seam
    # Centre stack, console, gear lever and armrest.
    faces += box((.60, .80), (.43, .72), (-.11, .11), "Dash")
    faces += box((.05, .66), (.40, .52), (-.095, .095), "Dash")
    faces += box((.20, .50), (.515, .53), (-.06, .06), "Floor")
    faces += rod((.36, .52, 0.0), (.34, .62, 0.0), .014, "Lining")
    faces += pad((.335, .635, 0.0), (.028, .025, .028), "Floor", segments=10)
    faces += pad((.02, .565, 0.0), (.14, .045, .09), "Seat")
    return faces


def steering_wheel():
    """The wheel with its hub, spokes and column."""
    centre = Vector((.47, .885, -.38))
    lean = math.radians(20)
    axis = Vector((-math.cos(lean), math.sin(lean), 0.0))
    up, right = Vector((math.sin(lean), math.cos(lean), 0.0)), Vector((0.0, 0.0, 1.0))
    major, minor, around, round_ = .175, .019, 28, 8
    points, polygons = [], []
    for i in range(around):
        angle = 2 * math.pi * i / around
        out = right * math.cos(angle) + up * math.sin(angle)
        for j in range(round_):
            turn = 2 * math.pi * j / round_
            points.append(centre + out * (major + minor * math.cos(turn)) + axis * (minor * math.sin(turn)))
    for i in range(around):
        for j in range(round_):
            a, b = i * round_ + j, i * round_ + (j + 1) % round_
            c, d = (a + round_) % len(points), (b + round_) % len(points)
            polygons.append(([a, c, d, b], "Floor"))
    faces = oriented(points, polygons)
    faces += rod(tuple(centre - axis * .03), tuple(centre + axis * .02), .055, "Dash", 14)
    faces += rod(tuple(centre - right * major), tuple(centre + right * major), .015, "Dash")
    faces += rod(tuple(centre - up * .01), tuple(centre - up * major), .015, "Dash")
    faces += rod(tuple(centre - axis * .02), (.72, .82, -.38), .032, "Dash", 10)
    return faces


def interior():
    """The rigid cabin."""
    front = lifted(front_seat(-.38) + front_seat(.38), -.04, CABIN_LIFT)
    return (floor() + front + rear_seats() + lifted(dashboard(), 0.0, .12)
            + lifted(steering_wheel(), 0.0, .12))


# Engine bay: a transverse four-cylinder, its belt drive at +z and its gearbox at -z. The
# engine draws it only once the hood is loose or off. Everything stays at least
# BAY_CLEARANCE under the body surface. "EngineBay" bends with the body around it; "Engine"
# is the block with all that is bolted to it, which a crash only pushes back as a whole.

BAY_CLEARANCE = 0.07
BAY_CELL = 0.085  # largest edge of the panels that bend with the body (m)


def lathe(start, end, profile, material, segments=16):
    """A solid of revolution round the line start -> end; `profile` holds (fraction, radius)."""
    start, end = Vector(start), Vector(end)
    along = end - start
    first = along.normalized().orthogonal().normalized()
    second = along.normalized().cross(first)
    rings = [[tuple(start + along * t + (first * math.cos(a) + second * math.sin(a)) * r)
              for a in (2 * math.pi * s / segments for s in range(segments))] for t, r in profile]
    return tube(rings, lambda r, s: material)


def hose(controls, radius, material, steps=10, segments=8):
    """A round hose along the cubic curve with the four `controls`."""
    p = [Vector(c) for c in controls]

    def at(t):
        u = 1 - t
        return p[0] * u**3 + p[1] * (3 * u * u * t) + p[2] * (3 * u * t * t) + p[3] * t**3

    path = [at(n / steps) for n in range(steps + 1)]
    across = None
    rings = []
    for n, centre in enumerate(path):
        along = (path[min(n + 1, steps)] - path[max(n - 1, 0)]).normalized()
        # Carried along the curve, so that the hose does not twist.
        across = along.orthogonal() if across is None else across - along * across.dot(along)
        across.normalize()
        other = along.cross(across)
        rings.append([tuple(centre + (across * math.cos(a) + other * math.sin(a)) * radius)
                      for a in (2 * math.pi * s / segments for s in range(segments))])
    return tube(rings, lambda r, s: material)


def sheet(point, nu, nv, thick, material):
    """A closed panel through point(u, v), u and v from 0 to 1, `thick` deep."""
    front = [Vector(point(u / nu, v / nv)) for v in range(nv + 1) for u in range(nu + 1)]
    points = front + [p + Vector(thick) for p in front]
    size = len(front)

    def at(u, v):
        return v * (nu + 1) + u

    polygons = []
    for v in range(nv):
        for u in range(nu):
            quad = [at(u, v), at(u + 1, v), at(u + 1, v + 1), at(u, v + 1)]
            polygons.append((quad, material))
            polygons.append(([n + size for n in quad[::-1]], material))
    border = ([at(u, 0) for u in range(nu)] + [at(nu, v) for v in range(nv)]
              + [at(u, nv) for u in range(nu, 0, -1)] + [at(0, v) for v in range(nv, 0, -1)])
    for a, b in zip(border, border[1:] + border[:1]):
        polygons.append(([b, a, a + size, b + size], material))
    return oriented(points, polygons)


def cells(length):
    return max(1, math.ceil(abs(length) / BAY_CELL))


def beam(x, h, z, material):
    """A box like `box`, divided along its two longest sides so that it can bend."""
    spans = (x, h, z)
    thin = min(range(3), key=lambda n: spans[n][1] - spans[n][0])
    a, b = (n for n in range(3) if n != thin)

    def point(u, v):
        p = [0.0, 0.0, 0.0]
        p[a] = spans[a][0] + (spans[a][1] - spans[a][0]) * u
        p[b] = spans[b][0] + (spans[b][1] - spans[b][0]) * v
        p[thin] = spans[thin][0]
        return p

    thick = [0.0, 0.0, 0.0]
    thick[thin] = spans[thin][1] - spans[thin][0]
    return sheet(point, cells(spans[a][1] - spans[a][0]), cells(spans[b][1] - spans[b][0]), thick, material)


def hood_edge(z):
    """x of the rear edge of the hood (its hinge line) across the car, kept off the firewall."""
    return max(1.15 - .18 * (z / .78) ** 2, 1.075)


def bay_walls(under, over):
    """Inner fenders, rails, strut towers, firewall, cowl and the radiator support.
    `under(x, z)` and `over(x, z)` are the heights of the body surface above and below a
    place; below it rises over the wheel wells."""
    faces = []
    for side in (-1, 1):
        # The inner fender: up and out from the rail to a flange under the fender's edge.
        def apron(u, v, side=side):
            x = 1.07 + (1.96 - 1.07) * u
            z = .50 + .15 * min(v / .7, 1.0) + .05 * max(v - .7, 0.0) / .3
            top = min(.80, under(x, side * .70) - BAY_CLEARANCE)
            h = .50 + (top - .50) * min(v / .7, 1.0)
            return (x, h, side * z)

        faces += sheet(apron, cells(.89), 5, (0.0, -.016, 0.0), "Paint")
        faces += beam((1.07, 2.0), (.40, .505), sorted((side * .455, side * .525)), "Paint")
        # Strut tower with its mount, three nuts and the brace to the firewall.
        foot, head = (FRONT_AXLE, .732, side * .585), (FRONT_AXLE, .855, side * .585)
        faces += lathe(foot, head, ((0, .110), (.45, .110), (.8, .100), (1.0, .082)), "Paint", 20)
        faces += lathe((FRONT_AXLE, .85, side * .585), (FRONT_AXLE, .875, side * .585),
                       ((0, .066), (.6, .064), (1.0, .045)), "Aluminium", 16)
        faces += rod((FRONT_AXLE, .86, side * .585), (FRONT_AXLE, .90, side * .585), .016, "Iron", 10)
        for n in range(3):
            angle = 2 * math.pi * n / 3 + .5
            x, z = FRONT_AXLE + .05 * math.cos(angle), side * .585 + .05 * math.sin(angle)
            faces += rod((x, .86, z), (x, .888, z), .009, "Iron", 8)
        faces += hose(((1.075, .84, side * .62), (1.15, .85, side * .64), (1.22, .83, side * .64),
                       (1.30, .80, side * .62)), .018, "Paint", 8, 8)
        # Upright of the radiator support.
        faces += beam((1.99, 2.04), (.28, .71), sorted((side * .415, side * .475)), "Iron")

    def firewall(u, v):
        z = -.645 + 1.29 * u
        top = under(1.08, z) - BAY_CLEARANCE - .015
        bottom = max(.27, over(1.06, z) + BAY_CLEARANCE)
        return (1.035, bottom + (top - bottom) * v, z)

    faces += sheet(firewall, cells(1.32) + 4, 8, (.022, 0.0, 0.0), "Paint")
    # Stiffening ribs of the firewall.
    for h in (.50, .66):
        faces += beam((1.05, 1.072), (h, h + .022), (-.52, .52), "Paint")

    # The cowl panel under the windscreen, up to the rear edge of the hood.
    def cowl(u, v):
        z = -.64 + 1.28 * u
        edge = hood_edge(z)
        x = 1.045 + (edge - 1.045) * v
        return (x, under(edge, z) - BAY_CLEARANCE + .008 * (1 - v), z)

    faces += sheet(cowl, cells(1.28), 3, (0.0, -.014, 0.0), "Plastic")
    for n in range(14):
        z = -.45 + .9 * n / 13
        x = 1.07 + .035 * (1 - (z / .5) ** 2)
        h = under(hood_edge(z), z) - BAY_CLEARANCE
        faces += box((x - .03, x + .03), (h - .002, h + .009), (z - .012, z + .012), "Iron")
    # Crossmembers of the radiator support, with the hood latch.
    faces += beam((1.985, 2.05), (.685, .725), (-.52, .52), "Paint")
    faces += beam((1.97, 2.045), (.25, .29), (-.52, .52), "Iron")
    faces += box((2.0, 2.035), (.722, .738), (-.045, .045), "Iron")
    for z in (-.32, .32):
        faces += rod((2.02, .72, z), (2.02, .738, z), .014, "Rubber", 10)
    return faces


def cooling():
    """Radiator with its tanks, fan in its shroud and the coolant hoses."""
    faces = beam((1.985, 2.015), (.335, .635), (-.40, .40), "Iron")
    faces += beam((1.975, 2.025), (.63, .68), (-.41, .41), "Plastic")
    faces += beam((1.975, 2.025), (.29, .34), (-.41, .41), "Plastic")
    for n in range(17):
        z = -.37 + .74 * n / 16
        faces += box((2.014, 2.018), (.34, .63), (z - .004, z + .004), "Aluminium")
    faces += lathe((2.0, .66, -.30), (2.0, .712, -.30), ((0, .022), (.75, .022), (.76, .03), (1, .028)),
                   "Aluminium", 16)
    # Shroud: a frame round the fan opening.
    faces += beam((1.945, 1.985), (.60, .635), (-.36, .36), "Plastic")
    faces += beam((1.945, 1.985), (.335, .37), (-.36, .36), "Plastic")
    for z in (-.36, -.19, .19, .36):
        faces += beam((1.947, 1.983), (.365, .605), (z - .018, z + .018), "Plastic")
    hub = (1.955, .485, 0.0)
    ring = [(1.95, .485 + .158 * math.sin(a), .158 * math.cos(a))
            for a in (2 * math.pi * n / 24 for n in range(25))]
    for a, b in zip(ring, ring[1:]):
        faces += rod(a, b, .009, "Plastic", 6)
    faces += lathe((1.93, hub[1], 0.0), (1.975, hub[1], 0.0), ((0, .035), (.2, .055), (1, .055)),
                   "Plastic", 16)
    for n in range(7):
        angle = 2 * math.pi * n / 7
        sections = []
        for radius, wide, twist in ((.05, .022, 0.0), (.11, .038, .12), (.148, .032, .2)):
            out = Vector((0.0, math.sin(angle + twist), math.cos(angle + twist)))
            across = Vector((0.0, math.cos(angle + twist), -math.sin(angle + twist))) * wide
            centre = Vector(hub) + out * radius
            lean = Vector((.012, 0.0, 0.0))
            sections.append([centre - across - lean, centre + across + lean,
                             centre + across + lean + Vector((.006, 0, 0)),
                             centre - across - lean + Vector((.006, 0, 0))])
        faces += tube(sections, lambda r, s: "Iron")
    # Motor mount spokes behind the fan.
    for z in (-.17, .17):
        faces += rod((1.94, .485, 0.0), (1.945, .38, z), .012, "Plastic", 8)
        faces += rod((1.94, .485, 0.0), (1.945, .59, z), .012, "Plastic", 8)
    # Upper and lower hose, with their clamps.
    faces += hose(((1.98, .655, .27), (1.84, .70, .34), (1.80, .80, .30), (1.64, .755, .31)), .027, "Rubber")
    faces += hose(((1.98, .315, -.27), (1.84, .29, -.24), (1.82, .40, .06), (1.68, .44, .12)), .027, "Rubber")
    for start, end in (((1.962, .66, .286), (1.935, .668, .30)), ((1.962, .314, -.268), (1.935, .311, -.262))):
        faces += rod(start, end, .032, "Aluminium", 14)
    return faces


def ancillaries():
    """Battery, air filter and ducts, reservoirs, brake booster, fuse box and wiring."""
    # Battery on its tray, with terminals, caps and a hold-down bar.
    faces = beam((1.63, 1.90), (.505, .525), (-.585, -.36), "Iron")
    faces += box((1.65, 1.88), (.524, .70), (-.57, -.38), "Battery")
    faces += box((1.645, 1.885), (.695, .715), (-.575, -.375), "Plastic")
    faces += box((1.745, 1.785), (.714, .724), (-.58, -.37), "Iron")
    for x, material in ((1.68, "Accent"), (1.85, "Iron")):
        faces += lathe((x, .712, -.415), (x, .745, -.415), ((0, .022), (.4, .02), (.42, .012), (1, .011)),
                       material, 14)
        faces += box((x - .022, x + .022), (.722, .734), (-.435, -.395), "Aluminium")
    for n in range(3):
        faces += rod((1.69 + .07 * n, .71, -.52), (1.69 + .07 * n, .728, -.52), .018, "Iron", 12)
    # Air filter box: base, lid, clips, the intake snorkel and the duct to the throttle.
    faces += pad((1.77, .635, .515), (.14, .06, .105), "Plastic", segments=20)
    faces += pad((1.765, .722, .515), (.145, .032, .11), "Plastic", segments=20)
    for n in range(5):
        x = 1.68 + .042 * n
        faces += box((x, x + .012), (.75, .758), (.44, .59), "Iron")
    for x in (1.68, 1.86):
        faces += box((x - .014, x + .014), (.66, .73), (.62, .63), "Aluminium")
    faces += hose(((1.87, .69, .50), (1.97, .70, .50), (1.93, .755, .38), (2.02, .75, .24)), .033, "Plastic")
    duct = ((1.71, .73, .50), (1.69, .815, .45), (1.775, .80, .37), (1.775, .765, .285))
    faces += hose(duct, .043, "Rubber", 12, 10)
    for n in range(4):
        # Bellows.
        t = .42 + .07 * n
        along = (Vector(duct[1]).lerp(Vector(duct[2]), t) - Vector(duct[0]).lerp(Vector(duct[1]), t)).normalized()
        u = 1 - t
        centre = sum((Vector(c) * w for c, w in zip(duct, (u**3, 3 * u * u * t, 3 * u * t * t, t**3))), Vector())
        faces += rod(tuple(centre - along * .006), tuple(centre + along * .006), .05, "Rubber", 12)
    # Coolant expansion tank and washer bottle neck, each with a cap.
    faces += pad((1.175, .745, .525), (.075, .06, .08), "Reservoir", segments=20)
    faces += lathe((1.175, .80, .525), (1.175, .84, .525), ((0, .022), (.45, .022), (.5, .032), (1, .028)),
                   "Plastic", 16)
    faces += hose(((1.19, .78, .47), (1.28, .80, .34), (1.33, .78, .33), (1.40, .72, .32)), .011, "Rubber", 10, 8)
    faces += hose(((1.88, .50, .575), (1.90, .66, .60), (1.90, .72, .60), (1.93, .735, .575)), .022,
                  "Reservoir", 10)
    faces += lathe((1.93, .73, .575), (1.955, .752, .565), ((0, .03), (1, .027)), "Accent", 14)
    # Brake booster and master cylinder with its fluid reservoir, on the driver's side.
    faces += lathe((1.055, .74, -.40), (1.16, .74, -.40), ((0, .09), (.2, .115), (.75, .11), (1, .06)),
                   "Iron", 20)
    faces += rod((1.15, .74, -.40), (1.29, .74, -.40), .032, "Aluminium", 14)
    faces += pad((1.225, .805, -.40), (.055, .032, .042), "Reservoir", segments=14)
    faces += lathe((1.225, .83, -.40), (1.225, .858, -.40), ((0, .022), (1, .02)), "Accent", 14)
    for n, z in enumerate((-.425, -.385)):
        faces += hose(((1.27, .735, z), (1.34, .73, z - .06), (1.22, .66, -.50 - .02 * n),
                       (1.10, .60, -.52 - .02 * n)), .006, "Aluminium", 10, 6)
    # Fuse box.
    faces += box((1.20, 1.36), (.62, .74), (-.59, -.47), "Plastic")
    faces += box((1.205, 1.355), (.737, .755), (-.585, -.475), "Plastic")
    # Battery leads, the harness along the firewall and branches from it.
    faces += hose(((1.68, .742, -.415), (1.62, .83, -.40), (1.50, .70, -.45), (1.47, .62, -.36)), .013,
                  "Accent", 12, 8)
    faces += hose(((1.85, .742, -.415), (1.95, .80, -.45), (1.95, .62, -.52), (1.86, .56, -.46)), .013,
                  "Rubber", 12, 8)
    faces += hose(((1.08, .83, -.55), (1.10, .87, -.15), (1.10, .80, .15), (1.08, .84, .55)), .016,
                  "Rubber", 14, 7)
    faces += hose(((1.10, .845, -.10), (1.22, .90, -.06), (1.32, .86, .02), (1.42, .80, .05)), .009,
                  "Plastic", 12, 6)
    faces += hose(((1.24, .74, -.56), (1.45, .82, -.62), (1.60, .66, -.62), (1.66, .70, -.56)), .009,
                  "Rubber", 12, 6)
    faces += hose(((1.09, .835, .36), (1.20, .86, .42), (1.30, .70, .46), (1.44, .60, .40)), .009,
                  "Plastic", 12, 6)
    return faces


def engine():
    """The block with head, covers, manifolds, gearbox and belt drive."""
    faces = box((1.43, 1.67), (.40, .66), (-.17, .30), "Aluminium")
    faces += box((1.415, 1.685), (.655, .755), (-.175, .305), "Aluminium")
    faces += box((1.45, 1.65), (.30, .405), (-.14, .27), "Iron")  # oil pan
    for n in range(5):
        z = -.155 + .11 * n
        faces += box((1.668, 1.684), (.42, .65), (z - .008, z + .008), "Aluminium")
    # Valve cover with its ribs, the oil filler cap and the ignition coils.
    faces += pad((1.55, .79, .065), (.125, .040, .235), "Plastic", segments=24)
    for x in (1.475, 1.625):
        faces += beam((x - .008, x + .008), (.822, .838), (-.13, .26), "Aluminium")
    for n in range(4):
        z = -.11 + .11 * n
        faces += box((1.515, 1.585), (.824, .85), (z - .032, z + .032), "Iron")
        faces += rod((1.55, .845, z), (1.55, .866, z), .017, "Plastic", 12)
        faces += hose(((1.55, .862, z), (1.50, .885, z), (1.45, .87, z), (1.42, .835, -.10)), .006,
                      "Rubber", 8, 6)
    faces += lathe((1.55, .82, .262), (1.55, .866, .262), ((0, .024), (.55, .024), (.6, .036), (1, .032)),
                   "Accent", 16)
    # Intake manifold: plenum, throttle body and four runners.
    faces += lathe((1.775, .765, -.16), (1.775, .765, .23), ((0, .03), (.06, .052), (.94, .052), (1, .03)),
                   "Plastic", 18)
    faces += rod((1.775, .765, .22), (1.775, .765, .29), .046, "Aluminium", 14)
    for n in range(4):
        z = -.11 + .11 * n
        faces += hose(((1.77, .74, z), (1.82, .66, z), (1.76, .62, z), (1.68, .69, z)), .030,
                      "Plastic", 8, 8)
    # Exhaust manifold behind the head, with its heat shield.
    for n in range(4):
        z = -.11 + .11 * n
        faces += hose(((1.42, .70, z), (1.33, .70, z), (1.33, .58, .06), (1.35, .48, .06)), .024,
                      "Iron", 9, 8)
    faces += rod((1.35, .49, .06), (1.33, .31, .06), .038, "Iron", 16)
    faces += box((1.362, 1.372), (.55, .735), (-.13, .25), "Aluminium")
    # Gearbox, narrowing to its end, with the starter.
    faces += lathe((1.53, .48, -.165), (1.53, .48, -.44),
                   ((0, .165), (.12, .17), (.35, .12), (.8, .095), (.82, .075), (1, .065)), "Aluminium", 22)
    for n in range(8):
        a = 2 * math.pi * n / 8
        centre = (1.53 + .152 * math.cos(a), .48 + .152 * math.sin(a))
        faces += rod((*centre, -.16), (*centre, -.215), .014, "Iron", 8)
    faces += rod((1.45, .60, -.16), (1.45, .60, -.34), .048, "Iron", 18)
    faces += rod((1.56, .57, -.30), (1.56, .665, -.30), .03, "Plastic", 14)
    # Belt drive at the other end: pulleys, belt, alternator, dipstick.
    pulleys = ((1.55, .45, .072), (1.67, .68, .045), (1.48, .69, .055))
    for x, h, r in pulleys:
        faces += lathe((x, h, .298), (x, h, .345),
                       ((0, r * .5), (.35, r * .5), (.36, r), (1, r)), "Aluminium", 16)
        faces += rod((x, h, .34), (x, h, .358), .016, "Iron", 10)
    for (xa, ha, ra), (xb, hb, rb) in zip(pulleys, pulleys[1:] + pulleys[:1]):
        along = Vector((xb - xa, hb - ha)).normalized()
        out = Vector((along.y, -along.x))
        # The pulleys run clockwise in (x, height) as listed, or the belt would cross them.
        if out.dot(Vector((xa, ha)) - Vector((1.57, .61))) < 0:
            out = -out
        faces += rod((xa + out.x * ra, ha + out.y * ra, .332), (xb + out.x * rb, hb + out.y * rb, .332),
                     .009, "Rubber", 8)
    faces += lathe((1.70, .66, .17), (1.70, .66, .30), ((0, .045), (.15, .068), (.85, .068), (1, .05)),
                   "Aluminium", 16)
    faces += hose(((1.66, .50, .28), (1.72, .66, .36), (1.70, .76, .34), (1.66, .81, .33)), .007,
                  "Iron", 10, 6)
    faces += rod((1.66, .805, .33), (1.648, .84, .328), .014, "Accent", 10)
    # Mounts to the rails.
    faces += box((1.50, 1.58), (.50, .56), (.30, .47), "Iron")
    faces += box((1.49, 1.57), (.45, .51), (-.47, -.42), "Iron")
    return faces


def engine_bay(points, faces):
    """The faces of the "EngineBay" and "Engine" nodes."""
    tree = BVHTree.FromPolygons(points, [f[0] for f in faces])

    def under(x, z):
        # From above the wheel wells.
        hit = tree.ray_cast(Vector((x, .71, z)), Vector((0.0, 1.0, 0.0)))[0]
        if hit is None:
            raise RuntimeError(f"no body above x {x}, z {z}")
        return hit.y

    def over(x, z):
        hit = tree.ray_cast(Vector((x, .71, z)), Vector((0.0, -1.0, 0.0)))[0]
        if hit is None:
            raise RuntimeError(f"no body below x {x}, z {z}")
        return hit.y

    # The bay is the sedan's, raised with the floor; the walls fit the body above and below.
    walls = bay_walls(lambda x, z: under(x, z) - FLOOR_LIFT, lambda x, z: over(x, z) - FLOOR_LIFT)
    return lifted(walls + cooling() + ancillaries(), 0.0, FLOOR_LIFT), lifted(engine(), 0.0, FLOOR_LIFT)


# Underside. "Underbody" lies close under the body and bends with it; "RunningGear" stands
# between the body and the wheels, which a crash does not move, so it is rigid. Under the
# floor everything stays above LOWEST.

LOWEST = 0.12
LINER_GAP = 0.012  # from the body surface to an arch liner (m)


def sweep(path, radius, material, segments=8):
    """A round tube along the points of `path`."""
    path = [Vector(p) for p in path]
    across = None
    rings = []
    for n, centre in enumerate(path):
        along = (path[min(n + 1, len(path) - 1)] - path[max(n - 1, 0)]).normalized()
        # Carried along the path, so that the tube does not twist.
        across = along.orthogonal() if across is None else across - along * across.dot(along)
        across.normalize()
        other = along.cross(across)
        rings.append([tuple(centre + (across * math.cos(a) + other * math.sin(a)) * radius)
                      for a in (2 * math.pi * s / segments for s in range(segments))])
    return tube(rings, lambda r, s: material)


def smooth_path(points, step=0.07):
    """A Catmull-Rom curve through the points, in steps of about `step`."""
    p = [Vector(q) for q in points]
    p = [p[0] * 2 - p[1]] + p + [p[-1] * 2 - p[-2]]
    result = [p[1]]
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        count = max(1, math.ceil((c - b).length / step))
        for n in range(1, count + 1):
            t = n / count
            result.append((b * 2 + (c - a) * t + (a * 2 - b * 5 + c * 4 - d) * t * t
                           + (b * 3 - a - c * 3 + d) * t**3) / 2)
    return result


def coil(start, end, radius, wire, turns):
    """A coil spring round the line start -> end."""
    start, end = Vector(start), Vector(end)
    along = end - start
    first = along.normalized().orthogonal().normalized()
    second = along.normalized().cross(first)
    count = int(turns * 12)
    path = []
    for n in range(count + 1):
        t = n / count
        a = 2 * math.pi * turns * t
        path.append(start + along * t + (first * math.cos(a) + second * math.sin(a)) * radius)
    return sweep(path, wire, "Iron", 6)


def arch_liner(tree, axle, side):
    """The lining of one wheel well: a half round under its ceiling and the wall towards
    the middle of the car, both LINER_GAP inside the well."""
    radius = ARCH_RADIUS - LINER_GAP
    around, across = 24, 3
    first = math.asin((.34 - WHEEL_RADIUS) / radius)

    def wall(x, h):
        hit = tree.ray_cast(Vector((x, h, side * .76)), Vector((0.0, 0.0, -side)))[0]
        if hit is None:
            raise RuntimeError(f"no wall of the wheel well at x {x}, height {h}")
        return abs(hit.z) + LINER_GAP

    def rim(u):
        angle = first + (math.pi - 2 * first) * u
        return axle + radius * math.cos(angle), WHEEL_RADIUS + radius * math.sin(angle)

    def ceiling(u, v):
        x, h = rim(u)
        inner = wall(x, h)
        outer = section(x)[1][1] - .03
        return (x, h, side * (inner + (outer - inner) * v))

    def inner_wall(u, v):
        x, top = rim(u)
        low = .235 + FLOOR_LIFT
        h = low + (top - low) * v
        return (x, h, side * wall(x, h))

    faces = sheet(ceiling, around, across, (0.0, -.004, 0.0), "Plastic")
    faces += sheet(inner_wall, around, 5, (0.0, 0.0, side * .004), "Plastic")
    # Stiffening ribs across the ceiling.
    for u in (.18, .39, .61, .82):
        faces += sweep([Vector(ceiling(u, .02 + .95 * v / 3)) + Vector((0.0, -.007, 0.0)) for v in range(4)],
                       .006, "Rubber", 6)
    return faces


def exhaust_line():
    """From the manifold under the engine to the two tailpipes."""
    pipe = ((1.33, .325, .06), (1.24, .235, .06), (1.10, .172, .06), (.80, .166, .06),
            (.20, .166, .06), (-.20, .166, .04), (-.70, .160, -.08), (-1.05, .150, -.25),
            (-1.30, .145, -.36), (-1.50, .155, -.44), (-1.68, .166, -.46))
    faces = sweep(smooth_path(pipe), .024, "Aluminium", 10)
    # Flange, flexible joint, catalytic converter and resonator.
    faces += lathe((1.105, .172, .06), (1.04, .170, .06), ((0, .030), (1, .030)), "Iron", 14)
    faces += lathe((.98, .166, .06), (.76, .166, .06), ((0, .025), (.15, .034), (.85, .034), (1, .025)),
                   "Iron", 18)
    faces += lathe((-.06, .166, .045), (-.42, .163, -.015),
                   ((0, .025), (.1, .033), (.9, .033), (1, .025)), "Aluminium", 18)
    # The rear muffler, a flat oval across the car's left side.
    rings = []
    for z, scale in ((-.64, .72), (-.61, .97), (-.44, 1.0), (-.27, .97), (-.24, .72)):
        rings.append([(-1.80 + u * scale, .168 + v * scale, z)
                      for u, v in superellipse(.140, .043, 20, 3.0)])
    faces += tube(rings, lambda r, s: "Aluminium")
    for z in (-.555, -.33):  # pressed seams
        faces += sweep([(-1.80 + u, .168 + v, z) for u, v in superellipse(.141, .044, 20, 3.0)]
                       + [(-1.80 + .141, .168, z)], .004, "Iron", 6)
    # The tailpipes end under the bumper, lower than the rest of the line (which is raised).
    for z in (-.48, -.60):
        faces += sweep(smooth_path(((-1.92, .172, z), (-1.99, .19, z), (-2.05, .226, z),
                                    (-2.12, .24, z)), .04), .022, "Aluminium", 10)
    # Hangers.
    for x, h, z in ((.30, .185, .06), (-1.05, .172, -.25), (-1.90, .210, -.58), (-1.70, .210, -.31)):
        faces += rod((x, h - .02, z), (x, h + .022, z), .009, "Rubber", 8)
    return faces


def tank():
    """The fuel tank ahead of the rear axle, on the side the exhaust does not use, with its
    straps and filler hose."""
    faces = pad((-.70, .161, .28), (.25, .037, .24), "Iron", segments=28)
    faces += pad((-.70, .150, .28), (.14, .028, .13), "Iron", segments=20)
    for x in (-.84, -.56):
        faces += beam((x - .022, x + .022), (.121, .128), (.03, .53), "Aluminium")
        for z in (.033, .527):
            faces += rod((x, .123, z), (x, .202, z), .008, "Aluminium", 8)
    faces += sweep(smooth_path(((-.90, .175, .46), (-1.02, .185, .52), (-1.12, .24, .50)), .04), .022,
                   "Rubber", 10)
    return faces


def underbody(tree):
    """The faces of the "Underbody" node."""
    faces = []
    for axle in (FRONT_AXLE, REAR_AXLE):
        for side in (-1, 1):
            faces += arch_liner(tree, axle, side)
    # The rest is the sedan's, raised with the floor.
    rest = exhaust_line() + tank()
    # Stiffening rails along the floor and the heat shields over the exhaust.
    for z in (-.46, .16):
        rest += beam((-.40, .98), (.180, .198), (z - .03, z + .03), "Iron")
    rest += beam((.72, 1.02), (.192, .195), (-.02, .14), "Aluminium")
    return faces + lifted(rest, 0.0, FLOOR_LIFT)


def front_gear(side):
    """One side of the front suspension: MacPherson strut, lower arm, drive shaft."""
    def at(x, h, z):
        return (x, h, side * z)

    ball = at(FRONT_AXLE, .200, .648)
    faces = []
    # The pressed lower arm: two legs from the subframe to the ball joint and a web.
    for root in (at(1.50, .168, .43), at(1.13, .170, .43)):
        faces += rod(root, ball, .022, "Iron", 10)
        faces += rod((root[0] - .03, root[1], root[2]), (root[0] + .03, root[1], root[2]), .032, "Rubber", 12)
    faces += rod(at(1.447, .178, .53), at(1.29, .180, .53), .016, "Iron", 8)
    faces += rod((ball[0], ball[1] - .025, ball[2]), (ball[0], ball[1] + .02, ball[2]), .024,
                 "Aluminium", 12)
    # Damper, its rod up into the tower and the spring round it.
    low, mid, top = at(1.397, .40, .648), at(1.397, .54, .640), at(1.397, .74 + FLOOR_LIFT, .595)
    faces += rod(low, mid, .026, "Iron", 14)
    faces += rod(at(1.397, .532, .6405), top, .011, "Aluminium", 10)
    faces += lathe(at(1.397, .488, .643), at(1.397, .500, .642), ((0, .050), (1, .050)), "Iron", 18)
    faces += coil(at(1.397, .506, .640), at(1.397, .648, .610), .036, .0075, 3.5)
    faces += lathe(at(1.397, .648, .610), at(1.397, .668, .606), ((0, .050), (1, .042)), "Iron", 18)
    # Drive shaft: flat under the floor, then up to the hub, with the boots of both joints.
    inner, bend, hub = at(1.397, .160, .11), at(1.397, .162, .48), at(1.397, .318, .655)
    faces += rod(inner, bend, .019, "Aluminium", 12)
    faces += rod(bend, hub, .019, "Aluminium", 12)
    # The inner joint's boot, and a smaller one where the shaft turns up.
    for start, end, size in ((at(1.397, .160, .104), at(1.397, .1605, .21), 1.0),
                             (at(1.397, .1618, .462), at(1.397, .193, .515), .66)):
        profile = ((0, .040), (.3, .038), (.45, .029), (.6, .035), (.75, .026), (1, .022))
        faces += lathe(start, end, [(t, r * size) for t, r in profile], "Rubber", 14)
    faces += lathe(at(1.397, .272, .606), at(1.397, .312, .649), ((0, .024), (.4, .040), (1, .044)),
                   "Rubber", 14)
    # Tie rod from the steering rack.
    faces += rod(at(1.27, .178, .34), at(1.285, .30, .652), .012, "Aluminium", 8)
    faces += rod(at(1.27, .178, .24), at(1.27, .178, .36), .024, "Rubber", 12)
    return faces


def rear_gear(side):
    """One side of the rear multi-link axle: three links, spring and damper."""
    def at(x, h, z):
        return (x, h, side * z)

    faces = []
    # Trailing arm, upper lateral link and the lower link that carries the spring.
    faces += rod(at(-.90, .168, .52), at(-1.27, .210, .650), .027, "Iron", 10)
    faces += rod(at(-.93, .168, .52), at(-.87, .168, .52), .036, "Rubber", 12)
    faces += rod(at(-1.18, .178, .43), at(-1.30, .275, .652), .017, "Iron", 8)
    faces += rod(at(-1.42, .175, .30), at(-1.415, .190, .645), .026, "Iron", 10)
    faces += rod(at(-1.415, .190, .645), at(-1.33, .215, .655), .022, "Iron", 10)
    faces += lathe(at(-1.418, .195, .640), at(-1.418, .222, .640), ((0, .046), (1, .044)), "Iron", 18)
    faces += coil(at(-1.418, .228, .640), at(-1.418, .452, .640), .030, .0075, 5.5)
    faces += lathe(at(-1.418, .452, .638), at(-1.418, .478, .636), ((0, .040), (1, .030)), "Rubber", 18)
    # Damper.
    faces += rod(at(-1.21, .215, .645), at(-1.195, .38, .645), .022, "Aluminium", 14)
    faces += rod(at(-1.196, .372, .645), at(-1.18, .56, .640), .010, "Iron", 8)
    faces += rod(at(-1.30, .25, .655), at(-1.21, .215, .645), .018, "Iron", 8)
    return faces


def running_gear():
    """The faces of the "RunningGear" node."""
    faces = []
    for side in (-1, 1):
        faces += front_gear(side) + rear_gear(side)
        # Side members of the two subframes.
        z = sorted((side * .385, side * .455))
        faces += beam((1.094, 1.536), (.188, .2025), z, "Iron")
        z = sorted((side * .27, side * .33))
        faces += beam((-1.45, -1.14), (.180, .198), z, "Iron")
    # Crossmembers.
    faces += beam((1.09, 1.17), (.150, .192), (-.46, .46), "Iron")
    faces += beam((1.49, 1.55), (.158, .196), (-.46, .46), "Iron")
    faces += beam((-1.22, -1.14), (.182, .196), (-.47, .47), "Iron")
    faces += beam((-1.47, -1.40), (.176, .197), (-.33, .33), "Iron")
    # Differential under the gearbox, the steering rack and the anti-roll bar.
    faces += pad((1.397, .166, 0.0), (.085, .036, .125), "Aluminium", segments=20)
    faces += rod((1.27, .178, -.26), (1.27, .178, .26), .017, "Aluminium", 10)
    faces += sweep(smooth_path(((1.397, .180, -.56), (1.48, .145, -.50), (1.53, .140, -.30),
                                (1.53, .140, .30), (1.48, .145, .50), (1.397, .180, .56))), .011,
                   "Aluminium", 8)
    return faces


def caliper(x, side):
    """The caliper and the hub carrier of the wheel at `x`, standing still while it turns."""
    centre = Vector((x, WHEEL_RADIUS, side * WHEEL_Z))

    def at(dx, up, outwards):
        return tuple(centre + Vector((dx, up, outwards * side)))

    # Over the rear side of the front discs and the front side of the rear ones.
    middle = math.radians(168 if x > 0 else 12)
    rings = []
    for n in range(9):
        angle = middle + math.radians(-34 + 68 * n / 8)
        grow = .7 if n in (0, 8) else 1.0
        low, high = .155 - .034 * grow, .155 + .037 * grow
        near, far = .013 - .028 * grow, .013 + .033 * grow
        section_ = ((low, near + .006), (low, far - .006), (low + .008, far), (high - .008, far),
                    (high, far - .008), (high, near + .008), (high - .008, near), (low + .008, near))
        rings.append([at(r * math.cos(angle), r * math.sin(angle), z) for r, z in section_])
    faces = tube(rings, lambda r, s: "Paint")
    for turn in (-18, 18):  # piston housings and their pins
        a = middle + math.radians(turn)
        dx, up = .158 * math.cos(a), .158 * math.sin(a)
        faces += rod(at(dx, up, -.040), at(dx, up, -.012), .026, "Aluminium", 14)
        faces += rod(at(dx, up, .044), at(dx, up, .050), .010, "Aluminium", 8)
    # Carrier: the bearing housing with its flange and arms to the caliper, the ball joint
    # and the strut or links.
    faces += lathe(at(0, 0, -.135), at(0, 0, -.001), ((0, .040), (.5, .052), (.8, .052), (.81, .068),
                                                      (1, .068)), "Iron", 20)
    for turn in (-24, 24):
        a = middle + math.radians(turn)
        faces += rod(at(0, 0, -.045), at(.14 * math.cos(a), .14 * math.sin(a), -.022), .016, "Iron", 8)
    faces += rod(at(0, 0, -.105), at(0, -.118, -.125), .022, "Iron", 10)
    faces += rod(at(0, 0, -.108), at(0, .095, -.128), .022, "Iron", 10)
    return faces


# Blender side.

MATERIALS = {  # linear colour, roughness, metallic
    "Paint": ((0.50, 0.022, 0.018), 0.3, 0.15),
    "Glass": ((0.035, 0.05, 0.06), 0.06, 0.0),
    "Inner": ((0.015, 0.015, 0.015), 0.9, 0.0),
    "Trim": ((0.012, 0.012, 0.013), 0.5, 0.0),
    "Chrome": ((0.55, 0.56, 0.58), 0.2, 0.8),
    "Headlight": ((0.13, 0.15, 0.17), 0.06, 0.7),
    "Taillight": ((0.22, 0.004, 0.004), 0.12, 0.0),
    "Tyre": ((0.012, 0.012, 0.012), 0.85, 0.0),
    "Hub": ((0.42, 0.43, 0.45), 0.3, 0.7),
    "Disc": ((0.20, 0.19, 0.18), 0.45, 0.8),  # brake discs
    # The cabin, in shadow most of the time.
    "Jamb": ((0.34, 0.015, 0.012), 0.35, 0.15),
    "Lining": ((0.34, 0.32, 0.28), 0.8, 0.0),
    "Seat": ((0.30, 0.17, 0.085), 0.75, 0.0),
    "Dash": ((0.075, 0.08, 0.092), 0.6, 0.0),
    "Floor": ((0.024, 0.022, 0.02), 0.9, 0.0),
    # The engine bay, which also uses "Paint".
    "Aluminium": ((0.36, 0.37, 0.39), 0.45, 0.8),
    "Iron": ((0.075, 0.072, 0.068), 0.6, 0.5),
    "Plastic": ((0.022, 0.023, 0.027), 0.55, 0.0),
    "Rubber": ((0.007, 0.007, 0.007), 0.8, 0.0),
    "Battery": ((0.025, 0.055, 0.17), 0.45, 0.0),
    "Reservoir": ((0.55, 0.53, 0.40), 0.35, 0.0),
    "Accent": ((0.75, 0.42, 0.01), 0.45, 0.0),
}


def to_blender(p):
    """Car frame with the height above ground to Blender's Z-up frame."""
    return Vector((p[0], -p[2], p[1] - GROUND))


def material(name):
    colour, roughness, metallic = MATERIALS[name]
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = mat.node_tree.nodes["Principled BSDF"]
    shader.inputs["Base Color"].default_value = (*colour, 1.0)
    shader.inputs["Roughness"].default_value = roughness
    shader.inputs["Metallic"].default_value = metallic
    mat.diffuse_color = (*colour, 1.0)
    return mat


def add_object(collection, parent, name, origin, faces, materials, sharp=()):
    """`faces` is a list of (points, material name); points are in the car frame with the
    height above ground. Equal positions become one vertex. `sharp` holds position pairs."""
    used = [m for m in MATERIALS if any(f[1] == m for f in faces)]
    place = to_blender(origin)
    index, verts, polys = {}, [], []

    def vertex(p):
        key = tuple(round(c, 5) for c in p)
        if key not in index:
            index[key] = len(verts)
            verts.append(to_blender(p) - place)
        return index[key]

    slots = []
    for points, mat in faces:
        poly = []
        for p in points:
            v = vertex(p)
            if v not in poly:
                poly.append(v)
        if len(poly) >= 3:
            polys.append(poly)
            slots.append(used.index(mat))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], polys)
    for mat in used:
        mesh.materials.append(materials[mat])
    for polygon, slot in zip(mesh.polygons, slots):
        polygon.material_index = slot
        polygon.use_smooth = True
    if mesh.validate():
        raise RuntimeError(f"{name}: invalid mesh")
    mesh.update()
    mesh.set_sharp_from_angle(angle=math.radians(32))
    wanted = {frozenset((vertex(a), vertex(b))) for a, b in sharp}
    flags = mesh.attributes.get("sharp_edge") or mesh.attributes.new("sharp_edge", "BOOLEAN", "EDGE")
    for edge in mesh.edges:
        if frozenset(edge.vertices) in wanted:
            flags.data[edge.index].value = True
    obj = bpy.data.objects.new(name, mesh)
    obj.location = place - (to_blender_origin(parent) if parent else Vector())
    obj.parent = parent
    collection.objects.link(obj)
    return obj


# The body's panels (crates/engine/src/panels.rs): the faces of the body are split into these
# nodes by bands of x and height, so that the engine reads each face's panel from its node.
# The bands are the car type's `Bands` in crates/engine/src/car_type.rs, and the test is the
# same code in single precision, so that a face lands where those bands put it; keep both in
# step. The faces stay as they are (the same triangles, corners and normals): the body is
# built whole, triangulated the way the glTF exporter does it, and its triangles are shared out.
BODY_PANELS = ("Body_Front", "Body_Rear", "Body_Roof", "Body_Side_L", "Body_Side_R", "Body_Floor")


def f32(x):
    """`x` rounded to single precision, as the engine reads the model."""
    return struct.unpack("<f", struct.pack("<f", x))[0]


def along(points, x):
    """The engine's `car_body::along` in single precision: straight between the points."""
    previous = points[0]
    if x <= previous[0]:
        return previous[1]
    for x1, y1 in points[1:]:
        x0, y0 = previous
        if x <= x1:
            return f32(y0 + f32(f32(f32(y1 - y0) * f32(x - x0)) / f32(x1 - x0)))
        previous = (x1, y1)
    return previous[1]


def body_panel(bands, corners):
    """The engine's `Bands::body`: the panel node of a body triangle, corners in the car frame
    (single precision values)."""
    x, y, z = (f32(f32(f32(a + b) + c) / 3.0) for a, b, c in zip(*corners))
    height = f32(y + f32(0.845))
    side = "Body_Side_L" if z < 0.0 else "Body_Side_R"
    slack = f32(0.02)
    if height < f32(along(bands["floor_edge"], x) + f32(0.04)) and abs(z) < f32(0.6):
        return "Body_Floor"
    if x > bands["cowl_x"]:
        frame = x < bands["cowl_top_x"] and height > f32(along(bands["window_base"], x) + slack)
        return side if frame else "Body_Front"
    if (bands["roof_rear_x"] <= x < bands["wind_top_x"]
            and height > f32(along(bands["roof_rail"], x) - slack)
            and abs(z) < f32(f32(0.875) * along(bands["rail_half_width"], x))):
        return "Body_Roof"
    if x < bands["post_r_x"] and (not bands["rear_end_below_window"]
                                  or height < f32(along(bands["window_base"], x) + slack)):
        return "Body_Rear"
    return side


def single(bands):
    """The bands with every number in single precision, as the engine has them."""
    return {key: [(f32(a), f32(b)) for a, b in value] if isinstance(value, list)
            else value if isinstance(value, bool) else f32(value)
            for key, value in bands.items()}


def split_body(collection, body, bands):
    """Replaces the object `body` by one object per panel (`BODY_PANELS`) with the same
    origin, parent and materials. Each triangle keeps its corners, their order and their
    normals; vertices on a border between panels are in both, at the same position."""
    bands = single(bands)
    mesh = body.data
    mesh.calc_loop_triangles()
    normals = [tuple(n.vector) for n in mesh.corner_normals]
    shares = {name: [] for name in BODY_PANELS}
    for triangle in mesh.loop_triangles:
        corners = [mesh.vertices[v].co for v in triangle.vertices]
        # Blender's Z-up frame to the car frame (exact: a swap and a sign).
        name = body_panel(bands, [(c.x, c.z, -c.y) for c in corners])
        shares[name].append(triangle)
    for name, triangles in shares.items():
        if not triangles:
            raise RuntimeError(f"{name}: no faces")
        slots = sorted({t.material_index for t in triangles})
        index, verts, polys, loop_normals = {}, [], [], []
        for triangle in triangles:
            poly = []
            for v, loop in zip(triangle.vertices, triangle.loops):
                if v not in index:
                    index[v] = len(verts)
                    verts.append(mesh.vertices[v].co.copy())
                poly.append(index[v])
                loop_normals.append(normals[loop])
            polys.append(poly)
        part = bpy.data.meshes.new(name)
        part.from_pydata(verts, [], polys)
        for slot in slots:
            part.materials.append(mesh.materials[slot])
        for polygon, triangle in zip(part.polygons, triangles):
            polygon.material_index = slots.index(triangle.material_index)
            polygon.use_smooth = True
        if part.validate():
            raise RuntimeError(f"{name}: invalid mesh")
        # Free corner normals, stored as given (a split custom normal would be rounded).
        free = part.attributes.new("custom_normal", "FLOAT_VECTOR", "CORNER")
        free.data.foreach_set("vector", [c for n in loop_normals for c in n])
        obj = bpy.data.objects.new(name, part)
        obj.location = body.location.copy()
        obj.parent = body.parent
        collection.objects.link(obj)
    bpy.data.objects.remove(body)
    bpy.data.meshes.remove(mesh)

# `CROSSOVER_PANELS` in crates/engine/src/car_type.rs (heights above the ground).
BODY_BANDS = {
    "floor_edge": [(-2.25, 0.34), (-2.15, 0.315), (-1.9, 0.275), (0.0, 0.26), (1.9, 0.265),
                   (2.15, 0.29), (2.25, 0.31)],
    "window_base": [(-2.25, 1.12), (-2.15, 1.13), (-1.9, 1.16), (-1.5, 1.175), (-1.0, 1.17),
                    (0.0, 1.145), (0.8, 1.115), (1.0, 1.10), (1.15, 1.08), (1.4, 1.035),
                    (1.7, 0.985), (2.0, 0.935), (2.15, 0.91), (2.25, 0.90)],
    "roof_rail": [(-2.25, 1.52), (-2.1, 1.54), (-1.9, 1.555), (-1.6, 1.565), (-1.0, 1.57),
                  (0.0, 1.565), (0.14, 1.56), (0.35, 1.505), (0.6, 1.40), (0.8, 1.29),
                  (0.97, 1.17), (1.15, 1.14), (1.4, 1.11), (1.8, 1.075), (2.1, 1.03),
                  (2.25, 1.005)],
    "rail_half_width": [(-2.25, 0.60), (-2.05, 0.655), (-1.6, 0.695), (-1.0, 0.70), (0.1, 0.70),
                        (0.5, 0.735), (0.9, 0.775), (1.1, 0.785), (1.4, 0.77), (1.8, 0.735),
                        (2.1, 0.68), (2.25, 0.64)],
    "cowl_x": 0.97,
    "cowl_top_x": 1.15,
    "wind_top_x": 0.27,
    "roof_rear_x": -2.3,
    "post_r_x": -1.82,
    "rear_end_below_window": True,
}

def to_blender_origin(obj):
    """World position of an object in an unrotated hierarchy."""
    total = Vector()
    while obj:
        total += obj.location
        obj = obj.parent
    return total


def origins():
    """Hinge or centre of each node: car frame with the height above ground."""
    def side(x, h, z_sign):
        return (x, h, z_sign * surface_z(x, h))

    result = {
        "Body": (0.0, GROUND, 0.0),
        "Hood": (1.15, H7(1.15), 0.0),  # rear edge
        "Trunk": (-2.015, H7(-2.015), 0.0),  # top edge: the front of the lip over the roof
        "Bumper_F": (2.29, .50, 0.0),
        "Bumper_R": (-2.24, .50, 0.0),
    }
    for letter, sign in (("L", -1), ("R", 1)):
        result["Door_" + letter] = side(.94, 1.0, sign)  # front edge
        result["Door_R" + letter] = side(-.22, 1.02, sign)
        result["Fender_F" + letter] = side(1.40, .90, sign)
    return result


def build():
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj)
    for blocks in (bpy.data.meshes, bpy.data.materials, bpy.data.cameras, bpy.data.lights,
                   bpy.data.collections):
        for block in list(blocks):
            blocks.remove(block)

    collection = bpy.data.collections.new("Car")
    bpy.context.scene.collection.children.link(collection)
    root = bpy.data.objects.new("Car", None)
    collection.objects.link(root)
    materials = {name: material(name) for name in MATERIALS}

    points, faces = body_surface()
    inner = inner_surfaces(points, faces)
    shell = faces
    SKIN[:] = [[p.copy() for p in points], faces, vertex_normals(points, faces)]
    faces, sharp = add_gaps(points, faces)
    node_faces = {name: [] for name in origins()}
    node_sharp = {name: [] for name in node_faces}
    edge_part = {}
    for quad, part, mat in faces:
        node_faces[part].append(([points[i] for i in quad], mat))
        for n in range(len(quad)):
            edge = frozenset((quad[n], quad[(n + 1) % len(quad)]))
            if edge in sharp:
                edge_part.setdefault(edge, set()).add(part)
    for edge, parts in edge_part.items():
        a, b = (points[i] for i in edge)
        for part in parts:
            node_sharp[part].append((a, b))
    node_faces["Body"] += inner
    for name, extra in details(points, shell).items():
        node_faces[name] += extra
    node_faces["Body"] += door_frames(SKIN[0], shell)
    for name, card in door_cards().items():
        node_faces[name] += card

    objects = {}
    for name, origin in origins().items():
        objects[name] = add_object(collection, root, name, origin, node_faces[name], materials,
                                   node_sharp[name])
    split_body(collection, objects.pop("Body"), BODY_BANDS)
    add_object(collection, root, "Interior", (0.0, GROUND, 0.0), interior(), materials)
    bay, block = engine_bay(SKIN[0], shell)
    add_object(collection, root, "EngineBay", (0.0, GROUND, 0.0), bay, materials)
    add_object(collection, root, "Engine", (0.0, GROUND, 0.0), block, materials)
    tree = BVHTree.FromPolygons(SKIN[0], [f[0] for f in shell])
    add_object(collection, root, "Underbody", (0.0, GROUND, 0.0), underbody(tree), materials)
    add_object(collection, root, "RunningGear", (0.0, GROUND, 0.0), running_gear(), materials)
    for letter, sign in (("L", -1), ("R", 1)):
        add_object(collection, objects["Door_" + letter], "Mirror_" + letter,
                   (.80, 1.18, sign * .88), mirror(sign), materials)

    for name, x, sign in (("Wheel_FL", FRONT_AXLE, -1), ("Wheel_FR", FRONT_AXLE, 1),
                          ("Wheel_RL", REAR_AXLE, -1), ("Wheel_RR", REAR_AXLE, 1)):
        centre = Vector((x, WHEEL_RADIUS, sign * WHEEL_Z))
        placed = [([p + centre for p in polygon], mat) for polygon, mat in wheel_faces(sign)]
        add_object(collection, root, name, centre, placed, materials)
        add_object(collection, root, "Caliper" + name[5:], centre, caliper(x, sign), materials)
    return collection


def write_files(collection):
    folder = os.path.dirname(os.path.abspath(__file__))
    paths = bpy.context.preferences.filepaths
    versions, paths.save_version = paths.save_version, 0  # no crossover.blend1
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(folder, "crossover.blend"), compress=True)
    paths.save_version = versions
    bpy.ops.object.select_all(action="DESELECT")
    for obj in collection.objects:
        obj.select_set(True)
    bpy.ops.export_scene.gltf(filepath=os.path.join(folder, "crossover.glb"), export_format="GLB",
                              use_selection=True, export_yup=True)


def report(collection):
    total = 0
    for obj in sorted(collection.objects, key=lambda o: o.name):
        if obj.type == "MESH":
            triangles = sum(len(p.vertices) - 2 for p in obj.data.polygons)
            total += triangles
            print(f"  {obj.name:11} {triangles:6} triangles")
    print(f"  total       {total:6} triangles")


if __name__ == "__main__":
    car = build()
    write_files(car)
    report(car)
