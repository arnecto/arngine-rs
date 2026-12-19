# arngine-rs experiment

Working name. This is a full engine project that also serves as an experiment: how well Rust fits game-engine development with AI coding, compared with C++. The vertical slice below is the first milestone and the basis of the comparison; it is built as a foundation (clear crate boundaries, tidy structure, determinism kept testable), not a throwaway. Work beyond the slice is allowed once planned with the owner; this document remains the record of the comparison.

## 1. Question

How well does Rust fit game-engine development done with AI coding ("vibe coding"), compared with the usual choice, C++?

The future C++ engine (ARNgine, built on ARNSF) is a separate project and has not started. This project must not depend on ARNSF or ARNgine and must not read their repositories. The comparison is made only through the vertical slice in section 3, which is written precisely enough to be rebuilt in C++ from this text alone.

Sub-questions:
- How fast does an AI agent reach a working slice in each language?
- How much does the compiler (borrow checker, types) help the agent, and how much does it block it?
- How much `unsafe` is needed in an engine-style codebase?
- What do build times and runtime performance look like?
- What mistakes does the AI agent make, and are they different in Rust than in C++?

Hypothesis to check (not a result): an ECS-style design (plain data in components, logic in systems, no shared object graph) fits the borrow checker well, so it should cause fewer design-level borrow-checker problems (metric 7) than an object-hierarchy design would. It may also be easier for an AI agent to read and change. Epic is reportedly moving Unreal Engine 6 from Actors toward Entities and components (Scene Graph), which points the same way. Record evidence for or against in the journal.

## 2. Rules

- Proven crates are allowed (windowing, GPU, math, ECS, physics, asset loading). Every chosen crate is recorded in section 6 with the reason.
- Lightweight process: no mandatory review gates, no ADRs unless a decision is costly to reverse. Keep token/limit cost in mind.
- The repository has a public GitHub remote (`arngine-rs`). Commits are made per agreed step; push only when the owner asks.
- All repository files are written in English. Chat with the owner is in Ukrainian.

## 3. Vertical slice (language-neutral spec)

Goal: a small program that exercises the core engine loop. Any implementation (Rust now, C++ later) must satisfy every item below.

### 3.1 Window
- One window, 1280x720 client area, title "slice", resizable.
- Closes on window close button or Esc.
- Resize must not crash; the viewport follows the new size.

### 3.2 Rendering
- GPU renderer using a modern API (Vulkan, Metal, D3D12, or a portable layer over them).
- Depth-tested, perspective camera, one directional light, simple lit shading (Lambert plus constant ambient is enough).
- Background clear colour: dark grey (0.05, 0.05, 0.08).
- Render the same mesh for every entity using instancing or an equivalent batching technique (one draw call per mesh is the target; per-entity draws are allowed but must be noted in the journal).
- VSync on by default; a command-line flag `--no-vsync` (or equivalent) turns it off for measurements.

### 3.3 Assets
- Meshes are loaded at runtime from a glTF 2.0 file (`assets/meshes/slice.gltf` plus its binary buffer): positions, normals, indices. One mesh, one material colour from the file.
- Shader source lives in a text file in `assets/shaders/` and is loaded at runtime (not compiled into the executable). Language is the implementation's choice, but the logic must match: transform by model/view/projection, Lambert lighting, flat material colour.
- The asset set is small and checked into the repo. A test model with a few thousand triangles is enough.

### 3.4 Simulation (fixed step)
- Fixed timestep of 1/60 s, decoupled from rendering (accumulator pattern, max 5 steps per frame, excess time is dropped).
- Rendering may interpolate between the last two states, or not; either is allowed but must be noted.
- Simulation is deterministic: seeded PRNG (seed = 12345; a simple, documented algorithm such as xorshift64* so both languages can match it), no wall-clock input inside a step.

### 3.5 Scene
- N entities, N = 10,000 by default; `--entities <n>` overrides it.
- Each entity has: position (vec3), velocity (vec3), scale (float), colour tint (vec3).
- Initial state comes from the seeded PRNG: positions uniformly in a cube of side 100 centred at the origin, velocities uniformly in [-5, 5] per axis, scale in [0.5, 1.5].
- Each step: `position += velocity * dt`; entities bounce elastically off the faces of the cube (flip the velocity component and clamp the position). No entity-entity collision in the slice.
- The camera orbits the origin at a fixed radius (150) and angular speed (10 degrees per second of simulation time).
- Entities are stored in whatever structure the implementation prefers (ECS, arrays, etc.); the choice and its effect are recorded in the journal.
- Exact initial state (fills in details left open above, so two implementations can match bit for bit). PRNG xorshift64*, `state = seed`; `next_u64()`: `x = state; x ^= x >> 12; x ^= x << 25; x ^= x >> 27; state = x; return x * 0x2545F4914F6CDD1D` (wrapping 64-bit multiply); `next_f32()` = `(next_u64() >> 40) as f32 / 16777216.0`, in [0, 1). Per entity, in spawn order, values are drawn in this exact order, each from one `u = next_f32()`: position x, y, z = `(u - 0.5) * 100.0`; velocity x, y, z = `(u - 0.5) * 10.0`; scale = `0.5 + u`; tint r, g, b = `0.3 + 0.7 * u`. All arithmetic is f32; dt is the f32 value of `1.0 / 60.0`. A step is `position += velocity * dt` (multiply, then add, no fused multiply-add), then per axis: if position > 50 set it to 50 and negate that velocity component; if position < -50 set it to -50 and negate.

### 3.6 Hot reload
- While the program runs, editing the shader file changes the rendered result within 1 second, with no restart. A shader compile error must not crash the program: it logs the error and keeps the last good shader.
- Replacing/editing the mesh file reloads the mesh within 1 second with no restart. A broken file must not crash the program.

### 3.7 Verification hooks
- `--ticks <n> --headless-hash`: run n simulation steps without a window and print a 64-bit hash of all entity state (positions and velocities as raw float bits, in entity order). This lets two implementations be compared for determinism (exact match is a stretch goal; the hash must at least be stable between runs of the same build).
- `--frames <n>`: render n frames, then exit (used for frame-time measurement).
- On exit with `--frames`, print: average, median, p95, and p99 frame time in milliseconds.

### 3.8 Definition of done
All of 3.1-3.7 work on the reference machine and the measurements in section 4 have been recorded.

### 3.9 Milestone 2 spec: shadows
The first step of milestone 2: the directional light of 3.2 casts shadows. Everything in 3.1-3.8 stays as it is.
- Light: the existing directional light, direction (0.5, 0.8, 0.4) normalised, pointing from the surface towards the light. Lambert diffuse and the constant ambient of 0.12 are unchanged.
- Shadow map: one square depth texture, 32-bit float depth, 2048 x 2048 texels by default (a named constant), overridable with `--shadow-size <n>` (n >= 1 and at most the device's maximum 2D texture size; otherwise the program reports an error and exits). Its size never depends on the window size.
- Light projection: orthographic, covering a bounding sphere of radius r = 50 * sqrt(3) + 2 (about 88.6) centred at the origin, which contains the whole simulation cube plus the largest sphere. The light looks at the origin from a distance of r + 2 along the light direction; x and y cover [-r, r]; depth covers [0, 2 (r + 2)] from the light, mapped to [0, 1] (0 nearest to the light). The up vector is +Y, or +Z when the light is within about 8 degrees of vertical. This is a pure function of the light direction with unit tests: for several light directions (including straight down and straight up) every cube corner (+-50, +-50, +-50), also pushed 1.5 units further out, projects into [-1, 1] in x and y and [0, 1] in depth.
- Shadow pass: a depth-only render pass before the main pass, every frame, drawing the same instanced mesh with the same instance data in one draw call, back faces culled, depth test "less", depth cleared to 1.
- Lookup: in the main fragment stage the world position is first moved along the surface normal by one shadow-map texel in world units (2r / size), then transformed by the light projection. Texture coordinates are u = x * 0.5 + 0.5, v = 0.5 - y * 0.5. The reference depth is the light-space depth minus a constant bias of 0.0005. The shadow factor is the average of 3 x 3 depth comparisons at the centre texel and its eight neighbours (one texel apart), each comparison nearest-filtered, clamped to the edge, passing when reference <= stored depth; all nine have equal weight. A fragment whose lookup position is outside the light's frustum (u or v outside [0, 1], or depth outside [0, 1]) has shadow factor 1.
- Colour: base_color * tint * (ambient + diffuse * shadow_factor).
- Shader: the shadow entry point and the main entry points live in the single file `assets/shaders/mesh.wgsl`. A shader hot reload rebuilds both pipelines; if either fails, both previous pipelines stay in use. Mesh hot reload works as in 3.6 and the shadow pass uses the new mesh.
- `--no-shadows`: no shadow pass and shadow factor 1 everywhere, so the image equals the image without this feature. The shadow lookup must be compiled out of the shader (here: a WGSL `override` constant set at pipeline creation), not only skipped at run time, so the flag measures a true baseline. Unknown arguments still print the usage and exit with code 2.
- Unchanged: the headless hashes of 3.7, and resize, minimize, close and Esc behaviour.
- Not in this step: cascades, soft shadows beyond the 3 x 3 filter, slope-scaled bias, light-space texel snapping, other lights.

### 3.10 Milestone 2 spec: textures
The second step of milestone 2: the mesh carries a base-colour texture. Everything in 3.1-3.9 stays as it is.
- Asset format: the glTF file of 3.3 gains a `TEXCOORD_0` attribute (two 32-bit floats per vertex) and a base-colour texture: one image (PNG in the shipped asset, referenced by a relative `uri`), one sampler and one texture, referenced from the material's `pbrMetallicRoughness.baseColorTexture` with `texCoord` 0. The material's `baseColorFactor` stays. A `baseColorTexture` with any other `texCoord` is an error (see fallbacks). Embedded and buffer-view images are accepted the same way.
- Shipped texture: `assets/meshes/slice_basecolor.png`, 512 x 512 RGBA: an 8 x 8 checker of 64-texel squares whose light squares run through the hues along x and dark squares along y, with a dark disc at the centre (u = 0.5, v = 0.5) and a small white square above and to the right of it, so a mirrored or upside-down mapping is visible.
- Texture-coordinate convention: u runs left to right and v top to bottom of the image (v = 0 is the first row), as in glTF. The sphere uses an equirectangular mapping: with phi = atan2(z, x) measured from +X towards +Z, u = 1 - phi / (2 pi), so the image reads unmirrored from outside the sphere; v = theta / pi with theta measured from the +Y pole, so v = 0 at +Y and v = 1 at -Y. The seam at u = 0 / 1 has duplicated vertices (u = 0 and u = 1 at the same position); the pole rings have one vertex per longitude, so the image converges to wedges at the poles.
- Pixel conversion: every decoded image becomes RGBA with 8 bits per channel. Grey becomes R = G = B; a missing alpha is 255; 16-bit channels are scaled with rounding (v * 255 / 65535); float channels are clamped to [0, 1], scaled by 255 and rounded. An image whose data size does not match its width, height and format, or whose width or height is 0, is an error.
- GPU texture: format RGBA8 with sRGB encoding (the shader reads linear values), sampled from fragment stage only. Its width and height must not exceed the device's maximum 2D texture size.
- Mip chain: generated on the CPU at load time, all levels down to 1 x 1 (level count = floor(log2(max(width, height))) + 1, each level half the previous size rounded down, at least 1). Each texel of level n + 1 is the average of the 2 x 2 block at (2x, 2y) in level n; colour is averaged in linear space (sRGB decoded, averaged, re-encoded) and alpha linearly. On an odd side the last row or column is not sampled; a side that is already 1 uses the same texel twice.
- Sampler: created once at startup. Magnification and minification linear, mip filter linear, address mode repeat in u and v, no anisotropy. The sampler fields in the glTF file are not used.
- Colour: base_color_factor * texture_sample * instance_tint * (ambient + diffuse * shadow_factor), using only RGB; the output alpha is 1. The shadow pass does not read texture coordinates or the texture.
- Fallbacks: no `TEXCOORD_0` means all texture coordinates are (0, 0). No base-colour texture means a 1 x 1 white texture. An image that cannot be read or decoded logs one error line; at startup the mesh still loads and the texture is 1 x 1 white; on a hot reload the previous texture stays. None of these cases stops the program.
- Hot reload: a created, changed, removed or renamed `.png`, `.jpg` or `.jpeg` file (case-insensitive) directly in `assets/meshes/` reloads the base-colour texture of the current glTF file within 1 s, with the same debounce and keep-last-good rule as 3.6; the texture object is recreated, the sampler is kept. A change to the glTF or its buffer reloads the mesh and its texture together; if only the texture then fails, the new mesh is used with the previous texture. Shader and mesh reload behave as in 3.6 and 3.9; a shader reload rebuilds every pipeline or keeps all previous ones.
- `--no-textures`: the texture is 1 x 1 white and texture file changes are ignored (logged once per change), so the image equals the image without this feature. Unknown arguments still print the usage and exit with code 2.
- Unchanged: the headless hashes of 3.7, and resize, minimize, close and Esc behaviour.
- Not in this step: normal, metallic-roughness, occlusion and emissive textures, alpha blending or alpha cutoff, texture coordinate sets other than 0, the glTF sampler settings, anisotropic filtering, texture compression, GPU mip generation.

### 3.11 Milestone 2 spec: physics
The third step of milestone 2 and the start of full physics: spheres collide with each other and with the six walls of the cube through a rigid-body physics library. Everything in 3.1-3.10 stays as it is.
- Flag: `--physics`, off by default. Without it the simulation is the kinematic bounce of 3.4 and every image and headless hash is unchanged. It combines with every other flag, including `--ticks <n> --headless-hash`. Unknown arguments still print the usage and exit with code 2.
- Bodies: every entity of 3.5 becomes one dynamic rigid body with a ball collider of radius equal to its scale (the mesh has radius 1). Initial position and velocity come from the same PRNG draws in the same order as 3.5; nothing is drawn for physics. Density 1 (mass proportional to radius cubed). No gravity, no linear or angular damping, sleeping disabled, continuous collision detection disabled (the fastest initial body moves about 0.14 per step, below the smallest radius 0.5).
- Contact material: restitution 1 combined with the maximum rule, friction 0 combined with the minimum rule, for balls and walls alike. Frictionless balls never start spinning, so rotation plays no part.
- Walls: six fixed cuboid colliders, each a slab of half-thickness 5 whose inner face lies on a cube face (x, y or z = +-50). The slabs extend 60 in the other two directions, so they overlap at the edges and leave no gap. The sphere surface stops at the wall, not the centre: a ball of radius r reaches at most |centre| = 50 - r, up to the solver's small contact error.
- Initial overlaps: random spawns can overlap each other and the walls (with 10,000 entities about 1,850 ball pairs and about 590 balls cross a wall). The solver pushes them apart over the first steps with a capped correction speed (3 units/s), so a ball that starts 1.4 deep in a wall is out after about 30 steps. Correction adds very little energy and no body escapes the cube.
- Tick order: inside the fixed step of 3.4 (step 1/60 s, same accumulator, same cap of 5 steps per frame, excess time dropped), one physics step of exactly 1/60 s replaces the kinematic movement. After the step, every body's position and linear velocity are written back into the entity's position and velocity components; the ECS remains the source of truth for rendering and for the hash. Rendering then draws the last state, as before.
- Integration settings (set explicitly): dt 1/60 s; 4 solver iterations with 1 internal PGS iteration and 1 stabilization iteration each; warm-start coefficient 1; length unit 1; allowed linear error 0.005; maximum corrective velocity 3; prediction distance 0.02; maximum linear velocity 400; CCD substeps 0 (CCD off). Contact softness, contact clustering and recycling use the library defaults of rapier3d 0.36.1.
- Determinism: the library is built with its `enhanced-determinism` feature (portable software math functions) and without its `simd8` or `parallel` features, so stepping is single-threaded. Bodies and walls are created in a fixed order (walls first, then entities in spawn order).
- Hash: the FNV-1a hash of 3.7 unchanged in definition: over position and velocity of every entity in spawn order. The physics library's internal storage order does not reach it, because values are read back per entity and the hash sorts by spawn index. Physics hashes differ from the kinematic ones and are regression values for one platform, like those of 3.7.
- Expected bounds: all centres stay finite and inside the cube (|coordinate| < 50); a sphere surface may sink at most 0.25 into a wall when crowded neighbours push it (soft contacts). Kinetic energy is close to conserved but not exactly: under 0.0001 % drift over 3,000 steps at 100 balls, about 0.15 % loss at 1,000 balls and about 4 % loss at 10,000 balls where contacts are crowded.
- C++ comparison: the C++ version would use an equivalent library (for example Jolt) with the same body, material, wall and step settings, so the comparison measures libraries as well as languages. Exact hash equality across languages or libraries is not expected; compare bounds, energy behaviour and cost per step instead.
- Not in this step: other shapes, gravity, joints, CCD, sleeping, multithreaded stepping, interpolation between physics states, physics-driven rotation in rendering.

### 3.12 Draft spec: car crash prototype
Status: **draft; step 1 of the implementation order approved on 2026-12-19**. The owner expects changes, and code may be rewritten because of them. Numbers marked "start" are first guesses to be tuned by driving, and the final values get recorded here.

Purpose: the physics core of the owner's planned game about car destruction, and a second comparison task for Rust and C++. Target feel: between GTA VI (handling with the weight of GTA IV but more accessible, as early reports describe it), The Matrix Awakens demo (spectacular crashes, parts coming off) and BeamNG (damage that follows the actual hit). A car must be **both hard and soft realistically**: not a near-rigid shell (as in GTA V) and not a car that is soft all over (as BeamNG can feel). No node-and-beam spring model.

- Priority and limit: crashes should **look** believably like real life; physical exactness is not the goal. It must run on the reference machine, so where realism and frame rate conflict, use the cheaper method that still looks right. Performance target (start): 30 frames per second with one car during a crash.
- Scope: flat ground, one wall, one pillar, one drivable car. No city, traffic, characters or editor. A separate mode behind the flag `--car`; everything in 3.1-3.11 is unchanged without it.
- Controls: keyboard throttle, brake and reverse, steering, handbrake, reset. A chase camera follows the car.
- Physics base: the rigid-body library of 3.11 with gravity 9.81 m/s^2 downwards, fixed step 1/60 s. Metres, kilograms, seconds.
- Vehicle: one dynamic body (start: 1,500 kg, about 4.5 x 1.8 x 1.4 m) with four ray-cast wheels and soft, long-travel suspension, so body roll and pitch are clearly visible.
- Stiffness zones. Every body vertex and collision part belongs to one zone:
  - **Rigid core** (passenger cell, engine block, main frame rails): does not deform below a very hard hit, and then only slightly. It passes the force on.
  - **Crumple zones** (front end, rear end): deform deeply and take up the energy of the hit.
  - **Panels** (fenders, doors, roof, hood skin): dent from moderate hits, shallow.
  Each zone has its own threshold, softness, radius and maximum depth.
- Deformation: a contact whose impulse exceeds the zone threshold moves body vertices within the zone radius of the contact point, along the impact direction, with a smooth falloff. Depth grows with the excess impulse, adds up over repeated hits and is clamped to the zone maximum. Dents are permanent: no springing back.
- Softness must be felt, not only seen: the collision parts give way together with the dent, spread over a few steps, so a hit on a crumple zone is longer and has less bounce than a hit on the rigid core at the same speed.
- Detachable parts: front and rear bumpers, hood and doors are attached with joints. Above one threshold they come loose and hang; above a higher one they break off and become free bodies.
- Damage affects driving: a hard hit on a wheel changes its alignment so the car pulls to one side; front-end damage reduces engine power.
- Rendering: the car mesh is a simple placeholder model; its vertex buffer is updated when it deforms, and normals are recomputed.
- Determinism: a scripted input sequence run headless gives a stable hash of body states and deformed vertex positions (same platform and build).
- Done when: you can accelerate, hit the wall and the pillar, and see a dent where the hit landed; a front hit at about 50 km/h shortens the nose while the passenger cell keeps its shape; a light tap leaves no dent; at least one part can hang and break off; the cost per step and the frame time are recorded.
- Implementation order: (1) ground, gravity, box shapes, camera; (2) drivable car; (3) deformation by zones and collision parts; (4) detachable parts and driving damage.
- Planned after step 3 (requested by the owner on 2026-12-19, details not agreed yet): player control of the camera.
- Not in this step: tyre model beyond the library's vehicle controller, bending of the frame or wrapping around obstacles, glass, car-to-car crashes, sound, effects, city.
- Step 1 as implemented: `--car` (not with `--entities`, `--physics` or `--no-textures`). Ground 200 x 200 m with its top at y = 0 and a 2 m checker; wall 1 x 3 x 16 m (thickness, height, width) with its near face at x = 0; pillar 0.8 x 4 x 0.8 m at (3, -4.5) in x, z. Car box 4.5 x 1.4 x 1.8 m, 1,500 kg, starts at x = 10 with its bottom 0.5 m above the ground, moving at 10 m/s towards -x; friction 0.6, restitution 0.1 on every collider. Integration settings of 3.11 plus continuous collision detection on the car (1 substep), sleeping off. R resets. Chase camera: 9 m back and 3.5 m above the car centre, 25 degrees to the side, position unsmoothed, heading smoothed (rate 3 per second of simulation time); no interpolation between ticks. Light as in 3.2; shadow map covers a fixed sphere of radius 35 m at the origin, normal offset 2.5 texels, bias 0.0005. Shader `assets/shaders/car.wgsl` (hot reloaded). The headless hash covers the car's position, rotation and linear and angular velocity.
- Step 2 as implemented (replaces the car box, its launch velocity and chase side of step 1): the car starts at rest at x = 50, facing the wall. Body box 4.5 x 1.05 x 1.8 m, centre 0.875 m and centre of mass 0.6 m above the ground, inertia of a solid 4.5 x 1.4 x 1.8 m box. Four ray-cast wheels (radius 0.35 m, axles at +-1.4 m, track 1.6 m) on rapier's vehicle controller: rear-wheel drive with 6,000 N fading towards 45 m/s, reverse 4,000 N up to 8 m/s, front steering up to 0.6 rad, halved at 6.5 m/s and ramped at 1.2 rad/s (2.5 back), brakes about 8 m/s^2, handbrake on the rear wheels. Suspension: rest length 0.55 m, travel 0.35 m, stiffness 12, damping 1.4 / 2.0 (compression / extension); tyre friction 1.0 front, 1.1 rear, 0.7 rear with handbrake; 65 % of the physical rolling moment of the side forces (the library's fixed 10 % hides body roll). Values are constants in `vehicle.rs` and `car.rs` (since moved to the car data file below). Keys: W/Up, S/Down, A/D or Left/Right, Space, R. Chase camera 25 degrees to the other side, so the car's shadow is in view; no interpolation. Shadow map covers a 40 m sphere that follows the car, snapped to whole texels. The headless run uses a fixed input script (`car::scripted_input`) and also hashes suspension length, rolling and steering angle of each wheel.
- Step 3 as implemented (replaces the body box of step 2): a generated body (nose, cabin, boot; one welded surface of about 2,600 triangles, flat-shaded, with dark windows) covered by 14 convex collision parts (3 across each end, 8 in the cabin and roof); all mass stays on the rigid body, so handling is unchanged, and the collision bottom is now 0.40 m instead of 0.525 m below the body centre. After each step the contact impulses against each static box are summed; above the zone threshold the excess (times the softness) is handed back to the car, which moves on into the obstacle, and the body points and part hulls are pushed in by that distance. Points between the rigid core box (x +-0.9, y -0.2 to 0.25, z +-0.55) and the contact are compressed evenly, so nothing turns inside out, with a smooth falloff beside the contact area and folds for the look. Zones (threshold per step, softness, falloff radius, depth): crumple (front and rear, hit along the car) 4,200 N s, 1.0, 0.45 m, 0.72 m; panel (hit from the side, top or bottom) 3,000 N s, 0.9, 0.55 m, 0.26 m; core (cell, or an end whose crumple zone is used up) 14,000 N s, 0.5, 0.35 m, 0.1 m. Narrow contacts (the pillar) meet down to 60 % of the threshold. No restitution on the car's parts. Constants are in `damage.rs` and `car.rs` (since moved to the car data file below). Measured on the wall: 5 km/h no dent, 15 km/h 0.02 m, 30 km/h 0.18 m, 50 km/h 0.46 m (nose 0.45 m shorter, 5 steps), 80 km/h 0.72 m; bounce below 0.1 m/s. The headless script now crashes into the wall and also hashes every body point. One stderr line reports each hit.
- Step 4 as implemented: front and rear bumper, hood and the two front doors are regions of the body surface; while attached they are drawn with the car and have no physics. A part comes loose when a body point of it has been displaced by (start) bumpers 0.08 m, hood 0.2 m, doors 0.08 m, and breaks off above 0.4, 0.52 and 0.2 m, or when its hinge is pulled 0.3 m apart. Loose parts hang on a revolute joint (hood at its rear edge, doors at their front edge, bumpers at the end away from the hit) and collide with nothing; free parts collide with the ground, wall and pillar only, not with the car or each other. Missing parts leave a dark, slightly sunk surface. Masses: bumpers 12 kg, hood 18, doors 28. Driving damage: a dent that moves a wheel mounting more than 0.04 m (full at 0.12 m) bends that wheel (up to 3.4 degrees of toe, pulling towards the damaged side; visible camber up to 9 degrees); engine power falls from 100 % at 0.08 m of front crush to 40 % at 0.65 m. R restores everything. The hash also covers wheel mountings, engine power and the state and motion of every part. Code in `parts.rs` and `damage.rs`.
- Player camera as implemented: dragging with the left or right mouse button orbits the car (0.005 rad per pixel, yaw unlimited, elevation 2 to 85 degrees), the wheel zooms (10 % per notch, 40 touchpad pixels per notch, 3.5 to 30 m from the car centre), C returns to the chase view. The orbit is relative to the chase heading, so it holds while driving, and R does not change it. It is not part of the simulation or the hash; the camera does not collide with the wall or pillar. Code in `orbit_camera.rs`.
- Car model as first implemented (superseded by the sedan model below; replaces the generated body of steps 3 and 4 and the wheel cylinders): `assets/models/car.glb`, read once at start (no hot reload of the model). Body and parts are welded by position (0.1 mm) into one surface; parts are found by node name. Each vertex of the inner faces moves exactly as the nearest point of a removable part, so the faces stay behind the paint when dented. Collision parts, zones, thresholds and handling are unchanged (the hulls cover the wheel arches). The hub bar is kept on the model's round hub discs to show rotation. A missing or broken model logs one error line and the generated body is used. Code in `car_model.rs`.
- Sedan model as implemented (`assets/models/sedan.glb` from `make_sedan.py`; `car.glb` stays in the repository but is not read):
  - Surface: seven looks (paint, glass, trim, chrome, headlight, taillight, dark), one mesh each. The largest connected piece of the welded surface is the body itself and is dented. Every other point (lamp and grille plates, handles, mirrors, wipers, exhausts, the sunk inner faces) follows it: it is displaced by the weighted mean of the displacements of the triangle of the body nearest to it, so it stays on its side of the paint. The crumple wrinkles now vary smoothly over 0.15 m, because independent noise per point tore a finely divided surface apart.
  - Parts: front and rear bumpers, hood, four doors and boot lid are detachable (hinges at the node origins: hood at its rear edge, doors and boot lid at their front edge). Front fenders are part of the deforming body. Mirrors belong to the front doors. Rear doors reach into the rear crumple zone, so their thresholds are higher (0.14 / 0.3 m).
  - Wheels: radius 0.32 m, width 0.22 m, axles at +1.397 and -1.308 m, track 1.55 m (constants in `vehicle.rs`, checked against the model by a test). The car rests with its centre 0.845 m above the ground. Collision parts have their own sedan profile (bottom 0.52 m below the centre, roof flat); the generated fallback body keeps its old shape but stands on the new wheels.
  - Clearances: at rest the arches (radius 0.385 m) leave 6.5 cm over the tyre. The suspension can rise 14.6 cm from rest, so a fully compressed wheel reaches about 8 cm into the fender. At full steering lock the front tyre sticks out about 15 cm past the body side. Suspension and handling values are unchanged.
  - Fixed on the way: the crush code added up impulses of contact points that the solver had not used in the last step (rapier keeps their old values). With the new height this let a car keep crushing to the depth limit at about 30 km/h.
  - Measured (reference machine): `--car --no-vsync --frames 300` about 4.1 ms average (3.4 ms with the previous build, runs alternated); a crushing simulation step up to 2.8 ms and the rebuild of the body's buffers after it up to 4.4 ms; model load 0.14 s. 25,632 visible triangles, 16,458 points.
- Car data file as implemented (`--car` only; code in `car_params.rs`): `assets/cars/sedan.json`, format version 3 (2 before the glass), holds the values of steps 2 to 4 above in the groups `mass` (mass, centre of mass height, inertia), `engine`, `brakes`, `steering`, `suspension`, `tyres`, `damage_zones` (threshold, softness, radius and depth per zone, the narrow-contact factor and the full-strength width), `parts` (mass, loosen and break-off depth for bumpers, hood, front doors, rear doors and boot lid; hinge stretch) and `driving_damage` (wheel bending, engine power loss); the key names carry the units. In code stay: geometry tied to the model (body points, collision parts, wheel size and positions, rest height, wheel mountings, core box, hinge axes, limits and springs), the fold shape of dents, the speed given to a part breaking off, friction and restitution of the colliders, solver settings, the smallest dent and the end of a hit, scene obstacles, camera and rendering. The window and the headless run read the file at start; a missing or broken file logs one error line and the built-in defaults are used (a test keeps them equal to the shipped file). Hot reload uses the asset watcher: a valid change applies to the running car without repairing it. At once: mass, engine, brakes, steering, suspension (the mounting height is recomputed, so the rest height stays), tyres, hinge stretch and the bend of already damaged wheels. From the next crushing: damage zones (depth already used stays used), loosen and break-off depths, engine damage (power already lost stays lost). Parts already loose or off keep their mass until R. A broken or invalid file logs one error line and the last good values stay. Unknown or missing keys and values outside their ranges are errors; the ranges keep the simulation finite at the fixed step. The editor panel shows the result of the last reading under "Car data".\n- Editor stage 1 as implemented (select and move, `--car` only, no UI crate): E pauses into edit mode and resumes; left click selects the car, wall or pillar (highlighted) and drags it on the horizontal plane, a click on empty ground deselects; edit mode has a free camera that starts from the current view (code in `fly_camera.rs`): W/S fly along the view and A/D sideways, Space up, Ctrl down (10 m/s, Shift four times that), right drag (or left drag from empty space) looks around (pitch up to 86 degrees), the wheel moves 1.5 m per notch forward or back, the eye stays at least 0.3 m above the ground, C centres on the selection (or the car) from 9.5 m above and behind along the heading. Leaving edit mode returns to the chase view with its orbit as it was. Up/Down raise and lower (0.25 m, never below ground, at most 20 m), Left/Right yaw, Z/X roll and F/V pitch of the car (15 degrees). +/- set the launch speed (10 km/h steps, up to 150), T turns the launch direction relative to the car's heading (forward, right, back, left). Enter starts from what is on screen with the launch speed (while running: replays the edited layout); R restores the edited layout with an undamaged car; Backspace restores the default scene. A moved car keeps its damage and its hanging parts; parts that are off stay. Mode, selection and launch are shown in the window title, the keys on stderr. Roof and side damage needed no change: a drop on the roof dents 0.05 m from 1 m and 0.16 m from 3 m, on a side 0.05 and about 0.2 m (some drop heights reach the 0.26 m limit of the panel zone, as the contact falls differently between steps); a side hit on the pillar 0.02 m at 15, 0.22 m at 30 and 0.24 m at 50 km/h. Objects can be placed overlapping each other; the physics then pushes the car out, which can dent it. Code in `editor.rs`.
- Editor stage 2 as implemented (panels, `egui` 0.38.1 with only `default_fonts`; `--car` only): edit mode shows two side panels over the 3D view, drive mode shows none. Left: object list (car, wall, pillar; selection is shared with picking in the view), Play (same as Enter), Restore layout (R) and Default scene (Backspace). Right: properties of the selection (position X/Y/Z; for the car also yaw, pitch and roll in degrees applied in that order, pitch within 90 degrees either way, launch speed and direction) with the limits of the other edits, and the sun. Numeric fields apply on Enter or on leaving the field (or while being dragged), and only when the shown value changed. The sun has azimuth (from +x towards +z) and elevation (5 to 90 degrees) and a reset to the default light (0.5, 0.8, 0.4); lighting and shadows follow it in both modes; it is visual only and not in the hash, and Default scene does not reset it. The ground is no longer drawn into the shadow map (nothing is below it, and a low sun would stripe it). Input that egui takes does not reach the game; releases always do. The shadow map still covers 40 m around the car, so at a low sun long shadows are cut off beyond it. Code in `editor_ui.rs` (panels), `ui_layer.rs` (egui plumbing) and `sun.rs`.
- Editor stage 3 (objects and undo) as implemented: the static obstacles are a list in a plain `Layout` (car pose, plus per obstacle a stable id, kind, number and pose; no physics handles), by default one wall and one pillar. The panel adds a wall or a pillar of the default size, upright, on the ground at the middle of the edit camera's view (20 m ahead of the camera when that is the sky or farther than 150 m), clamped to the area, and selects it; at most 32 obstacles, after which the add buttons are disabled and the panel says so. Delete (button or Delete key, not while a text field has focus) removes the selected obstacle; the car cannot be deleted. Names in the list are `wall 1`, `pillar 2` and so on. Adding and deleting do not repair the car. Undo and redo (Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z, and panel buttons; edit mode only) cover add, delete, move, turn, field edits, launch speed and direction (also when changed while running) and Default scene; one mouse drag or one field drag is one step; at most 100 steps. They do not cover damage, the sun or the selection, and move the car only if the step changed its place in the layout. Because Ctrl also flies the camera down, it now does so only after being held for 0.35 s, and not at all once it was used for a shortcut (until released); holding Ctrl longer before pressing Z still moves the camera. Scene files: next bullet.
- Editor stage 3 (scene file) as implemented (`serde` and `serde_json`, `--car` only; code in `scene_file.rs`): the left panel has a name field, Save and Load. The name is a plain name (ASCII letters, digits, `-` and `_`, at most 64; a typed `.json` is dropped; no dots, path separators or Windows device names) and the file is `scenes/<name>.json`, where `scenes` is next to `assets` (the repository root); the directory is created on the first save. Ctrl+S saves too, only in edit mode and, like Ctrl+Z, not while a text field has focus; its S does not fly the camera. The result or the error is shown under the buttons and logged on stderr; "Unsaved changes." is shown while the scene differs from how it was last loaded, saved or started. Saving over an existing file other than the one last loaded or saved in this session needs a second Save. Saving writes `<name>.json.tmp` (flushed to disk) and renames it over the file, so a failed save leaves the old file; the text is checked to load again before it is written. Load replaces layout (with an undamaged car), launch and sun, selects nothing and is one undo step, which also brings back the sun; any error leaves the scene as it is. `--scene <path>` (needs `--car` and does not imply it, as `--headless-hash` needs `--ticks`; any path) starts from a file, in the window and with `--ticks <n> --headless-hash`; a launch speed in the file is applied at the start as Enter would; the panel's name field then shows the file's name. A missing or bad file at start prints one error line and exits with code 1. Format, version 1 (pretty JSON, arrays of numbers on one line; numbers are the shortest decimals that read back to the same `f32`, and `serde_json`'s `float_roundtrip` reads them exactly, so a file loads bit for bit):
  ```json
  {
    "version": 1,
    "car": { "position": [50.0, 0.845, 0.0], "rotation": [0.0, 1.0, 0.0, 0.0] },
    "launch": { "speed_kmh": 0, "direction": "forward" },
    "sun": null,
    "obstacles": [
      { "kind": "wall", "number": 1, "position": [-0.5, 1.5, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] },
      { "kind": "pillar", "number": 1, "position": [3.0, 2.0, -4.5], "rotation": [0.0, 0.0, 0.0, 1.0] }
    ]
  }
  ```
  (the program writes one key per line; shown compact here). Positions in metres (y up), rotations as unit quaternions x, y, z, w; the car pose is the layout (where R puts it), not where a running car is; `direction` is `forward`, `right`, `back` or `left`; `sun` is `null` (or absent) for the default light, or `{ "azimuth_deg": a, "elevation_deg": e }`; `kind` is `wall` or `pillar`; obstacles are created in file order, which the physics depends on. No ids or physics handles: obstacles get new ids on load. The file types are separate from `Layout`, so a refactor cannot change the format silently; a change needs a new version. Checks (an error names the object and, for syntax, line and column; never a panic): exactly version 1, no unknown or missing fields, finite numbers, at most 32 obstacles, numbers 1 to 9999 and unique per kind, launch speed at most 150 km/h, sun azimuth 0 to 360 and elevation 5 to 90 degrees, no rotation shorter than 1e-6 (others are normalized unless their squared length is within 1e-5 of 1, which keeps the editor's values bit for bit), positions within the editor's limits (x and z within 96 m, origin at most 20 m high and nothing below the ground for that rotation; up to 1 mm outside is moved onto the limit, farther is rejected, consistently for car and obstacles), files up to 1 MiB, an optional UTF-8 byte order mark. Obstacles may be tilted in a file, although the editor only turns them about the vertical. `scenes/default.json` is committed: the default scene, saved by the program, and a test keeps it equal to the default layout. `--car --scene scenes/default.json --ticks 1000 --headless-hash` prints the `--car` hash (`45b5cd73ed666e0e`). No hot reload of scene files.
- Glass and debris as implemented (`--car` only; code in `breakage.rs`, `debris.rs`, settings in the `breakage` group of the car data file): windows are the connected pieces of glass, separately per door; each headlight and each tail lamp of a part is one lamp. A hit is felt at a pane as its closing speed times (1 - distance from the contacts / reach); reach 4.5 m for windows, 1.2 m for lamps. A window cracks at 8 m/s felt or 0.015 m of displacement of one of its points and shatters at 15 m/s or 0.08 m, or when a later hit reaches a cracked one; lamps break at 5 m/s or 0.04 m. Cracks (rays, rings, a fine web at the origin) and the remains of lamps are drawn by the shader from each vertex's position in the pane; no textures. A shattered pane disappears and sheds 350 shards per m^2; behind it are the dark inner side of the shell, seats and a dashboard. Each crushing step throws chips of paint and plastic (300 per metre of crush) and sparks; a body sliding faster than 4 m/s along something sparks too. Pieces are a particle system of their own (no rapier bodies): gravity, drag, bounces off the ground, wall and pillar, then they settle and stay; they do not collide with the car or each other and cast no shadows. At most 4,000 pieces (the file allows 8,192) and 256 sparks, the oldest used again; one instanced draw. Seeded generator, stepped with the simulation (paused in edit mode, cleared by R and Enter), not in the hash. The car's meshes are now drawn and cast shadows from both sides (a back face is shaded as dark inner metal), so openings and crumpled panels are not see-through and the shadow under a car without glass has no holes; ground and obstacles keep back-face culling. A pane keeps its state once its door is off.

## 4. Measurements

Record every item in the journal and summarize it in the table at the end of this file.

| # | Metric | How measured |
|---|--------|--------------|
| 1 | Time to a working slice | Wall-clock hours from first line of code to section 3.8 done, plus number of work sessions. Also record agent "active" time vs. owner waiting time if known. |
| 2 | Lines of code | Own code only, excluding vendored/generated code and blank/comment lines (`tokei` or `cloc`). Report code, shaders, and tests separately. |
| 3 | Full build time | Clean build of the release profile, with dependencies, cold cache: `cargo clean` then `cargo build --release`, timed. |
| 4 | Incremental build time | Release and debug: touch one source file in the main crate, rebuild, timed. Also report a change in a deep dependency crate of the workspace. |
| 5 | Frame time | `--frames 3000 --no-vsync` at default N, then at N = 100,000. Report avg/median/p95/p99 and the machine spec. |
| 6 | `unsafe` blocks | Count of `unsafe` blocks/fns/impls in own code (not dependencies), each with a one-line reason. |
| 7 | Borrow-checker redesigns | Count of times the borrow checker (or lifetimes/`Send`/`Sync`) forced a change of design, not just a local fix. One line per case: what the agent wanted, what the compiler said, what changed. |
| 8 | Failures and panics | Runtime panics, crashes, GPU validation errors, deadlocks, with cause and fix. |
| 9 | AI-agent mistakes | What the agent got wrong: invented APIs, outdated crate versions or APIs, wrong assumptions, wasted loops. Category plus one line each. |
| 10 | Compile-error loops | Number of consecutive build-fix iterations that took more than 3 rounds on a single problem. |

Reference machine: Intel Core i3-N305, Intel UHD Graphics (integrated), Windows 11 Pro, Rust 1.98.1 (MSVC toolchain). RAM 8 GB (7.6 GiB usable). All timings must come from this machine with nothing heavy running in parallel.

## 5. Not in the first milestone (the slice)

These are deferred, not forbidden. Each needs a plan agreed with the owner before work starts, and a new entry in the decision log if it adds crates.


- Editor or any tooling UI.
  Owner goal (2026-12-19, not to be forgotten): a full engine with a game editor like other engines, to edit the sun, cameras, scene objects, game logic and so on. Shadows must follow the sun position when it is changed at run time. Plan and order not agreed yet.
  Layering principle (agreed 2026-12-19, to apply after the editor): engine core in Rust (physics, deformation, rendering); what describes a particular thing in data files with hot reload (car mass, suspension, engine, damage zones, parts); game rules apart from the engine (own `game` crate, later scripts). The car parameters are now such a data file (`assets/cars/sedan.json`, see 3.12); game rules are not separated yet.
- Networking.
- Audio.
- Ports to other platforms (the code must build and run on Windows and Linux with no platform-specific branches; macOS and others later).
- Physics beyond the bounce in 3.5 (a physics crate is optional and would only be a stretch goal).
- Animation, skinning, textures, PBR, shadows, post-processing, UI, scripting.
- Saving/loading scenes.
- Any dependency on ARNSF or ARNgine (this project stays independent of them).

## 6. Crate options and decisions

The owner picks the set. Nothing below is decided until the Decision log has an entry.

### Set A: lean and modular (recommended)
`winit` (window/events), `wgpu` (GPU), `glam` (math), `hecs` (ECS), `gltf` (glTF loading), `notify` (file watching for hot reload), `pollster` (block on async wgpu setup), `bytemuck` (safe casting of vertex/instance data to bytes).
- Pro: closest in spirit to "assemble an engine from parts", which is what a C++ engine would also do; small, well-known crates; the agent has seen much of this code; low `unsafe` count expected.
- Con: you wire everything yourself, so more code and more places for the agent to err; wgpu and winit APIs change often, so the agent may produce outdated code.
- Shaders in WGSL; hot reload by recreating the pipeline.

### Set B: Set A plus heavier subsystems
Set A with `bevy_ecs` instead of `hecs`, and `rapier3d` for physics (stretch goal), `egui` for a debug overlay (optional).
- Pro: tests how Rust handles larger, more advanced crates; schedules and queries are a good stress test for the borrow checker with an agent.
- Con: larger compile times, more API surface, harder to compare with C++ (physics and UI are out of the spec); risks scope creep.

### Set C: Bevy as a whole (control group)
`bevy` with its default rendering, ECS, asset, and hot-reload features.
- Pro: fastest path to a working slice; shows the ceiling of "just use a Rust engine".
- Con: it measures Bevy, not "Rust for building an engine"; most of the spec is configuration, so results about borrow checker, `unsafe`, and architecture would say little. Useful only as a baseline for time-to-slice.

### Recommendation
Set A. It matches the experiment's question best and keeps comparison with a future C++ build fair. Set C can be run later as a short baseline if the owner wants one (needs separate approval).

### Decision log
| Date | Crate | Role | Why | Alternatives considered |
|------|-------|------|-----|-------------------------|
| 2026-12-18 | Set A chosen by the owner | | Matches the experiment question; fair C++ comparison | Set B, Set C |
| 2026-12-18 | winit 0.30.13 | Window and events | Standard Rust windowing | SDL3 |
| 2026-12-18 | wgpu 31.0.1 | GPU rendering | Portable over Vulkan/D3D12/Metal | raw Vulkan (ash) |
| 2026-12-18 | glam 0.34.3 | Math | Small, fast, game-oriented | nalgebra |
| 2026-12-18 | hecs 0.11.4 | ECS | Minimal, little API surface | bevy_ecs |
| 2026-12-18 | gltf 1.4.1 | glTF 2.0 loading | Spec asks for glTF | custom parser |
| 2026-12-18 | notify 9.0.0 | File watching for hot reload | De facto standard | polling mtimes |
| 2026-12-18 | pollster 1.0.3 | Block on async wgpu setup | Tiny, avoids an async runtime | tokio |
| 2026-12-18 | bytemuck 1.25.2 | Safe byte casting of GPU data | Keeps `unsafe` count low | manual `unsafe` casts |
| 2026-12-18 | (no new crate) image 0.25.10, transitive through gltf | PNG/JPEG decoding of base-colour textures | Already in the tree via gltf's default `import`/`image` features; decoded through `gltf::image::Data::from_source` | a direct `image` or `png` dependency |
| 2026-12-19 | rapier3d 0.36.1 (feature `enhanced-determinism`) | Rigid-body physics (spec 3.11) | Maintained, pure Rust, deterministic mode, approved by the owner; brings its own glam 0.33 (through glamx), so values cross as `[f32; 3]` | own sphere solver, Jolt via bindings (not pure Rust), avian (Bevy-centred) |
| 2026-12-19 | wgpu 30.0.2 (was 31.0.1) | GPU rendering | `egui-wgpu` 0.38.1 requires wgpu 30; the downgrade removed one descriptor field in three places; approved by the owner, to be raised again when egui supports a newer wgpu | own egui painter on wgpu 31 |
| 2026-12-19 | egui 0.38.1, egui-wgpu 0.38.1, egui-winit 0.38.1 | Editor panels (stage 2) | Immediate-mode UI that draws on wgpu and takes winit input; approved by the owner | own UI, imgui bindings |
| 2026-12-19 | serde 1.0.230 (feature `derive`), serde_json 1.0.157 (feature `float_roundtrip`) | Scene files of the editor (stage 3), JSON | Already in the tree through gltf (versions as locked); derive keeps the file types small and explicit; `float_roundtrip` reads each `f32` exactly, so saved scenes load bit for bit (the three headless hashes were unchanged with it); approved by the owner | RON, TOML, a hand-written format |

### Open decisions
- **Scripting language inside the engine: not decided yet.** Candidates discussed: Lua (`mlua`, leading suggestion: well known, easy to embed in C++ too), Rhai (`rhai`), Rust itself, WASM (`wasmtime`). Decide before the editor step; adding one needs the owner's approval and a row in the decision log.

## 7. Results summary

Filled in at the end.

| Metric | Rust result | C++ result (later) |
|--------|-------------|--------------------|
| Time to slice | about 3.5 h wall-clock (first code about 14:25, spec 3.1-3.7 verified about 18:05 on 2026-12-18), 4 coding steps: window (main session), renderer + mesh (main session / Sonnet agent), simulation + instancing (Claude Duet, about 20 min), hot reload (Claude Duet). Includes owner waiting time and discussion. | |
| Lines of code | Rust 1,198 (non-test) + 292 (tests) = 1,490; WGSL 37; blank lines and comment lines excluded, counted by a small script (no `tokei`). | |
| Full build | release, cold (dependencies included): 3m31s. Debug cold dependency build: about 3m53s (first build, not re-timed). | |
| Incremental build (debug / release) | touch `slice/main.rs`: 8.2-12.6 s / 12.1 s; touch `engine/sim.rs`: 10.6 s / 8.7 s (mtime touch only, no content change). | |
| Frame time (N=10k / 100k) | release, `--no-vsync`, Intel UHD (integrated): 10k avg 35.4 ms (p95 36.9, p99 38.5); 100k avg 319.6 ms (p95 325.6, p99 329.1). Mesh is 2,976 triangles per instance, so the load is heavy for an integrated GPU. | |
| `unsafe` blocks | 0 in own code (checked by grep after each patch). | |
| Borrow-checker redesigns | 0. ECS-style design (World owned by the app, renderer takes `&Simulation`) compiled first try; supports the hypothesis in section 1 so far, with a small sample. | |
| Failures and panics | 1: surface reconfigured while a frame was held (panic on resize). Found by the owner's manual run, fixed. No other crashes in smoke tests. | |
| AI-agent mistakes | Outdated glam API from memory (compiler caught it); reported 'ready' before a resize smoke test; Duet: event timestamp taken in the wrong thread (fixed before delivery); test-harness slips (stderr pipe deadlock, synthetic Esc ignored by winit). No invented crates. Most mistakes were API-version or lifecycle issues, not compile-level borrow errors. | |

### Conclusions
Written after the results are in: what Rust helped with, what it cost, and what to carry into the C++ project.
