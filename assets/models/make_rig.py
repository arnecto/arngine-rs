"""Gives the soldier and the raider one skeleton and seven animations, and writes them to
soldier_rigged.glb and raider_rigged.glb next to this file, and their rifles with a magazine that
comes off to rifle_parts.glb and raider_rifle_parts.glb. The files without bones stay as they are.

Run: blender --background --factory-startup --python assets/models/make_rig.py
With `-- --no-ao` it leaves out the baked shading (faster, for a look at the movement).

The meshes and textures are built anew by make_soldier.py and make_raider.py. The skeleton is
the same for both, bone by bone, in the A pose of the models: metres, in the file +y up, +x
ahead, +z to the right. Every vertex follows at most four bones.

- `root` lies on the ground and never moves; `hips` hangs on it and carries all else.
- `weapon` hangs on `hand.R`. Its frame is that of rifle.glb and raider_rifle.glb: a rifle put
  there without any turn or offset lies in the hand.
- `magazine` hangs on `weapon` and has the same frame: it only moves in `reload`. The files of the
  parts hold two meshes, `rifle` and `magazine`, both in the frame of the rifle: put the one on the
  bone `weapon`, the other on the bone `magazine`.

Animations, 30 frames a second. Loops end on the pose they begin with, and stay in place:
`idle`, `walk` (for SPEED["walk"] m/s), `run` (SPEED["run"] m/s), `aim`. Once: `shoot` (one shot) and
`reload`, which begin and end with the first pose of `aim`; `death`, which ends lying down.

The movement is computed, not drawn: the paths of the hips, the feet and the rifle are given,
and arms and legs follow them. The left hand holds what each rifle offers there, so the files
differ a little: the soldier has the front grip, the raider the wooden guard.
"""

import math
import os
import sys

import bmesh
import bpy
from mathutils import Matrix, Quaternion, Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import make_raider  # noqa: E402
import make_raider_rifle  # noqa: E402
import make_soldier  # noqa: E402
from make_soldier import AHEAD, GROUND_ROW, SCALE, Mesh, at, build, plate  # noqa: E402

FPS = 30
SPEED = {"walk": 1.2, "run": 3.2}


# The skeleton. Joints are given like the points of the models: side (to the left), row, ahead.

WRIST = at(150.5, 375, 44.5)
D = (at(170, 440, 64) - at(152, 377, 46)).normalized()  # of the left hand: to the finger tips,
F = Vector((1, -.30, 0))
F = (F - D * F.dot(D)).normalized()  # to the thumb,
N = F.cross(D)  # and out of its back


def on_hand(along, wide, out):
    return WRIST + (D * along + F * wide + N * out) * SCALE


MIDDLE = [  # name, parent, head, tail
    ("root", None, Vector((0, 0, 0)), Vector((0, 0, .15))),
    ("hips", "root", at(0, 402, 8), at(0, 368, 9)),
    ("spine", "hips", at(0, 368, 9), at(0, 305, 7)),
    ("chest", "spine", at(0, 305, 7), at(0, 188, 5)),
    ("neck", "chest", at(0, 188, 5), at(0, 160, 14)),
    ("head", "neck", at(0, 160, 14), at(0, 90, 16)),
]
SIDE = [  # of the left side
    ("shoulder", "chest", at(12, 208, 8), at(66, 224, 0)),
    ("upper_arm", "shoulder", at(66, 224, 0), at(105, 293, 5)),
    ("forearm", "upper_arm", at(105, 293, 5), WRIST),
    ("hand", "forearm", WRIST, on_hand(34, 0, 0)),
    ("fingers_01", "hand", on_hand(34, -4.5, 0), on_hand(47, -4.5, -3)),
    ("fingers_02", "fingers_01", on_hand(47, -4.5, -3), on_hand(62, -4.5, -13)),
    ("index_01", "hand", on_hand(33, 14, 0), on_hand(45, 13.5, -3)),
    ("index_02", "index_01", on_hand(45, 13.5, -3), on_hand(58, 13, -12)),
    ("thumb_01", "hand", on_hand(10, 10, -4), on_hand(28, 20.5, -13)),
    ("thumb_02", "thumb_01", on_hand(28, 20.5, -13), on_hand(41, 22, -19)),
    ("thigh", "hips", at(37, 408, 9), at(50.5, 548, 8)),
    ("shin", "thigh", at(50.5, 548, 8), at(60, 690, -8)),
    ("foot", "shin", at(60, 690, -8), at(73, 712, 32)),
    ("toe", "foot", at(73, 712, 32), at(81, 713, 60)),
]


def flipped(p):
    return Vector((p.x, -p.y, p.z))


def columns(x, y, z):
    return Matrix((x, y, z)).transposed()


# The right hand on the grip of a rifle, in the rifle's frame: towards the finger tips, towards
# the thumb, out of the back, and the wrist.
GRIP_F = Vector((.24, 0, .97)).normalized()
GRIP_D = Vector((.97, .10, -.24))
GRIP_D = (GRIP_D - GRIP_F * GRIP_D.dot(GRIP_F)).normalized()
GRIP_N = GRIP_D.cross(GRIP_F)
GRIP_WRIST = Vector((-.012, -.036, -.006)) - GRIP_D * .082


def bones():
    """name -> (parent, head, tail, direction of the bone's z axis or None)."""
    result = {name: (parent, head, tail, None) for name, parent, head, tail in MIDDLE}
    for name, parent, head, tail in SIDE:
        for mark, turned in ((".L", Vector), (".R", flipped)):
            above = parent if parent in result else parent + mark
            result[name + mark] = (above, turned(head), turned(tail), None)
    rest = columns(flipped(D), flipped(F), flipped(N))
    to_world = rest @ columns(GRIP_D, GRIP_F, GRIP_N).transposed()
    origin = flipped(WRIST) - to_world @ GRIP_WRIST
    # y of the bone is up on the rifle, its x is ahead: so its axes are those of the file.
    result["weapon"] = ("hand.R", origin, origin + to_world @ Vector((0, 0, .08)), to_world @ Vector((0, -1, 0)))
    result["magazine"] = ("weapon", *result["weapon"][1:])
    return result


BONES = bones()
HEADS = {name: b[1] for name, b in BONES.items()}


# How the meshes follow the bones.

def smooth(a, b, x):
    t = min(max((x - a) / (b - a), 0.0), 1.0)
    return t * t * (3 - 2 * t)


def sheet(p):
    """side, row, ahead of a point."""
    return p.y / SCALE, GROUND_ROW - p.z / SCALE, p.x / SCALE


def mixed(weights, name, share):
    """`share` of the whole goes to `name`, the rest stays with `weights`."""
    result = {n: w * (1 - share) for n, w in weights.items()}
    result[name] = result.get(name, 0) + share
    return result


def trunk(p, neck=False):
    side, row, _ = sheet(p)
    mark = ".L" if side > 0 else ".R"
    w = mixed({"hips": 1.0}, "spine", smooth(394, 354, row))
    w = mixed(w, "chest", smooth(334, 288, row))
    if neck:
        w = mixed(w, "neck", smooth(206, 180, row))
        return mixed(w, "head", smooth(176, 154, row))
    return mixed(w, "shoulder" + mark, .8 * smooth(20, 62, abs(side)) * smooth(268, 218, row))


def lower(p, most=1.0):
    """Hips and legs down to the ankle; `most` limits what a thigh gets."""
    side, row, _ = sheet(p)
    w = trunk(p)
    thigh = min(smooth(402, 472, row), most)
    left = smooth(-12, 12, side)
    for mark, share in ((".L", left), (".R", 1 - left)):
        knee = smooth(526, 570, row)
        w["thigh" + mark] = thigh * share * (1 - knee)
        w["shin" + mark] = thigh * share * knee
    for name in ("hips", "spine", "chest"):
        if name in w:
            w[name] *= 1 - thigh
    return w


def boot(p):
    side, row, ahead = sheet(p)
    mark = ".L" if side > 0 else ".R"
    forward = (ahead + 8) * math.cos(math.radians(16)) + (abs(side) - 61) * math.sin(math.radians(16))
    w = mixed({"shin" + mark: 1.0}, "foot" + mark, smooth(672, 698, row + .45 * max(forward - 22, 0)))
    return mixed(w, "toe" + mark, smooth(34, 50, forward) * smooth(690, 700, row + .3 * max(forward - 30, 0)))


def arm(p, near):
    """A sleeve; `near` is the distance to the seam at the shoulder."""
    side = p.y
    mark = ".L" if side > 0 else ".R"
    q = Vector((p.x, abs(side), p.z))
    shoulder, elbow = HEADS["upper_arm.L"], HEADS["forearm.L"]
    a, b = (elbow - shoulder).normalized(), (WRIST - elbow).normalized()
    fold = smooth(-.055, .055, (q - elbow).dot((a + b).normalized()))
    wrist = smooth(-.022, .016, (q - WRIST).dot(b))
    along = {"upper_arm" + mark: 1 - fold, "forearm" + mark: fold * (1 - wrist), "hand" + mark: fold * wrist}
    share = .5 + .5 * smooth(0, .095, near)
    w = {n: v * (1 - share) for n, v in trunk(p).items()}
    for n, v in along.items():
        w[n] = w.get(n, 0) + v * share
    return w


def glove(p, name):
    mark = ".L" if p.y > 0 else ".R"
    q = Vector((p.x, abs(p.y), p.z)) - WRIST
    along, wide = q.dot(D) / SCALE, q.dot(F) / SCALE
    if name == "thumb":
        w = mixed({"hand" + mark: 1.0}, "thumb_01" + mark, smooth(8, 18, along))
        return mixed(w, "thumb_02" + mark, smooth(24, 33, along))
    if name in ("palm", "knuckles"):
        b = (WRIST - HEADS["forearm.L"]).normalized()
        w = mixed({"forearm" + mark: 1.0}, "hand" + mark, smooth(-.022, .016, q.dot(b)))
        return w
    finger = "index" if wide > 9.2 else "fingers"
    w = mixed({"hand" + mark: 1.0}, finger + "_01" + mark, smooth(31, 38, along))
    return mixed(w, finger + "_02" + mark, smooth(43, 51, along))


def key(p):
    return tuple(round(v, 5) for v in p)


def pieces(faces):
    """The faces in connected pieces: lists of their numbers."""
    parent = {}

    def find(k):
        while parent[k] != k:
            parent[k] = parent[parent[k]]
            k = parent[k]
        return k
    for points, *_ in faces:
        keys = [key(p) for p in points]
        for k in keys:
            parent.setdefault(k, k)
        for k in keys[1:]:
            parent[find(k)] = find(keys[0])
    groups = {}
    for n, (points, *_) in enumerate(faces):
        groups.setdefault(find(key(points[0])), []).append(n)
    return list(groups.values())


CLOTH = {"torso", "arm", "leg", "jacket", "sleeve", "waist", "neck", "lining"}
SLEEVE = {"arm", "sleeve"}
ON_CLOTH = {"pocket", "flap", "sleeve pocket", "chest pocket", "jacket flap", "collar"}
LONG = .20  # a piece longer than this (m) bends, a shorter one is stiff


def follow(mesh, groups):
    """For every vertex, by its key, what it follows. `groups` tells the part of each face."""
    weights = {}
    seam = {}  # of the sleeves, where their points are those of the body
    owner = {}
    for (points, _, island, _), group in zip(mesh.faces, groups):
        if island["name"] in CLOTH - {"lining"}:
            for p in points:
                owner.setdefault(key(p), set()).add(island["name"])
    for k, names in owner.items():
        if names & SLEEVE and names - SLEEVE:
            seam[k] = Vector(k)
    ring = {True: [p for p in seam.values() if p.y > 0], False: [p for p in seam.values() if p.y < 0]}

    def near(p):
        return min((p - q).length for q in ring[p.y > 0])

    def body(p, reach=.5):
        """The trunk of the clothes, which gives way to the arm near the seam."""
        share = reach * (1 - smooth(0, .080, near(p)))
        return mixed(lower(p, .45), "upper_arm" + (".L" if p.y > 0 else ".R"), share)

    for piece in pieces(mesh.faces):
        names = {mesh.faces[n][2]["name"] for n in piece}
        group = groups[piece[0]]
        points = {key(p): p for n in piece for p in mesh.faces[n][0]}
        middle = sum(points.values(), Vector()) / len(points)
        size = max(max(p[i] for p in points.values()) - min(p[i] for p in points.values()) for i in range(3))
        side, row, _ = sheet(middle)
        on_arm = abs(side) > 80 and row < 388
        if group == "head":
            rule = lambda p, k: trunk(p, True) if sheet(p)[1] > 150 else {"head": 1.0}  # noqa: E731
            if "neck" not in names and "mask" not in names and "scarf end" not in names and size < .3 and row < 168:
                rule = lambda p, k: {"head": 1.0}  # noqa: E731
        elif group in ("backpack",) or names & {"carrier back", "carrier front"}:
            rule = lambda p, k: {"chest": 1.0}  # noqa: E731
        elif names & {"palm", "knuckles", "finger", "finger tip"}:
            q = Vector((middle.x, abs(middle.y), middle.z)) - WRIST
            thumb = not names & {"palm", "knuckles"} and q.dot(D) / SCALE < 40 and q.dot(F) / SCALE > 15.5
            name = "thumb" if thumb else "palm" if names & {"palm", "knuckles"} else "finger"
            rule = lambda p, k, name=name: glove(p, name)  # noqa: E731
        elif names & {"boot", "sole", "lace"}:
            rule = lambda p, k: boot(p)  # noqa: E731
        elif names & CLOTH and names != {"lining"}:
            def rule(p, k):
                if k in seam:
                    return arm(p, 0)
                if owner.get(k, set()) & SLEEVE or abs(sheet(p)[0]) > 100:  # the lining of a cuff too
                    return arm(p, near(p))
                if "neck" in names:
                    return trunk(p, True)
                if "leg" in owner.get(k, ()) or "waist" in owner.get(k, ()) or "torso" in owner.get(k, ()) and sheet(p)[1] > 385:
                    return lower(p)
                return body(p)
        elif names & ON_CLOTH or names == {"lining"}:
            rule = (lambda p, k: arm(p, near(p))) if on_arm else (lambda p, k: lower(p)) if row > 420 else (lambda p, k: body(p))
        elif group == "hood":
            rule = lambda p, k: mixed(trunk(p), "neck", .35 * smooth(215, 175, sheet(p)[1]))  # noqa: E731
        elif "shoulder strap" in names:
            rule = lambda p, k: body(p, .3)  # noqa: E731
        else:
            rule = lambda p, k: lower(p) if row > 400 else lower(p, .45)  # noqa: E731
        stiff = size < LONG and not names & (CLOTH | ON_CLOTH | {"palm", "finger", "finger tip", "boot", "sole", "mask", "strap", "end"})
        fixed = rule(middle, key(middle)) if stiff else None
        for k, p in points.items():
            weights[k] = fixed or rule(p, k)
    # Four bones at most, together 1.
    for k, w in weights.items():
        best = sorted(((v, n) for n, v in w.items() if v > .004), reverse=True)[:4]
        total = sum(v for v, _ in best)
        weights[k] = {n: v / total for v, n in best}
    return weights


def soldier():
    s = make_soldier
    parts = [("clothes", s.clothes()), ("head", s.head()), ("carrier", s.carrier()), ("belt", s.belt()), ("limbs", s.limbs())]
    return s.soldier(), [name for name, part in parts for _ in part.faces]


def raider():
    r = make_raider
    parts = [("clothes", r.jacket()), ("clothes", r.trousers()), ("head", r.head()), ("hood", r.hood()), ("rig", r.rig()),
             ("backpack", r.backpack()), ("belt", r.belt()), ("hands", r.hands()), ("boots", r.boots())]
    return r.raider(), [name for name, part in parts for _ in part.faces]


# The pose. A bone's turn is kept as the turn of its surroundings from the A pose, in the world.

def turned(yaw=0.0, pitch=0.0, roll=0.0):
    """Degrees: to the left, bent ahead, leaning to the right."""
    return (Matrix.Rotation(math.radians(yaw), 3, "Z") @ Matrix.Rotation(math.radians(pitch), 3, "Y")
            @ Matrix.Rotation(math.radians(roll), 3, "X"))


def arc(a, b):
    return a.rotation_difference(b).to_matrix()


def between(a, b, t):
    return a.to_quaternion().slerp(b.to_quaternion(), t).to_matrix()


def limb(start, middle, end, first, target, pole, base):
    """Two bones that reach from `start` for `target`, bent towards `pole`. Gives the turns of both,
    where the middle and the end are, and by how much the target is out of reach."""
    one, two = (middle - first), (end - middle)
    way = target - start
    length = min(way.length, (one.length + two.length) * .9985)
    missed = way.length - length
    way = way.normalized()
    c = (one.length_squared + length**2 - two.length_squared) / (2 * one.length * length)
    c = min(max(c, -1), 1)
    out = (pole - way * pole.dot(way)).normalized()
    knee = start + (way * c + out * math.sqrt(1 - c * c)) * one.length
    upper = arc(base @ one, knee - start) @ base
    low = arc(upper @ two, start + way * length - knee) @ upper
    return upper, low, knee, start + way * length, missed


def twist(turn_, axis):
    """The part of a turn that goes round `axis`."""
    q = turn_.to_quaternion()
    along = Vector((q.x, q.y, q.z)).dot(axis)
    if abs(q.w) + abs(along) < 1e-6:
        return Quaternion()
    return Quaternion((q.w, *(axis * along))).normalized()


REST_HAND = {".L": columns(D, F, N), ".R": columns(flipped(D), flipped(F), flipped(N))}


class Pose:
    """All that an animation says about one frame."""

    def __init__(self):
        self.hips, self.hips_turn = Vector((0, 0, 0)), turned()  # moved by, turned by
        self.spine, self.chest = turned(), turned()  # each more than the one below it
        self.head = turned()  # in the world
        self.shoulders = {".L": turned(), ".R": turned()}
        self.rifle = None  # (turn, place) in the world: columns are ahead, left, up of the rifle
        self.rifle_on_chest = None  # the same, as if the chest were in the A pose
        self.magazine = None  # the same for the magazine, when it is not in the rifle
        self.hands = {}  # ".L": (columns d, f, n, wrist) in the world
        self.poles = {".L": Vector((-.25, .75, -.8)), ".R": Vector((-.25, -.75, -.8))}
        self.curl = {".L": (55, 65, 55, 65), ".R": (62, 72, 30, 34)}  # fingers 1, 2, index 1, 2
        self.thumb = {".L": (20, 25), ".R": (20, 25)}
        self.feet = {}  # mark -> (ankle, turn, turn of the toes)
        self.knees = {".L": Vector((1, .20, 0)), ".R": Vector((1, -.20, 0))}


missed = {}


def chest_of(pose):
    """The turn and the place of the chest."""
    place = HEADS["hips"] + pose.hips + pose.hips_turn @ (HEADS["spine"] - HEADS["hips"])
    turn_ = pose.hips_turn @ pose.spine
    return turn_ @ pose.chest, place + turn_ @ (HEADS["chest"] - HEADS["spine"])


def solved(pose, front, note=""):
    """name -> (turn, place of the head) for every bone. `front` is the hold of the left hand, if the
    pose has no other place for it."""
    g, j = {"root": turned()}, {"root": Vector((0, 0, 0))}

    def hang(name, turn_):
        above = BONES[name][0]
        j[name] = j[above] + g[above] @ (HEADS[name] - HEADS[above])
        g[name] = turn_
    g["hips"], j["hips"] = pose.hips_turn, HEADS["hips"] + pose.hips
    hang("spine", g["hips"] @ pose.spine)
    hang("chest", g["spine"] @ pose.chest)
    hang("neck", between(g["chest"], pose.head, .5))
    hang("head", pose.head)
    if pose.rifle_on_chest:
        turn_, place = pose.rifle_on_chest
        pose.rifle = g["chest"] @ turn_, j["chest"] + g["chest"] @ (place - HEADS["chest"])
    turn_, place = pose.rifle
    hands = {".R": (turn_ @ columns(GRIP_D, GRIP_F, GRIP_N), place + turn_ @ GRIP_WRIST), ".L": put(pose.rifle, front), **pose.hands}
    for mark in (".L", ".R"):
        hang("shoulder" + mark, g["chest"] @ pose.shoulders[mark])
        hand, wrist = hands[mark]
        names = [n + mark for n in ("upper_arm", "forearm", "hand")]
        hang(names[0], turned())
        s, e, w = (HEADS[n] for n in names)
        upper, low, elbow, end, miss = limb(j[names[0]], e, w, s, wrist, g["chest"] @ pose.poles[mark], g["shoulder" + mark])
        missed[note + mark] = max(missed.get(note + mark, 0), miss)
        palm = hand @ REST_HAND[mark].transposed()
        axis = (end - elbow).normalized()
        half = Quaternion().slerp(twist(palm @ low.transposed(), axis), .55).to_matrix()
        g[names[0]], g[names[1]], g[names[2]] = upper, half @ low, palm
        j[names[1]], j[names[2]] = elbow, end
        f, back = hand.col[1], hand.col[2]
        d = hand.col[0]
        axis = d.cross(-back)
        a, b, c, e = pose.curl[mark]
        for finger, first, second in (("fingers", a, b), ("index", c, e)):
            hang(finger + "_01" + mark, Matrix.Rotation(math.radians(first), 3, axis) @ palm)
            hang(finger + "_02" + mark, Matrix.Rotation(math.radians(first + second), 3, axis) @ palm)
        # The thumb closes over the palm.
        over = Matrix.Rotation(math.radians(pose.thumb[mark][0]), 3, f.cross(-back))
        hang("thumb_01" + mark, over @ palm)
        hang("thumb_02" + mark, Matrix.Rotation(math.radians(pose.thumb[mark][1]), 3, axis) @ over @ palm)

        names = [n + mark for n in ("thigh", "shin", "foot")]
        hang(names[0], turned())
        ankle, foot, toes = pose.feet[mark]
        s, e, w = (HEADS[n] for n in names)
        upper, low, knee, end, miss = limb(j[names[0]], e, w, s, ankle, pose.knees[mark], g["hips"])
        missed[note + " foot" + mark] = max(missed.get(note + " foot" + mark, 0), miss)
        g[names[0]], g[names[1]], g[names[2]] = upper, low, foot
        j[names[1]], j[names[2]] = knee, end
        hang("toe" + mark, toes)
    hang("weapon", g["hand.R"])
    hang("magazine", g["weapon"])
    if pose.magazine:
        # In the A pose the axes of the rifle are those of the bone: ahead, up, right.
        axes = BONES["weapon"]
        up, right = (axes[2] - axes[1]).normalized(), axes[3]
        turn_, j["magazine"] = pose.magazine
        g["magazine"] = turn_ @ columns(up.cross(right), -right, up).transposed()
    return {n: (g[n], j[n]) for n in g}


# Holds of the left hand, in the frame of the rifle: d, f, n and the wrist.

def hold(d, n, palm, reach=.080):
    d, n = Vector(d).normalized(), Vector(n)
    n = (n - d * n.dot(d)).normalized()
    return columns(d, d.cross(n), n), Vector(palm) - d * reach


HOLDS = {
    "soldier": {"front": hold((.96, -.10, -.10), (0, 1, 0), (.262, .038, .006)), "magazine": hold((.92, -.10, .10), (.0, 1, .1), (.118, .036, -.085))},
    "raider": {"front": hold((.62, -.72, .22), (.05, .25, -1), (.248, .010, .018)), "magazine": hold((.92, -.10, .25), (.0, 1, .1), (.135, .036, -.085))},
}


def put(rifle, held):
    turn_, place = rifle
    return turn_ @ held[0], place + turn_ @ held[1]


def pointing(ahead, lean=0.0):
    """The turn of a rifle that points along `ahead`, leaning to its right by `lean` degrees."""
    x = Vector(ahead).normalized()
    y = Vector((0, 0, 1)).cross(x).normalized()
    return columns(x, y, x.cross(y)) @ Matrix.Rotation(math.radians(lean), 3, "X")


# Feet. A foot is its ankle and its turn; it rolls over the heel or the ball.

ANKLE = {".L": HEADS["foot.L"], ".R": HEADS["foot.R"]}
OUT = 16  # degrees that the feet of the models point outwards


def foot(mark, ahead, side, out, pitch=0.0, high=0.0, bend=None):
    """The rolled foot whose ankle would be at `ahead`, `side` if it stood flat. `pitch` is positive on
    the toes. The toes stay flat while the heel is up, or are turned by `bend`."""
    sign = 1 if mark == ".L" else -1
    yaw = turned(sign * (out - OUT))
    ankle = Vector((ahead, sign * side, ANKLE[mark].z))
    rest = ANKLE[mark]
    ball = HEADS["toe" + mark] - rest
    ball.z = -rest.z
    heel = Vector((-.080, 0, -rest.z))
    pivot = yaw @ (ball if pitch > 0 else heel)
    direction = yaw @ turned(sign * OUT)
    roll = direction @ turned(0, pitch, 0) @ direction.transposed()
    place = ankle + pivot - roll @ pivot + Vector((0, 0, high))
    toes = direction @ turned(0, min(pitch, 0) if bend is None else bend, 0) @ direction.transposed()
    return place, roll @ yaw, toes @ yaw


def curve(t, keys):
    """A smooth way through (time, value) keys; at rest at both ends."""
    if t <= keys[0][0]:
        return keys[0][1]
    for n, (low, high) in enumerate(zip(keys, keys[1:])):
        if t <= high[0]:
            def slope(i):
                if i in (0, len(keys) - 1):
                    return low[1] * 0
                (a, p), (_, q), (b, r) = keys[i - 1:i + 2]
                if isinstance(q, (int, float)) and (q - p) * (r - q) <= 0:
                    return 0.0
                return (r - p) * (1 / (b - a))
            span = high[0] - low[0]
            u = (t - low[0]) / span
            return (low[1] * (2 * u**3 - 3 * u**2 + 1) + slope(n) * (span * (u**3 - 2 * u**2 + u))
                    + high[1] * (3 * u**2 - 2 * u**3) + slope(n + 1) * (span * (u**3 - u**2)))
    return keys[-1][1]


def wave(t, shift=0.0, times=1):
    return math.cos(2 * math.pi * (times * t - shift * times))


# The animations: name -> (frames, is a loop, function of the frame).

READY = (pointing((.44, .80, -.40), 12), Vector((.285, -.115, 1.175)))


def standing(pose, wide=.150):
    pose.feet = {".L": foot(".L", .045, wide, 14), ".R": foot(".R", -.075, wide, 26)}


def idle(who, frame, count):
    t = frame / count
    p = Pose()
    breath, sway = wave(t, .5, 2), wave(t, .25)
    p.hips = Vector((-.012, .012 * sway, -.022 + .003 * breath))
    p.hips_turn = turned(-4, 0, 1.2 * sway)
    p.spine, p.chest = turned(0, 2.0, -.8 * sway), turned(1, 2.5 - 1.0 * breath, -.8 * sway)
    p.head = turned(5 * wave(t, .35), 2 + .6 * breath, 0)
    lift = 1.6 * breath
    p.shoulders = {".L": turned(-6, 0, lift + 1), ".R": turned(4, 0, -lift - 1)}
    p.rifle_on_chest = READY[0] @ turned(0, .8 * breath), READY[1] + Vector((0, 0, .004 * breath))
    standing(p)
    return p


def gait(phase, mark, stance, reach, middle, side, out, strike, push, lift, kick):
    """The foot at `phase` of its step: on the ground, going back evenly, up to `stance`, then in the air."""
    def ground(u):
        pitch = strike * (1 - smooth(0, .20, u)) + push * smooth(.50, 1.0, u) * (.35 + .65 * u)
        return foot(mark, middle + reach * (1 - 2 * u), side, out, pitch), pitch
    if phase < stance:
        return ground(phase / stance)[0]
    w = (phase - stance) / (1 - stance)
    step = .02
    (a, _, _), pa = ground(1)
    (b, _, _), pb = ground(0)
    ratio = (1 - stance) / stance
    va, vb = (a - ground(1 - step)[0][0]) * (ratio / step), (ground(step)[0][0] - b) * (ratio / step)
    place = (a * (2 * w**3 - 3 * w**2 + 1) + va * (w**3 - 2 * w**2 + w) + b * (3 * w**2 - 2 * w**3) + vb * (w**3 - w**2))
    place.z += lift * math.sin(math.pi * w) ** 2 + kick * math.sin(math.pi * min(w * 1.7, 1)) ** 2
    pitch = curve(w, [(0, pa), (.12, pa * 1.05), (.55, .25 * pa), (.85, pb), (1, pb)])
    _, turn_, _ = foot(mark, 0, side, out, pitch)
    bent = curve(w, [(0, 0.0), (.35, pitch), (1, pitch)]) if w < .35 else pitch
    _, _, toes = foot(mark, 0, side, out, 0, 0, bent)
    # Nothing of the sole goes into the ground.
    rest, ball = ANKLE[mark], HEADS["toe" + mark]
    tip = ball + turned(OUT if mark == ".L" else -OUT) @ Vector((.105, 0, 0))
    heel = rest + Vector((-.080, 0, 0))
    flat = [Vector((p.x, p.y, 0)) for p in (heel, ball, tip)]
    lows = [(turn_ @ (flat[0] - rest)).z, (turn_ @ (flat[1] - rest)).z]
    lows.append((turn_ @ (ball - rest) + toes @ (flat[2] - ball)).z)
    place.z = max(place.z, -min(lows) + .012 * math.sin(math.pi * w) ** 2)
    return place, turn_, toes


def walk(who, frame, count):
    t = frame / count
    p = Pose()
    stance = .60
    reach = SPEED["walk"] * count / FPS * stance / 2
    p.hips = Vector((.0, .018 * wave(t, .30), -.050 + .015 * wave(t, .30, 2)))
    p.hips_turn = turned(-7 * wave(t, .02), 3, 2.6 * wave(t, .26))
    p.spine, p.chest = turned(5 * wave(t, .02), 1.5, -2.0 * wave(t, .26)), turned(6 * wave(t, .04), 2, -1.0 * wave(t, .26))
    p.head = turned(0, 2 + .8 * wave(t, .1, 2), 0)
    p.shoulders = {".L": turned(-6, 0, 1), ".R": turned(4, 0, -1)}
    p.rifle_on_chest = (READY[0] @ turned(1.5 * wave(t, .1), 1.6 * wave(t, .45, 2), 0),
                        READY[1] + Vector((.004 * wave(t, .1, 2), .006 * wave(t, .1), .007 * wave(t, .42, 2))))
    for mark, shift in ((".L", 0), (".R", .5)):
        p.feet[mark] = gait((t + shift) % 1, mark, stance, reach, -.030, .098, 7, -17, 46, .045, .05)
    return p


def run(who, frame, count):
    t = frame / count
    p = Pose()
    stance = .36
    reach = SPEED["run"] * count / FPS * stance / 2
    p.hips = Vector((.02, .012 * wave(t, .18), -.084 - .032 * wave(t, .19, 2)))
    p.hips_turn = turned(-9 * wave(t, .0), 9, 3.0 * wave(t, .18))
    p.spine, p.chest = turned(8 * wave(t, .0), 5, -2.5 * wave(t, .18)), turned(9 * wave(t, .02), 5, -1.0 * wave(t, .18))
    p.head = turned(0, 6 + 1.5 * wave(t, .2, 2), 0)
    p.shoulders = {".L": turned(-7, 0, 2), ".R": turned(5, 0, -2)}
    p.rifle_on_chest = (pointing((.36, .86, -.28), 12) @ turned(2.5 * wave(t, .1), 3.0 * wave(t, .32, 2), 0),
                        READY[1] + Vector((.006 * wave(t, .1, 2), .012 * wave(t, .1), .010 + .013 * wave(t, .30, 2))))
    for mark, shift in ((".L", 0), (".R", .5)):
        p.feet[mark] = gait((t + shift) % 1, mark, stance, reach, -.06, .080, 5, -6, 52, .11, .20)
    return p


SIGHT = {"soldier": .150, "raider": .131}  # height of the line of sight over the origin of the rifle


def aiming(who, back=0.0, climb=0.0, breath=0.0):
    """The rifle at the shoulder; `back` and `climb` (degrees) are its recoil."""
    p = Pose()
    p.hips = Vector((-.012 - back * .25, 0, -.055))
    p.hips_turn = turned(-22, 3, 0)
    p.spine, p.chest = turned(-4, 5, 0), turned(-3, 6 - 1.2 * climb - .5 * breath, 0)
    p.head = turned(-2, 9 - .8 * climb, 13)
    p.shoulders = {".L": turned(-16, 0, 6), ".R": turned(10, 0, -7)}
    high = 1.584 - SIGHT[who] + .0025 * breath
    p.rifle = pointing((1, 0, math.tan(math.radians(climb + .12 * breath)))), Vector((.352 - back, -.114, high + .25 * back))
    p.poles = {".L": Vector((-.1, .55, -1)), ".R": Vector((-.35, -.75, -.75))}
    p.feet = {".L": foot(".L", .170, .120, 4), ".R": foot(".R", -.190, .150, 42)}
    p.knees = {".L": Vector((1, .10, 0)), ".R": Vector((1, -.55, 0))}
    return p


def aim(who, frame, count):
    return aiming(who, breath=wave(frame / count) - 1)


def shoot(who, frame, count):
    p = aiming(who, curve(frame, [(0, 0.0), (1.5, .026), (3, .020), (8, 0.0), (count, 0.0)]),
               curve(frame, [(0, 0.0), (2, 2.4), (4, 1.7), (9, 0.0), (count, 0.0)]))
    pull = curve(frame, [(0, 0.0), (1, 14.0), (3, 14.0), (6, 0.0), (count, 0.0)])
    p.curl[".R"] = (62, 72, 30 + pull * .4, 34 + pull)
    return p


def blend(a, b, t):
    """Between two (turn, place)."""
    return between(a[0], b[0], t), a[1].lerp(b[1], t)


# The pouch at the left of the chest: a magazine in it, its top up and its front to the middle.
POUCH = columns(Vector((.70, -.70, .14)).normalized(), Vector((.707, .707, 0)), Vector((.70, -.70, .14)).normalized().cross(Vector((.707, .707, 0))))


def reload(who, frame, count):
    p = aiming(who)
    # The rifle comes down from the shoulder, muzzle up and leaning to the left, and goes back.
    away = curve(frame, [(0, 0.0), (12, 1.0), (76, 1.0), (count, 0.0)])
    shake = curve(frame, [(17, 0.0), (20, -1.0), (24, 0.0), (59, 0.0), (61, 1.0), (64, 0.0), (71, 0.0), (73, -1.0), (76, 0.0)])
    low = pointing((.90, .20, .34), -24), Vector((.330, -.120, 1.300 + .012 * shake))
    p.rifle = blend(p.rifle, low, away)
    look = curve(frame, [(10, 0.0), (26, 0.0), (36, 1.0), (42, 1.0), (54, 0.0)])  # at the pouch
    p.head = between(p.head, turned(8 + 8 * look, 24 + 8 * look, 4), away)
    p.chest = turned(-3 + 5 * away, 6, 0)
    p.poles[".R"] = p.poles[".R"].lerp(Vector((-.4, -.8, -.6)), away)
    held = HOLDS[who]
    front = put(p.rifle, held["front"])
    bolt = put(p.rifle, hold((.75, -.55, .35), (.1, .75, .7), (.080, .030, .125)))

    def off(ahead, left, up, rock=0.0):
        return p.rifle[0] @ turned(0, rock), p.rifle[1] + p.rifle[0] @ Vector((ahead, left, up))
    # The way of the magazine: straight out of the soldier's rifle, rocked out of the raider's.
    rock = 0 if who == "soldier" else -16
    seated, pulled, clear = off(0, 0, 0), off(-.045 * math.sin(math.radians(-rock)), 0, -.062, rock), off(.01, .06, -.17, rock)
    turn_, place = chest_of(p)

    def pouch(up):
        inside = Vector((.147, .172, 1.140 + up))
        return turn_ @ POUCH, place + turn_ @ (inside - POUCH @ Vector((.118, 0, -.070)) - HEADS["chest"])
    way = [(17, seated), (20, seated), (24, pulled), (28, clear), (36, pouch(.165)), (40, pouch(0)), (43, pouch(0)), (47, pouch(.165)),
           (55, clear), (59, pulled), (62, seated), (64, seated)]
    if way[0][0] <= frame <= way[-1][0]:
        for (a, one), (b, two) in zip(way, way[1:]):
            if a <= frame <= b:
                p.magazine = blend(one, two, smooth(a, b, frame))
        p.hands[".L"] = put(p.magazine, held["magazine"])
    else:
        grip = put(p.rifle, held["magazine"])
        stops = [(0, front), (8, front), (17, grip), (64, grip), (71, bolt), (75, bolt), (85, front), (count, front)]
        for (a, one), (b, two) in zip(stops, stops[1:]):
            if a <= frame <= b:
                p.hands[".L"] = blend(one, two, smooth(a, b, frame))
    open_ = curve(frame, [(7, 0.0), (12, 1.0), (17, .1), (39, .1), (41.5, .6), (44, .1), (64, .1), (67, 1.0), (71, .6), (76, .7), (81, 1.0), (86, 0.0)])
    p.curl[".L"] = tuple(v * (1 - .7 * open_) for v in p.curl[".L"])
    return p


# How the pack on the back keeps a lying body: the hips higher by so much, the trunk at such a pitch.
LYING = {"soldier": (.033, -78.0), "raider": (.056, -68.0)}


def death(who, frame, count):
    """Hit in the chest: the knees give way, the body sinks back and lies on its pack."""
    p = Pose()
    f = frame
    start = idle(who, 0, 90)
    p.hips = curve(f, [(0, start.hips), (4, Vector((-.05, 0, -.03))), (12, Vector((-.17, .01, -.24))), (20, Vector((-.34, .02, -.60))),
                       (25, Vector((-.42, .03, -.745))), (29, Vector((-.44, .03, -.725))), (34, Vector((-.45, .03, -.742))), (count, Vector((-.45, .03, -.742)))])
    p.hips = p.hips + Vector((0, 0, LYING[who][0] * smooth(20, 30, f)))
    pitch = curve(f, [(0, 0.0), (4, -5.0), (12, -14.0), (20, -34.0), (26, .84 * LYING[who][1]), (30, LYING[who][1]), (count, LYING[who][1])])
    roll = curve(f, [(0, 0.0), (12, -3.0), (30, 5.0), (count, 5.0)])
    p.hips_turn = turned(curve(f, [(0, -4.0), (14, 6.0), (30, 10.0), (count, 10.0)]), pitch, roll)
    p.spine = turned(0, curve(f, [(0, 2.0), (5, -7.0), (13, 14.0), (22, 16.0), (29, -2.0), (count, -1.0)]), 0)
    p.chest = turned(0, curve(f, [(0, 2.5), (5, -9.0), (13, 12.0), (22, 14.0), (29, 0.0), (count, 1.0)]), 0)
    chest, middle = chest_of(p)
    nod = curve(f, [(0, 0.0), (4, 16.0), (10, 24.0), (22, 26.0), (29, -30.0), (33, -20.0), (count, -23.0)])
    p.head = chest @ turned(curve(f, [(0, 0.0), (24, 0.0), (36, 24.0), (count, 24.0)]), nod, 0)
    # The rifle leaves the ready hold and falls beside the body, flat on its left side.
    fallen = columns(Vector((.80, -.60, 0)), Vector((0, 0, -1)), Vector((.60, .80, 0))), Vector((-.52, -.56, .050))
    loose = smooth(9, 29, f)
    held = chest @ READY[0], middle + chest @ (READY[1] - HEADS["chest"])
    out = Vector((.10, -.22, .10)) * math.sin(math.pi * loose)
    p.rifle = blend(held, fallen, loose)
    p.rifle[1].xyz += out
    front = put(held, HOLDS[who]["front"])
    ground = hold((-.35, .92, -.12), (-.25, -.1, .95), (-.72, .53, .060), .080)
    go = smooth(15, 32, f)
    p.hands[".L"] = blend(front, ground, go)
    p.hands[".L"][1].xyz += Vector((.06, 0, .12)) * math.sin(math.pi * go)
    p.curl[".L"] = tuple(v * (1 - .75 * go) for v in p.curl[".L"])
    p.poles = {".L": Vector((-.25, .75, -.8)).lerp(Vector((-.1, .6, -.8)), loose), ".R": Vector((-.25, -.75, -.8)).lerp(Vector((-.1, -.6, -.8)), loose)}
    # The feet stay, then slide away; one knee stays up.
    slide = curve(f, [(16, 0.0), (28, 1.0), (count, 1.0)])
    lift = curve(f, [(14, 0.0), (22, 1.0), (30, 0.0)])
    p.feet = {".L": foot(".L", .045 + .02 * slide, .150 + .02 * slide, 14 + 8 * slide, 0),
              ".R": foot(".R", -.075 + .405 * slide, .150 + .06 * slide, 26 + 20 * slide, -62 * slide, .02 * lift)}
    p.knees = {".L": Vector((1, .35, .4)), ".R": Vector((1, -.45, .5))}
    return p


ANIMATIONS = {"idle": (90, True, idle), "walk": (30, True, walk), "run": (20, True, run), "aim": (90, True, aim), "shoot": (10, False, shoot),
              "reload": (90, False, reload), "death": (42, False, death)}


# Blender side.

def skeleton(name):
    data = bpy.data.armatures.new(name)
    rig = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    for bone, (parent, head, tail, z) in BONES.items():
        edit = data.edit_bones.new(bone)
        edit.head, edit.tail = head, tail
        if z:
            edit.align_roll(z)
        elif abs((tail - head).normalized().x) < .9:
            edit.align_roll(Vector((1, 0, 0)))
        if parent:
            edit.parent = data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    for bone in rig.pose.bones:
        bone.rotation_mode = "QUATERNION"
    return rig


def animate(rig, who):
    rest = {b.name: b.matrix_local.copy() for b in rig.data.bones}
    local = {n: (rest[b[0]].inverted() @ rest[n] if b[0] else rest[n]).inverted() for n, b in BONES.items()}
    rig.animation_data_create()
    for name, (count, loop, function) in ANIMATIONS.items():
        action = bpy.data.actions.new(name)
        rig.animation_data.action = action
        last = {}
        for frame in range(count + 1):
            pose = function(who, frame % count if loop else frame, count)
            placed = solved(pose, HOLDS[who]["front"], f"{who} {name}")
            world = {n: Matrix.Translation(place) @ (turn_ @ rest[n].to_3x3()).to_4x4() for n, (turn_, place) in placed.items()}
            for n, (parent, *_) in BONES.items():
                basis = local[n] @ (world[parent].inverted() @ world[n] if parent else world[n])
                bone = rig.pose.bones[n]
                q = basis.to_quaternion()
                if n in last and last[n].dot(q) < 0:
                    q.negate()
                last[n] = q
                bone.rotation_quaternion = q
                bone.keyframe_insert("rotation_quaternion", frame=frame, group=n)
                if n in ("hips", "magazine"):
                    bone.location = basis.translation
                    bone.keyframe_insert("location", frame=frame, group=n)
        rig.animation_data.action = None
        track = rig.animation_data.nla_tracks.new()
        track.name = name
        strip = track.strips.new(name, 0, action)
        strip.name = name
        track.mute = True
    for bone in rig.pose.bones:
        bone.rotation_quaternion, bone.location = Quaternion(), Vector()


def skinned(who, mesh, groups, **options):
    obj = build(who.capitalize(), mesh, "--no-ao" not in sys.argv, **options)
    weights = follow(mesh, groups)
    rig = skeleton(who.capitalize() + " skeleton")
    layers = {n: obj.vertex_groups.new(name=n) for n in BONES}
    for vertex in obj.data.vertices:
        for n, w in weights[key(vertex.co)].items():
            layers[n].add([vertex.index], w, "REPLACE")
    obj.parent = rig
    obj.modifiers.new("Skeleton", "ARMATURE").object = rig
    return rig, obj


def separate(who, mesh):
    """The rifle and its magazine as two objects with one texture. What the magazine hid is added:
    the dark mouth of the well, and on the magazine its neck with a cartridge."""
    soldiers = who == "soldier"
    name = "rifle magazine" if soldiers else "magazine"
    x0, x1, half, z0, z1 = (.0800, .1400, .0117, .008, .050) if soldiers else (.0840, .1445, .0133, .046, .066)
    mouth, depth = (.0036, .0105) if soldiers else (.0396, .0118)
    body, magazine = Mesh(), Mesh()
    for face in mesh.faces:
        (magazine if face[2]["name"].startswith(name) else body).faces.append(face)
    plate(body, [(x0 + .002, mouth), (x1 - .002, mouth), (x1 - .002, mouth + .0024), (x0 + .002, mouth + .0024)], depth, "metal", .0002, "well")
    plate(magazine, [(x0, z0), (x1, z0), (x1, z1), (x0, z1)], half, "metal", .0010, "neck of the magazine")
    for side in (-1, 1):
        plate(magazine, [(x0 + .003, z1 - .001), (x1 - .016, z1 - .001), (x1 - .019, z1 + .0050), (x0 + .003, z1 + .0050)], .0011, "metal", .0004,
              "part", side * (half - .0024))
    magazine.tube([Vector((x0 + x, 0, z1 + .0022)) for x in (.004, .038, .043, .054)], [.0056, .0056, .0036, .0010], "metal", 9, name="cartridge", axis=AHEAD)

    def flat(colour):
        def work(c):
            c.colour[:] = colour
        return work
    whole = Mesh()
    whole.extend(body)
    # Apart while the shading is baked, or the neck would be black.
    away = Vector((0, 0, -.40))
    whole.faces += [([p + away for p in points], uv, island, copy) for points, uv, island, copy in magazine.faces]
    painters = make_soldier.PAINTERS if soldiers else make_raider_rifle.painters(whole)
    own = {"well": flat((.03, .03, .03)), "well edge": flat((.03, .03, .03)), "well cap": flat((.03, .03, .03))}
    own |= {"cartridge" + end: flat((.62, .47, .20)) for end in ("", " cap", " edge")}
    rifle = build(who.capitalize() + " rifle", whole, "--no-ao" not in sys.argv, {**painters, **own}, {} if not soldiers else make_soldier.DENSITY)
    other = bpy.data.objects.new("magazine", rifle.data.copy())
    bpy.context.scene.collection.objects.link(other)
    for obj, lower_part in ((rifle, False), (other, True)):
        shape = bmesh.new()
        shape.from_mesh(obj.data)
        bmesh.ops.delete(shape, geom=[v for v in shape.verts if (v.co.z < -.25) != lower_part], context="VERTS")
        if lower_part:
            for v in shape.verts:
                v.co -= away
        shape.to_mesh(obj.data)
        shape.free()
    rifle.name = "rifle"
    return rifle, other


def export(objects, file, **options):
    for other in bpy.context.scene.objects:
        other.select_set(other in objects)
    bpy.ops.export_scene.gltf(filepath=os.path.join(os.path.dirname(os.path.abspath(__file__)), file), export_format="GLB", use_selection=True,
                              export_yup=True, export_image_format="JPEG", export_image_quality=92, **options)


def clear():
    for old in [*bpy.data.objects, *bpy.data.actions]:
        (bpy.data.objects if isinstance(old, bpy.types.Object) else bpy.data.actions).remove(old)


def main():
    bpy.context.scene.render.fps = FPS
    for who, make in (("soldier", soldier), ("raider", raider)):
        clear()
        mesh, groups = make()
        options = {} if who == "soldier" else {"painters": make_raider.painters(mesh), "density": make_raider.DENSITY}
        rig, obj = skinned(who, mesh, groups, **options)
        animate(rig, who)
        export((rig, obj), who + "_rigged.glb", export_skins=True, export_influence_nb=4, export_all_influences=False, export_animations=True,
               export_animation_mode="NLA_TRACKS", export_force_sampling=True, export_frame_step=1, export_anim_slide_to_zero=True,
               export_optimize_animation_size=True, export_rest_position_armature=True)
        clear()
        parts = separate(who, make_soldier.rifle() if who == "soldier" else make_raider_rifle.raider_rifle())
        export(parts, "rifle_parts.glb" if who == "soldier" else "raider_rifle_parts.glb", export_animations=False)
    far = {n: round(v * 1000, 1) for n, v in missed.items() if v > .001}
    print("Out of reach (mm):", far or "nothing")


if __name__ == "__main__":
    main()
