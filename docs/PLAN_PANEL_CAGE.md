# Plan: panel cages with plastic constraints (sheet-metal deformation)

Status: proposal for the owner, 2026-12-21, written on `feature/panel-cage-plan` (= `main`, 3da00f2). No code has been changed and nothing was built or run. File and function names come from reading the code; anything marked **(estimate)** or **(not verified)** was reasoned, not measured.

## Summary

- **Recommendation:** three layers with one job each, and no fourth. (1) **Structure** = the existing body lattice (`lattice.rs`), extended later to vertical hits and pillar buckling. (2) **Panel cages** = per panel a small grid of control points (about 190 for the sedan) whose permanent offsets are solved on crushing steps; each point is tied to the structure by a one-axis plastic constraint (yield limit), and to points of its own cage by links. (3) **Sheet** = the drawn mesh follows its panel's cage through fixed weights, then the obstacle imprint, a stretch-limiting edge relaxation inside each panel, and length-conserving folds along set lines. `Dent` stays as the contact description and the zone model (`zone_for`) still decides *how much* the car gives; the cages decide *where and how*. `Dent::crumple` ends up deleted.
- **Effort (estimate):** 8 steps (D0 to D7), about 4,800 changed lines, 8 agent sessions plus 2 to 4 tuning sessions. D2, D4, D5 and D6 need Opus; D0, D1, D3 and D7 suit Sonnet.
**[Updated after D1 was done: see "Update after D1" at the end. D1 shipped without relaxation; the stretch is 3 to 5 times larger than written here.]** - **First visible step:** D1, panel ids and stretch-limiting edge relaxation in the front crumple zone, on top of today's dent. It removes the stretched triangles at the wrap (today edges up to about 14 cm longer after a 50 km/h pillar hit) and adds the edge-length test. Files: new `panels.rs` and `sheet.rs`, small changes to `car_model.rs`, `car_body.rs`, `crease.rs`, `car.rs`, `car_type.rs`.
- **Order against the multi-car plan:** finish multi-car step 1 (in flight), then D1, D0, D2, then multi-car step 2, then D3, D4, then multi-car steps 3 and 4 (the big splits), then D5 to D7 and the rest of the multi-car plan. This puts the visible deformation work before the `car.rs` split, as the owner prefers.
- **Decisions for the owner (section 7):** the spec rule wording; the order; seams (welded, recommended); how panels are found (geometry now, recommended); hulls following the cages (D6, later); springback; car data format version 7; side folds made order-independent; roof and rollover scope (D5); the frame budget.

## 1. What exists now (from the code)

### 1.1 Where the uniform behaviour comes from

- `damage.rs`, `Dent::amount`: one push field for every body point. Between the rigid box (`core_support` of `CORE_MIN/MAX`, x ±0.9, y -0.2 to 0.25, z ±0.55) and the contact face the material is compressed **evenly** (`along = behind / length`). Outside the contact rectangle it falls off by smoothstep over the zone radius. Nothing depends on which panel a point belongs to.
- `Dent::crumple` adds a triangle-wave fold (`FOLD` 0.015, `FOLD_LENGTH` 0.55 m) and smooth noise (`WRINKLE` 0.005, 15 cm cells) times the push. Both are tiny, so a pushed-in end looks like squeezed clay: it shortens everywhere, with no flat areas and no sharp folds.
- The obstacle wrap (`WRAP_REST` 0.2 beside the box, `WRAP_RADIUS` 0.28 m) and `Dent::imprint` push points out of the box while their neighbours stay behind. Nothing holds edge lengths, so the edge of the wrap stretches (spec 3.12, "Obstacle imprint": up to about 14 cm).
- Panel identity is used only for detaching (`parts.rs`, `Parts::damage` thresholds on the displacement of member points), for the hood's own seam points (`Surface::unweld(PartKind::Hood)`) and for `HoodFold`. The front fenders are separate nodes in `sedan.glb` (`Fender_FL`, `Fender_FR`), but `car_model.rs` `BODY_NODES` maps them to `None`, so they are lost when the model loads.
- `crease.rs` `LINES`: 9 authored folds with **fixed** heights (3.5 to 5 cm) scaled by the deepest dent on the line (`SLACK` 3 cm to `FULL` 22 cm). Their height does not follow the shortening of the sheet. `side_crease.rs`: ridges radiating from the first hit place of a side (2.2 to 5.2 cm high). Only `HoodFold` conserves length (two straight halves over the shortened hood, 65 % of that rise, at most 0.3 m).
- `lattice.rs`: one uniform link stiffness (`LINK` 0.35, 24 Jacobi sweeps) over 9 x 4 x 5 nodes. It has no stiffer frame members.

### 1.2 One crushing step, from contact to drawn points (`car.rs`)

`CarSim::step` runs `world.step()`, then `crush`:
1. `collect_contacts`: contacts of the 14 hull parts with every static box, ground included (box 0). Only points the solver used count.
2. `crush_against`, per box: total impulse and impulse-weighted normal give the car-frame `direction`; `face_of` and `used` give how much depth the part has given in that direction; `zone_for(section of the strongest part, direction, used)` picks crumple, panel or core; a narrow contact gets a weaker threshold. The excess impulse (times softness) is handed back to the body, capped by the capacity, and the position is corrected. `depth` is the overlap after that (at most the capacity).
3. The contacts are carried to the unbent body (`hull_bend.unbend`) and `Dent::new` is built. For a box other than the ground: `ObstacleShape`, `lattice.hit(...)` and `dent.against(shape)`. Then `drive.hit` (wheel mountings) and `creases.hit` (side sites).
4. `apply`: `Dent::crumple` on every point of `dented`, then `imprint`, then the followers are re-anchored (lamps, handles, lining, inner faces). After that `surface.points = dented`, plus `creases.fold`, plus `hood.raise`. Hull points take `dent.push`; `used[face]` grows. `shown = surface.points + lattice offset`, then `damage_version += 1`.
5. `paint.crushed`, `break_glass` and `throw_chips` run. After `crush`: `shape_hulls` (the hull bend follows at 0.6 m/s), then `damage_systems` (engine power, `frame_bent` for the wheels, `Parts::damage` on `dented` against `rest`), then `detachable.bend`.
6. The renderer (`car_renderer.rs`, `update_body`) runs when the versions change: normals of the moved faces of the unbent body (`Shading::update`), turned by the lattice cofactors, then the vertex upload. Its cost grows with the number of moved faces.

### 1.3 Vertical hits on the roof and rollovers: what the code does

- **The ground does crush.** `crush` loops over all boxes including the ground. With the car on its roof the car-frame direction is about +y, so `zone_for` gives **panel**: 3,000 N s per step, softness 0.9, radius 0.55 m, at most **0.26 m** per hull part and direction (`used[2]`).
- **No structure response.** For the ground `obstacle.checked_sub(1)` is `None`, so there is no `ObstacleShape`, no imprint and no `lattice.hit`. Even against a wall or prop hit from above, `Lattice::hit` weighs by `direction.x²` and `direction.z²`, so a vertical push bends nothing (its comment says "A hit from above or below bends nothing").
- **The greenhouse is squeezed like clay.** `Dent::amount` compresses everything between the core top (y = 0.25) and the roof evenly: the pillars, windows and roof shorten in proportion. Nothing buckles and nothing kinks. The windows break by displacement (0.015 m crack, 0.08 m shatter). `side_crease` skips `|direction.y| > 0.7`; the three roof `LINES` rise with the dent.
- Measured in the spec (editor stage 1): a roof drop dents 0.05 m from 1 m and 0.16 m from 3 m; test `drops_dent_the_roof_and_either_side` (car.rs) expects 0.02 to 0.12 m and 0.1 to 0.3 m.
- **Rollover:** no special handling. Each ground contact is a panel dent (sides along z, roof along y), paint wears where the body slides (`a_car_sliding_on_its_roof_scrapes_and_lands_with_an_impact`), and the lattice never bends from a ground contact, so a rolled car is never bent as a whole. Whether a roof landing loosens doors (door threshold 0.08 m of displacement) is **(not verified)**. No rollover was run for this plan.

## 2. Design

### 2.1 Panels, found without changing the models

Per face a panel id (`Faces.panels: Vec<PanelId>`, alongside `parts`; `crease::cut` and `unweld` carry it like `parts`):
- **From the nodes:** `Bumper_F`, `Bumper_R`, `Hood`, `Door_L/R/RL/RR`, `Trunk` (boot lid, or the crossover's tailgate hinged at the top), and `Fender_FL/FR`. For the fenders `car_model.rs` keeps the panel tag instead of `None`. Both generator scripts use these names (`make_crossover.py` checked on `feature/car-crossover`).
- **From geometry, for the `Body` node:** each face centroid is tested against bands per car type (x stations and heights taken from the key columns and level curves of `make_sedan.py` / `make_crossover.py`: `cowl`, `wind_top`, `b_front`, `b_rear`, `quarter`, `rear_mid`, `post_r`, H2 sill, H5 window base, H6 roof rail). The result is `Roof`, `BodySide_L/R` (A, B and C pillars, sill and rear quarter: one stamping in a real car), `FrontEnd`, `RearEnd` and `Floor`. The bands live in the per-type registry of the multi-car plan (`car_type.rs`, next to `profile()` and `creases()`), as `panels()`. The generated fallback body gets coarse panels per `Section`.
- **Seams:** points stay welded. A point used by two panels is **owned** by the higher rank (structure: body side, roof, ends, floor > fender > door, hood, boot lid, bumper). So a door's edge stays with its frame and its middle caves in. The hood is already unwelded.
- Sedan: 16 panels. Crossover: the same 16 with its own bands (vertical tailgate, longer roof).

### 2.2 Cages

- One 2D grid per panel in the panel's own chart: (x, y) for sides, (x, z) for top panels, (z, y) for ends. The points lie on the undamaged surface. Counts **(estimate)**: bumpers 6x2 each, hood 4x4, fenders 4x3 each, doors 3x3 each, boot lid 4x3, roof 4x3, body sides 8x3 each, ends 4x2 each, floor none (it follows the structure). That is about **190 points** for the sedan (the owner's range is 100 to 300) and about 560 links.
- **State:** a permanent offset per cage point (Vec3), relative to the structure. The drawn body still adds the lattice offset afterwards, as `shown` does today.
- **Constraint to the structure: a one-axis plastic slider.** Each point has an axis: the outward panel normal for skins, x for bumpers and ends. Along it the anchor transmits at most `yield` (in metres of link pull, see below); beyond that the point slides for good and the anchor keeps pushing back with `yield` (return mapping, as in plasticity). Across the axis it holds with `tangent_hold`. An optional `springback_m` removes that much of a new axial offset at the end of a hit (small dents spring back).
- **Links:** 4 neighbours in the grid, all with the panel's `link` stiffness. **No links between points of different cages.** Neighbouring panels move together only through the shared structure lattice, and through owned seam points.
- **Values are data** (car data file, new group `panels`, one entry per panel class: bumper, hood, fender, door, boot lid, roof, body side, end): `link`, `yield_m`, `edge_yield_m` (the points on the panel's border: hinges, latches, flanges), `tangent_hold`, `springback_m`, `max_offset_m`, plus the fold values of 2.5. Character by class: hood stiff links and strong edges (it moves as a sheet and buckles); fender soft (a local dent); door soft middle and strong edges; pillar cage points (in the body side) very high yield (structure); bumper medium link and low yield (pushed in as a beam). Format version 7; older files are rejected, as for earlier versions.

### 2.3 The solver (per crushing step)

1. **Demand:** for the cage points of the panels within the dent's reach, the `Dent` push field is sampled at the cage point (today's `amount` with the wrap, made `pub(crate)`). The point is held at that position with a large weight.
2. **Fixed 16 Jacobi sweeps:** each point moves to the weighted mean of demand and neighbours; then the anchor's axial part goes through the slider (hold if the needed force ≤ yield, else slide until it equals yield); the tangential part is held by `tangent_hold`. Offsets are capped at `max_offset_m` (like `MAX_OFFSET_M` of the lattice).
3. Only `+ - * /` and `sqrt` in f32, Jacobi (independent of point order), fixed counts, no threads, no hashing in the solve. So it is deterministic in the way `lattice.rs` already is.
- **Cost (estimate):** 190 points x 4 links x 16 sweeps is about 12,000 updates, well under 0.1 ms.

### 2.4 How the mesh follows, and what replaces what

- **Weights:** each drawn point of a panel gets bilinear weights to the 4 cage points of its chart cell, computed once at build (shared per type, like `PaintTopology`). Glass and lamp points follow their panel's cage but are rigid in the sheet layer; the followers stay as they are.
- **Order in `apply` (end state):** cage solve → `dented = rest + Σ w·offset` for the panels whose cage changed → `imprint` (kept: it is the hard rule that nothing stays inside the box) → sheet relaxation (2.5) → a second `imprint` as a guard → followers → folds (2.6) → `shown` with the lattice.
- **`Dent::crumple`:** its per-point push is replaced panel by panel (front in D2, all in D4), then deleted together with `FOLD`, `WRINKLE` and `smooth_noise`. `Dent::push` keeps moving the collision hulls until D6. **Zones:** `zone_for`, the thresholds, capacities and the impulse handed back stay. They are the energy model and the physics is tuned to them. Only the distribution changes.

### 2.5 Sheet: edge-length relaxation

- **Edges:** per panel, the edges of its paint triangles. An edge between two panels, or touching glass or a lamp, is left out. CSR lists are built once per type, from the same neighbour lists as `PaintTopology`.
- **Region:** the points of the hit panels that moved more than 0.5 mm in this step, plus two rings of neighbours, outside the core box.
- **Rule:** only stretch is corrected. If L > L0 x (1 + 2 %), both ends are pulled together (Jacobi, averaged per point). Shortening is allowed, because the folds take it (2.6). Pinned points: those within 5 mm of the obstacle face after the imprint, and seam points owned by another panel. A point never moves more in one sweep than its share of the excess. 10 fixed sweeps.
- **Effect:** the metal beside a pillar is drawn in with the dent instead of stretching. A wider, sharper-edged dent, as sheet metal does.
- **Cost (estimate):** a front hit region of 5,000 to 12,000 points has 15,000 to 35,000 edges; at 1 to 3 ns per edge update on the i3-N305, 10 sweeps take 0.2 to 1.0 ms per crushing step. Steps with a dent below 5 mm skip it.

### 2.6 Folds with thresholds that conserve length

- A **fold line** belongs to a panel: authored per type in the multi-car plan's `CreaseSet` (hood, fenders, boot lid or tailgate, roof, body-side pillars, doors), with a sign (ridge or valley), an order and a width.
- **State:** the panel's **shortening** across each line, measured from `dented` against `rest` (the `HoodFold::height` method generalized). It only ever grows, so the result depends on the dents and not on the order of the hits.
- **Threshold and progression:** below `fold_slack_m` a line stays flat. Above it, line 1 takes the shortening up to its capacity before line 2 starts (concertina).
- **Height:** from arc length, `h = share * sqrt((L/2)² - ((L - s)/2)²)`, as `HoodFold` does. A fold rises as far as the sheet has shortened, and the areas between the lines stay flat. The lines keep `crease::cut` (an edge chain along each line) so the crease is sharp.
- **Replaced:** the fixed-height `LINES` and `HoodFold` become fold lines. `side_crease.rs` keeps its radiating ridges, but a site is snapped to a fixed set of candidate places per panel (cage cells), so hits A then B and B then A give the same sites. Its per-pixel sharp edges in `car.wgsl` stay.

### 2.7 Interaction with the rest

- **Collision hulls:** unchanged until D6 (`Dent::push` plus `hull_bend`). In D6 each hull point takes the offset of the cage under it, so drawn and physical shapes come from one system. That changes the physics and needs a retune (section 3).
- **Parts:** `Parts::damage` keeps reading `dented` against `rest` (after the cage and the relaxation, before the folds). D7 replaces the displacement thresholds with the strain of the attachment points (the slider of a hinge or latch point past `edge_yield_m` x a factor). Loose parts keep their rapier hinges; nothing else changes.
- **Paint:** `PaintDamage::crushed` reads the bend of the sheet (Laplacian), so sharper folds put chips on fold lines (wanted). Its test thresholds may need retuning; paint is not in the hash.
- **Bent frame:** it comes from the lattice only and is unchanged by D1 to D4. In D5 a roof crush must not change wheel roll: `Lattice::wheel_bend` takes roll from the roof layer, so D5 takes it from the sill layer or leaves the vertical sag out (**(not verified)** how much it moves today).
- **Glass:** it follows its panel's cage, so a door pane goes with the door and the windscreen with the roof and body side. The breakage rules stay.
- **Editor, hot reload, R:** the `panels` group reloads "from the next crushing", like `damage_zones`. All memory is taken at build; weights, edges and panel ids are per-type caches, kept through R like the paint topology.
- **Both models:** the panel bands, cage sizes and fold lines are per type. The crossover gets its own from D1 on (front only), and all of them in D4.

### 2.8 Where this sits against the spec's "no node-and-beam" rule

Today's lattice was accepted as "not node-beam: no masses, velocities or time". Cages are of the same class: permanent offsets solved only on crushing steps, with no dynamics. The rigid body stays the only moving thing, and the depths still come from the zone model. Proposed wording for 3.12, replacing "No node-and-beam spring model.":

> No node-and-beam soft body: nothing has its own mass or velocity, and nothing is integrated over time; the car body is one rapier rigid body. Allowed: (1) one coarse structure lattice of the whole body whose nodes keep permanent displacements; (2) per body panel, a cage of at most 32 control points whose permanent offsets are solved on crushing steps by a fixed number of relaxation sweeps, each point tied to the structure lattice by a constraint along one axis with a yield limit and linked only to points of its own cage; there are no links between points of different cages except through the structure lattice; (3) distance limits between neighbouring points of the drawn mesh of one panel, solved by a fixed number of sweeps in the region of a hit. All of it uses exact arithmetic and fixed iteration counts, so a run repeats bit for bit.

**Question for the owner:** adopt this wording (recommended), change it, or keep the old rule (then the cages cannot be built).

## 3. How to prove it works

Every step ends with: `cargo fmt --check`, clippy `-D warnings`, release tests, the three headless hashes, the window smoke test (resize, minimize, close, R, E, hot reload of the car file), a journal entry, and screenshots in the reference folder (`sheet-*.png`, like `paint-*.png`).

**[Updated: the 5 % / 99th-percentile 2 % limits below are the target for D2, not D1. In D1 the test only guards against getting worse than the measured values.]** - **Stretch (D1, then every step):** test `front_sheet_keeps_its_edge_lengths`. It crashes the scenes `test-thin-front` and `test-offset-front` at 50 km/h with the loaded model, then takes L / L0 - 1 for every edge inside a front panel (both ends owned by that panel, no glass or lamps). Limits: at most 5 % and the 99th percentile at most 2 %. The values from before D1 go into the journal (today about +14 cm on 4 cm edges). Shortening is reported, not limited, until D3.
- **Independence (D2):** in `test-offset-front` the right fender's middle is pushed in at least 2x as far as the hood points more than 0.3 m from its right edge. In `test-thin-front` the hood buckles (`hood_height > 0.1`) while the fenders' outer sides move less than half as far as the hood's front edge. A 10 km/h tap leaves no dent (the yield and the zone threshold).
- **Folds (D3):** two dents on one panel in either order give the same fold heights to the bit. Along lines across a folded panel the path length stays within 3 % of the rest length. Away from fold lines the angle between neighbouring face normals stays under 5 °; on a fully folded line it is at least 25 °.
- **Rigid cabin (D4):** in a 50 km/h front or rear wall hit the door, roof and pillar points move at most 1 cm besides the lattice. Deepest dents at 30 / 50 / 80 km/h stay within 0.03 m of today's table.
- **Roof (D5):** drops on the roof from 1, 3 and 5 m: under 3 cm from 1 m, 5 to 15 cm from 3 m with the A pillars kinked at their lines, at least 20 cm from 5 m. Wheel camber unchanged. New scene `test-roll` (launch off a ramp with roll spin): finite, roof crushed, same hash twice.
- **Physics unchanged where intended:** a test-only digest without the drawn shape (pose, velocities, wheels, hull points, parts, drive damage) must stay identical in D1, D3 and D4. Only D5 (roof hits, hulls follow the lattice), D6 and D7 may change it.
- **Determinism:** `same_hash_twice_and_after_reset` plus the new tests repeated twice to the bit.
- **No explosion:** every point finite, and the sheet layer never moves a point more than the step's dent depth. Cage offsets stay under `max_offset_m`.
- **Frame time:** the journal's method, `--car --scene scenes/test-offset-front.json --no-vsync --frames 300` and the same for `test-thin-front`, old and new executable alternated, two runs each (a copy of the old `assets` beside the old executable if a shader changed), average and p99. Plus an ignored test that times `apply` on the loaded model. Budget: at most +1.5 ms per crushing step, and crash p99 not above today's 38 ms. The target stays 33 ms.

## 4. Hashes

Today: car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, `--physics` `616b5caecf5dbdfd`. No step touches `sim.rs` or `physics.rs`, so sphere and physics must stay equal in every step.

The car hash covers every point of `surface.points` and the lattice nodes, and the scripted run dents the front on the wall:

| Step | Car hash | Why |
|---|---|---|
| D0 | identical | moved code only |
[D1 as shipped: the car hash did not change.] | D1 | changes **(not verified; likely)** | relaxation moves front points; a wall hit compresses evenly but its side falloff stretches |
| D2 | changes | front points from the cages; cage offsets appended after the lattice in `state_hash` |
| D3 | changes | folds |
| D4 | changes | all panels and end chains |
| D5 | identical expected **(not verified)** | the scripted wall hit is horizontal; changes if the shared code path changes order |
| D6 | changes | hulls from cages: the physics changes |
| D7 | may change | part states in the scripted hit |

**Keeping the one-sedan check meaningful:** every D step records the new Windows value in the journal and spec 3.12, as earlier steps did. Every multi-car refactor step (3, 4, 5, 6, 7, 9) must reproduce the value current at its start, bit for bit. The test-only physics digest above shows that a visual step left the physics alone. The multi-car plan's "same hash through the new spawn path" test stays valid unchanged.

## 5. Steps

| # | Step | Files | Size (estimate) | Who | Visible |
|---|---|---|---|---|---|
**[As shipped: relaxation and the second imprint were left out; see "Update after D1".]** | D1 | Panel ids (nodes plus geometric bands, front panels only); per-panel edge lists; stretch-limiting relaxation after `imprint` for the front panels; second `imprint`; edge-length test; physics digest test | new `panels.rs`, new `sheet.rs`; `car_model.rs` (fender tags), `car_body.rs` (`Faces.panels`, generated body), `crease.rs` (`cut` copies the tag), `car.rs` (build, `apply`), `car_type.rs` (`panels()`), `lib.rs`, spec, journal | 500 | Sonnet | **yes**: no stretched wrap edges |
| D0 | Move the deformation pipeline (`rest`, `dented`, `hood`, `creases`, `lattice`, `hull_bend`, `shown`, `apply`) from `car.rs` into `deform.rs`; no behaviour change | `car.rs`, new `deform.rs` | 400 moved | Sonnet | no (makes D2 to D6 and multi-car step 3 smaller) |
| D2 | Cages and slider solver for the front panels (bumper, hood, fenders, front end); `Dent` push sampled at cage points; front points from cage weights; `panels` group, format 7, both data files | new `cage.rs`; `deform.rs`, `damage.rs`, `car_params.rs`, `assets/cars/sedan.json`, `assets/cars/crossover.json` | 900 | **Opus** | **yes**: hood and fender fold independently |
| D3 | Fold lines with thresholds and length conservation (generalized `HoodFold`) on the front panels; `FOLD` and `WRINKLE` off for cage panels; sedan and crossover lines | `crease.rs`, `damage.rs`, `car_type.rs` (`CreaseSet`), maybe `paint_damage.rs` thresholds | 600 | Sonnet (Opus if the first look fails) | **yes**: sharp folds, flat areas |
| D4 | Cages for all panels (rear, doors, roof, body sides with pillars); end hits as plastic chains along x, so the cabin stays rigid and the ends fold progressively; side-fold sites snapped to cells; `Dent::crumple` deleted | `cage.rs`, `panels.rs`, `deform.rs`, `side_crease.rs`, `damage.rs`, data files | 900 | **Opus** | **yes**: sides, rear, cabin |
| D5 | Structure: vertical hits bend the lattice (roof sinks); pillar yield like Euler buckling (nothing below the threshold, then a sudden kink at set lines); ground contacts may bend the lattice for roof hits only; wheel roll guard; scenes `test-roll`, `test-roof-drop` | `lattice.rs`, `deform.rs` or `car.rs` (`crush_against`), `cage.rs`, `car_params.rs`, `scenes/` | 700 | **Opus** | **yes**: roof and pillars in a rollover |
| D6 | Collision hulls take the cage offsets; `Dent::push` removed; retune to today's depth table | `car.rs` (`shape_hulls`), `car_body.rs` (hull weights), `damage.rs`, `deform.rs` | 500 | **Opus** | felt, not seen |
| D7 | Parts loosen and break by attachment strain instead of displacement thresholds | `parts.rs`, `cage.rs`, `car_params.rs`, data files | 300 | Sonnet | yes: hanging hood, bumper on one mount |

Total about 4,800 lines **(estimate)**. D1, D0 and D3 can each be judged on their own; D2 needs D1; D4 needs D2 and D3; D5 needs D4; D6 and D7 need D4.

**Order with the multi-car plan (recommended):**
1. Multi-car step 1 (in flight in another session: car types, crossover, `car_type.rs`). Do not stop it; D1 needs its registry, and both touch `crease.rs`, `car_model.rs` and `car.rs`.
2. D1, then D0, then D2: the first visible results; D0 shrinks `car.rs` before the split.
3. Multi-car step 2 (crossover folds, `CreaseSet` and `SideBands` per type), then D3, which authors its fold lines into that `CreaseSet`. Doing D3 first would mean writing the crease data twice.
4. D4.
5. Multi-car steps 3 and 4 (split `CarSim` and `CarRenderer`): `deform.rs` moves into `Car` as one field.
6. D5, D6, D7 and multi-car steps 5 to 9, in any order the owner likes. D5 before multi-car step 8 (car-to-car damage), since that step reuses `Lattice::hit` and the cages.

## 6. Risks

- **Frame budget:** crash p99 is 31 to 38 ms against a 33 ms target. The relaxation can widen the moved region, so the renderer recomputes more normals; that cost (11 to 21 ms per rebuild today) dominates, not the solver. Mitigation: cap the region, skip small steps, and measure in every step. Removing `Dent::crumple` (per point, 8-corner noise twice) in D4 should give some back **(estimate)**.
**[Resolved: D1 changes nothing visible.]** - **The look of D1 alone is modest:** relaxation removes stretch but not the clay-like shortening; that needs D3. Tell the owner beforehand.
- **Cage resolution:** cells of about 20 to 30 cm cannot carry the shape of a 25 cm pillar; that still comes from the imprint (as today).
- **Tuning:** about 8 panel classes x 6 values. Start values come from matching today's depths; expect 2 to 4 tuning sessions, by eye and from the owner's driving.
- **Welded seams:** with ownership the door edge sticks to the frame, which is right. But fender against body side has no gap, so a fender dent next to the A pillar can tear sharply at the owner boundary. The relaxation softens this; unwelding all panels (decision 3) would open gaps and show the dark inside.
- **D6 changes the physics:** crash depths, the bounce and the rounded-end behaviour (`a_car_does_not_stay_standing_on_a_bumper`) must be checked again; hulls are convex per part and coarser than cages.
- **Merge conflicts:** `crease.rs`, `car_model.rs` and `car.rs` are being changed by multi-car step 1 now; D1 must start from its merge.
- **Paint tests** that measure scuff and chip amounts may shift with sharper folds.

## 7. Decisions for the owner (with recommendations)

1. **Spec rule (2.8):** adopt the wording as written. *Recommended.* The alternative, dropping the rule for a BeamNG-like model, is a different project.
2. **Order (section 5):** multi-car step 1 → D1 → D0 → D2 → multi-car step 2 → D3 → D4 → multi-car steps 3 and 4 → the rest. *Recommended.* Alternative: all of D1 to D4 before multi-car step 2 (the crease data is then authored twice).
3. **Seams:** keep the panels welded with border ownership. *Recommended.* Or unweld every panel, as the hood is: gaps open, holes can show the inside, and the point counts and paint topology change.
4. **Finding panels:** geometric bands per type in code now. *Recommended.* Later, optionally, split the `Body` node into named panel nodes in both generator scripts (exact seams, but the models are regenerated).
5. **Hulls follow the cages (D6):** yes, after D4 and measuring. *Recommended.* Or keep `Dent::push` for the hulls; drawn and physical shapes then stay two systems, as now.
6. **Springback:** a small elastic part (1 to 2 cm on skins, none on pillars). *Recommended.*
7. **Data:** new `panels` group, car data format version 7, older files rejected; the crossover file gets the same group. *Recommended.*
8. **Side folds:** snap the sites to fixed cells per panel, so hit order does not matter. *Recommended.* Or keep "first hit decides".
9. **Roof and rollover (D5):** vertical hits bend the lattice, the pillars buckle past a threshold, and the ground may bend the lattice for roof hits only. *Recommended.* Side contacts with the ground stay panel dents.
10. **Frame budget:** allow at most +1.5 ms per crushing step in D1 to D3, and stop and optimize if crash p99 goes above 38 ms. *Recommended.*
11. **Load-bearing beam frame (the "ideas for later" item):** not planned. The extended lattice is the frame, so there are not two competing systems.

## 8. Not verified

Nothing was built or run. Not verified: all costs and line counts; the exact band positions of each panel (read from the generator scripts, not the loaded model); that the crossover's `Fender_F*` faces reach the loader the same way (script read, model not loaded); whether D1 changes the car hash; whether a roof landing loosens doors today; how far the roof layer moves wheel roll in a roof crush; rollover behaviour in the game.


## Update after D1 (2026-12-21)

D1 was done by Duet on branch `feature/sheet-d1` (commit `81275fc`) and merged into local `main`. It adds panel ids (`panels.rs`, `Faces.panels`), per-panel edge lists (`sheet.rs`) and two tests. **It ships without the relaxation.**

- **The estimate in this plan was wrong.** It said edges grow by about 14 cm on 4 cm edges. Measured at 50 km/h, edges inside the front panels stretch by up to **483 %** (99th percentile 282 %) in `test-thin-front` and **262 %** (99th percentile 178 %) in `test-offset-front`. Strongest shortening 78 % and 74 %.
- **Relaxation does not work as designed.** A stretch-only relaxation after `imprint` lowered the 99th percentile but made the worst edge longer (thin-front 483 % to 1,120 %; offset-front 262 % to 537 %). 100 and 1,000 sweeps did not help. The dent puts the pinned points (obstacle contact, borders owned by another panel, edge of the region) further apart than the sheet is long, so there is nothing for relaxation to pull together. The cause is the dent field itself. The patch is kept by the owner and is not in the repository.
- **Consequences for the plan:** the limits (at most 5 %, 99th percentile at most 2 %) are now the target of **D2**, where cages move whole panels. The D1 test `front_sheet_keeps_its_edge_lengths` only guards against being worse than the measured values. The panels and edge lists are used by D2. Relaxation in section 2.5 stays as an optional finishing pass inside D2 or D3, but only after the cages are in; do not rely on it to hold lengths.
- **Hashes:** unchanged (car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, `--physics` `616b5caecf5dbdfd`); the physics digest test records pose, velocities, wheels, hulls, parts, drive damage and bend for four scenes and passes on Windows and Linux.
- **Still open:** `car_type.rs` was not on `main` when D1 was written, so the band table is in `panels.rs` for the sedan only; it moves into the car type registry (`panels()`) when multi-car step 1 lands.
