"""Builds the raider's rifle, a plain automatic rifle with wooden furniture and a curved magazine,
as one mesh with one material and a 2048 x 2048 colour texture, and writes raider_rifle.glb next
to this file.

Run: blender --background --factory-startup --python assets/models/make_raider_rifle.py
With `-- --no-ao` it leaves out the baked shading (faster, for a look at the shapes).

STAGE 1: the rough form. Each part has one plain colour; the painted texture comes later.

Its layout is a common one, not measured from a real make, and it has no marks. Frame and grip are those of the soldier's rifle in
make_soldier.py, whose tools this script uses: metres, the origin in the middle of the grip, the
muzzle along +x of the file. So either character can hold either rifle in the same way. To be
told from the soldier's rifle at a glance: wood, open sights, no rails, a bent magazine and a
strip of cloth round the stock.
"""

import math
import os
import sys

import bpy
from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
from make_soldier import AHEAD, LEFT, SCALE, Mesh, build, export, oval, plate, turn  # noqa: E402

BORE = .080  # height of the barrel's axis
GAS = .1055  # height of the gas tube's axis

COLOURS = {  # by the name of the island, else by its kind; as in the texture (sRGB)
    "wood": (.46, .255, .135), "metal": (.205, .21, .22), "black": (.135, .13, .13), "grip": (.27, .165, .105),
    "magazine": (.245, .235, .225), "bolt": (.50, .50, .49), "cloth": (.60, .52, .39), "bore": (.03, .03, .03),
}


def section(x, low, high, half, power=2.6, count=14, lean=0.0):
    """A ring across the rifle at `x`, from height `low` to `high`. `lean` pushes its top ahead."""
    middle, tall = (low + high) / 2, (high - low) / 2
    ring = []
    for i in range(count):
        up, side = oval(turn(i, count), tall, tall, half, power)
        ring.append(Vector((x + lean * up, side, middle + up)))
    return ring


def raider_rifle():
    mesh = Mesh()

    def bar(stops, kind, count=12, z=BORE, name=None, caps=(True, True)):
        mesh.tube([Vector((x, 0, z)) for x, _ in stops], [r for _, r in stops], kind, count, caps, name=name, axis=AHEAD)

    def box(x0, x1, half, z0, z1, kind="metal", name="part", middle=0.0, bevel=.0015):
        plate(mesh, [(x0, z0), (x1, z0), (x1, z1), (x0, z1)], half, kind, bevel, name, middle)

    # The receiver, a pressed box, and its cover: an arch with ribs across.
    plate(mesh, [(-.088, .050), (-.060, .044), (.078, .044), (.082, .040), (.150, .040), (.154, .046), (.192, .050), (.192, .092), (-.088, .092)],
          .0160, "metal", .0025, "receiver")
    arch = [(-.0150, .088), (-.0156, .096), (-.0138, .1055), (-.0080, .1115), (0, .1130), (.0080, .1115), (.0138, .1055), (.0156, .096), (.0150, .088)]

    def rib(x, grow):
        return [Vector((x, y * (1 + grow * 60), z + (z - .088) * grow * 50)) for y, z in arch]
    stops = [(-.090, -.0030), (-.086, 0)]
    for n in range(4):
        x = -.050 + n * .038
        stops += [(x, 0), (x + .003, .0014), (x + .011, .0014), (x + .014, 0)]
    mesh.loft([rib(x, g) for x, g in [*stops, (.112, 0), (.114, -.0010)]], "metal", (True, True), "cover")
    # The block of the rear sight with its leaf, and the block that holds the barrel.
    plate(mesh, [(.112, .088), (.196, .088), (.196, .108), (.182, .116), (.128, .116), (.114, .112)], .0135, "metal", .002, "sight block")
    plate(mesh, [(.118, .1150), (.178, .1165), (.178, .1195), (.124, .1235), (.118, .1235)], .0065, "metal", .001, "leaf")
    for side in (-1, 1):
        plate(mesh, [(.118, .1220), (.124, .1220), (.123, .1290), (.119, .1290)], .0022, "metal", .0006, "part", side * .0043)
    box(.186, .200, .0190, .054, .100, bevel=.003)
    for x, z in ((-.070, .058), (.020, .055), (.052, .055), (.092, .052), (.140, .052), (.172, .062)):
        for side in (-1, 1):
            mesh.tube([Vector((x, side * .0150, z)), Vector((x, side * .0173, z)), Vector((x, side * .0180, z))], [.0040, .0040, .0028], "metal", 8,
                      (False, True), name="part")

    # Right side: the bolt in its port, its handle, and the long lever of the safety.
    box(.022, .106, .0012, .0805, .0955, "bolt", "bolt", -.0168, .0006)
    mesh.tube([Vector((.088, -.0160, .087)), Vector((.089, -.0290, .088)), Vector((.092, -.0385, .090)), Vector((.093, -.0405, .0905))],
              [.0056, .0044, .0052, .0036], "bolt", 9, (False, True), name="handle")
    plate(mesh, [(-.040, .063), (-.030, .058), (.010, .064), (.078, .0705), (.080, .0775), (.008, .0755), (-.032, .076), (-.040, .072)], .0014, "metal", .0006,
          "lever", -.0178)
    box(.068, .080, .0032, .0660, .0705, middle=-.0195, bevel=.0008)
    # Left side: a rail for the hand to feel, two rivets are above.
    box(-.030, .060, .0012, .066, .073, middle=.0168, bevel=.0006)

    # Grip, trigger and guard, magazine catch.
    rings = []
    for z, x, long, wide in ((.048, .000, .0215, .0125), (.036, -.001, .0200, .0130), (.020, -.005, .0185, .0145), (.002, -.010, .0190, .0152),
                             (-.018, -.0165, .0195, .0150), (-.036, -.0225, .0205, .0150), (-.049, -.0265, .0215, .0148), (-.053, -.0275, .0190, .0125)):
        outline = [oval(turn(i, 14), long, long, wide, 2.4) for i in range(14)]
        rings.append([Vector((x + a, b, z - .22 * a)) for a, b in outline])
    mesh.loft(rings, "wood", (False, True), "grip")
    guard = [(.020, .046), (.023, .018), (.030, .0105), (.042, .0085), (.064, .0085), (.074, .0115), (.079, .020), (.080, .044)]
    mesh.ribbon([Vector((x, 0, z)) for x, z in guard], LEFT, .012 / SCALE, .003 / SCALE, "metal", "guard")
    mesh.tube([Vector((x, 0, z)) for x, z in ((.047, .046), (.043, .035), (.0425, .026), (.047, .0165))], [.0034, .0032, .0030, .0022], "metal", 8,
              name="part")
    plate(mesh, [(.080, .044), (.087, .044), (.086, .018), (.081, .014), (.077, .018)], .0055, "metal", .001, "part")

    # The magazine: steel, bent far ahead, with three ribs along it.
    rings = []
    section_ = ((1, .50), (.90, 1), (.42, 1), (.32, .80), (.14, .80), (.04, 1), (-.52, 1), (-.62, .80), (-.80, .80), (-.88, 1), (-1, .55))
    section_ += tuple((a, -b) for a, b in reversed(section_))
    radius = .262  # of the bend, round a point ahead
    for n, (t, grow) in enumerate(((0, 0), (.12, 0), (.24, 0), (.36, 0), (.48, 0), (.60, 0), (.72, 0), (.84, 0), (.945, 0), (.95, .0016), (.995, .0016), (1, 0))):
        angle = .76 * t + .02
        middle = Vector((.114 + radius * (1 - math.cos(angle)), 0, .052 - radius * math.sin(angle)))
        across = Vector((math.cos(angle), 0, math.sin(angle)))
        long = .0300 - .0015 * t
        rings.append([middle + across * (a * (long + grow)) + Vector((0, b * (.0128 + grow), 0)) for a, b in section_])
    mesh.loft(rings, "metal", (False, True), "magazine")

    # The stock, one piece of wood that drops towards the shoulder, with a steel plate.
    stock = [(-.084, .052, .0905, .0135, 3.2), (-.090, .050, .0915, .0150, 3.2), (-.112, .0475, .0905, .0158, 2.8), (-.135, .0400, .0890, .0162, 2.6),
             (-.165, .0270, .0870, .0168, 2.6), (-.200, .0105, .0850, .0175, 2.6), (-.240, -.0080, .0825, .0182, 2.7), (-.275, -.0245, .0800, .0188, 2.8),
             (-.300, -.0365, .0785, .0190, 2.9)]
    mesh.loft([section(x, low, high, half, power, 16) for x, low, high, half, power in stock], "wood", (True, False), "stock", -AHEAD)
    butt = [(-.299, -.0370, .0790, .0194, 3), (-.3045, -.0375, .0790, .0194, 3), (-.3065, -.0350, .0765, .0170, 3)]
    mesh.loft([section(x, low, high, half, power, 16) for x, low, high, half, power in butt], "metal", (False, True), "butt", -AHEAD)
    # A strip of cloth wound round it, a little askew.
    wound = []
    for n in range(5):
        x = -.178 - n * .0135
        for dx, out in ((.0063, .0012), (.0040, .0030), (-.0040, .0034), (-.0066, .0012)):
            low, high = .0270 - (-.165 - x - dx) * .468, .0870 - (-.165 - x - dx) * .06
            wound.append(section(x + dx, low - out, high + out, .0172 + out + (-.178 - x) * .018, 2.6, 14, .10 * (-1) ** n))
    mesh.loft(wound, "cloth", (True, True), "cloth", -AHEAD)
    mesh.tube([Vector((-.268, .0170, .010)), Vector((-.270, .0235, .004)), Vector((-.280, .0235, .000)), Vector((-.288, .0170, .004))], [.0020] * 4, "metal", 6,
              name="part")

    # Hand guards: wood below with a swell for the hand, wood over the gas tube; steel caps.
    lower = [(.199, .055, .0885, .0185), (.203, .052, .0890, .0205), (.225, .0495, .0890, .0225), (.255, .0480, .0890, .0236), (.285, .0490, .0890, .0230),
             (.312, .0520, .0890, .0212), (.322, .0545, .0885, .0200)]
    mesh.loft([section(x, low, high, half, 3.0, 16) for x, low, high, half in lower], "wood", name="lower guard")
    upper = [(.199, .0910, .1190, .0150), (.203, .0905, .1205, .0165), (.240, .0905, .1215, .0172), (.290, .0905, .1200, .0165), (.306, .0910, .1190, .0155)]
    mesh.loft([section(x, low, high, half, 2.6, 14) for x, low, high, half in upper], "wood", (False, True), "upper guard")
    cap = [(.320, .0530, .0900, .0205), (.322, .0515, .0905, .0216), (.334, .0520, .0905, .0212), (.337, .0560, .0890, .0180)]
    mesh.loft([section(x, low, high, half, 3.0, 16) for x, low, high, half in cap], "metal", (True, True), "guard cap")

    # Barrel, gas tube and block, cleaning rod, front sight, muzzle.
    bar([(.330, .0092), (.386, .0092), (.388, .0082), (.552, .0078)], "metal", 12, name="barrel", caps=(False, False))
    bar([(.300, .0076), (.352, .0076), (.354, .0096), (.376, .0096)], "metal", 12, GAS, "gas tube", (False, True))
    plate(mesh, [(.366, .068), (.400, .068), (.404, .078), (.404, .092), (.388, .112), (.374, .116), (.366, .112)], .0112, "metal", .003, "gas block")
    bar([(.334, .0030), (.540, .0030), (.541, .0042), (.549, .0042), (.551, .0028)], "metal", 7, .0640, "part")
    plate(mesh, [(.500, .0600), (.528, .0600), (.530, .0920), (.522, .1040), (.506, .1040), (.498, .0920)], .0108, "metal", .003, "front sight")
    for side in (-1, 1):  # two ears round the post, open above
        ear = [(.0050, .1020)] + [(.0125 * math.sin(a), .1210 - .0135 * math.cos(a)) for a in map(math.radians, (38, 62, 90, 118, 146))]
        mesh.ribbon([Vector((.514, side * y, z)) for y, z in ear], AHEAD, .011 / SCALE, .0030 / SCALE, "metal", "ear")
    mesh.tube([Vector((.514, 0, .102)), Vector((.514, 0, .114)), Vector((.514, 0, .1235))], [.0030, .0022, .0014], "metal", 7, (False, True), name="part")
    bar([(.550, .0088), (.553, .0112), (.572, .0112), (.575, .0098), (.580, .0098), (.583, .0118), (.594, .0118), (.596, .0104), (.590, .0050)], "metal", 14,
        name="muzzle")
    mesh.tube([Vector((.388, .0100, .072)), Vector((.388, .0180, .070)), Vector((.388, .0180, .058)), Vector((.388, .0100, .060))], [.0020] * 4, "metal", 6,
              name="part")
    return mesh


def plain(mesh):
    """For stage 1: a painter for every island that fills it with the colour of its part."""
    def painter(colour):
        def fill(c):
            c.colour[:] = colour
        return fill
    known = {f[2]["name"]: COLOURS.get(f[2]["name"].removesuffix(" cap").removesuffix(" edge"), COLOURS[f[2]["kind"]]) for f in mesh.faces}
    known["muzzle cap"] = COLOURS["bore"]
    return {name: painter(colour) for name, colour in known.items()}


def main():
    for old in list(bpy.data.objects):
        bpy.data.objects.remove(old)
    mesh = raider_rifle()
    obj = build("Raider rifle", mesh, "--no-ao" not in sys.argv, plain(mesh), {})
    export(obj, os.path.join(os.path.dirname(os.path.abspath(__file__)), "raider_rifle.glb"))


if __name__ == "__main__":
    main()
