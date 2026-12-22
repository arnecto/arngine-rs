# Research: better crash deformation (2026-12-20)

Status: A1 to A3 and step 1 of B (the drawn shape only) are implemented; see spec 3.12.

## What we do now (`damage.rs`, `car.rs`)

- Contact impulses above a zone threshold become a `Dent`: a direction, a depth, a falloff radius and a **rectangle** around the contact points.
- Every point between the rigid core and the contact is pushed along that direction; folds are a fixed triangle wave plus smooth noise.
- The obstacle's shape is not used, so a pillar leaves a soft, wide dent instead of wrapping the car round it.
- The car bends nowhere: the passenger cell and the car's axis never move.
- A crushing step already costs about 7 ms to rebuild the body buffers (spec 3.12).

## What others do

| Source | Approach | How well it was checked |
|---|---|---|
| [BeamNG](https://documentation.beamng.com/modding/vehicle/intro_jbeam/) | Mass nodes joined by spring beams; a beam past its deform force stays bent, past its strength it breaks | Page read |
| [Rigs of Rods](https://en.wikipedia.org/wiki/Rigs_of_Rods) | Also a node-beam soft body, open source | Search summary only; source not read |
| [Matrix Awakens](https://coconote.app/notes/0dfcdc28-b09f-45a1-9161-13c89dab6fd8/transcript) | Control Rig over the Chaos vehicle; damage changes constraint rest positions | Search summary of an unofficial transcript; the page now needs a sign-up |
| [D4MD](https://repositorio.iscte-iul.pt/bitstream/10071/252/1/d4md%20Dias%20short%20V1.0.pdf) | Rigid-body collision plus free-form deformation (a coarse lattice bends the detailed mesh) | Search summary only; the PDF could not be rendered here |
| [UE5 shape cage](https://80.lv/articles/this-ue5-tool-can-deform-any-static-mesh-at-runtime) | 27-point cage per mesh, wrinkles from a normal map | Search summary only |
| [Wreckfest](https://gamingbolt.com/bugbear-entertainment-reveals-how-damage-modeling-works-in-next-car-game) | Soft body; no algorithm published | Page read, no technical detail |
| [Shape matching](https://matthias-research.github.io/pages/publications/Physically_Based_Shape_Matching___SCA_2022.pdf) | Point clusters pulled towards a goal shape, with a plastic extension | Search summary only |

## Options

The spec rules out a node-beam model (3.12), so none of these is one.

**A. Shape (recommended first).** Keep the current model and add:
1. Obstacle imprint: push every body point that ended up inside the obstacle back to its surface, with a falloff to the neighbours.
2. Crease lines: a few authored weak lines (hood, front fenders, roof) where compression buckles the metal up or down.
3. Sharp edges along those creases in the shading.

Cost: expected to be small (one box test per point near the contact); not measured. The car hash changes.

**B. Coarse lattice (after A).** About a hundred nodes around the body with plastic links; the detailed mesh and the collision hulls follow them. Gives a car that stays bent: a shifted nose, a sagging roof, a banana shape after a pillar hit. It is a larger change, close to node-beam in spirit, so the spec needs a note and the owner's approval. Cost: unknown until a prototype.

**C. Plasticity on the mesh itself** (position-based constraints or shape matching). Creases appear by themselves, but it is the most expensive option, needs tuning to stay stable and deterministic, and we have little frame-time room.

## Proposed order

A1, look in the game, A2 and A3, look again, then decide about B.

## Ideas for later (2026-12-20, not approved, not scheduled)

On top of what exists, cheapest first:
- Stiffness by zone: rails, sills and pillars bend hard, wings and hood easily.
- Crumple zones: nose and tail fold like a concertina at set break points, the cabin keeps its shape.
- Accumulation: metal already bent in a place yields differently on the next hit.
- Springback: a little elastic recovery after the hit.

Visible detail:
- Finer triangles where the hit is, so folds stay sharp.
- Chipped paint, scratches and torn metal at strong creases.
- Glass cracking from the twisting of the body, not only from a direct hit.

Closer to a real car:
- A load-bearing frame of beams with yield and break limits, carrying body and wheels, so that pull and twist follow from it instead of tuned numbers.
- Breaking suspension: a wheel torn off, a bent arm.
- Deformation driven by the impulse and mass from the physics instead of mostly by speed.

Most expensive:
- A full node-beam soft body as in BeamNG. The owner is considering it (2026-12-20). The slice spec forbids a node-beam model, so it needs a spec change and a plan first; a throwaway prototype (stability, step time, tuning on a frame hitting a pillar) would come before any decision.
- Compute on the GPU for a denser mesh; little headroom on the current hardware.

### Detail by tricks, and LOD (owner, 2026-12-21; not scheduled)
Do not raise the triangle count of the cars (about 124,000 each) for now: a crash frame costs CPU in proportion to the body's points, and two cars double it. Instead:
- Level of detail (LOD) support in the engine, so that a car far from the camera uses a simpler mesh (and fewer deformation updates). Needs a plan: how LODs are authored or generated, how they follow the dented shape, and the switch distances.
- Denser mesh only around a hit (adaptive), the rest stays coarse.
- Detail through materials: normal maps, fine scratches, dirt, clear coat highlights.
- Small parts (lamps, grille, handles, mirrors) built denser, as they do not deform with the body grid.
- Measure two cars first, then decide where detail goes.
