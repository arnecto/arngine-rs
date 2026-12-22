# Local (LAN) multiplayer: plan

Status: proposal, written 2026-12-22. Nothing here is implemented. It reads the car scene as it is on `feature/car-crossover` at `1c550a2` (several cars, one driven), which is not yet in `main`.

Scope: two players on one local network, one car each, the car scene. Not in scope: the internet (NAT, matchmaking), dedicated servers, more than `MAX_CARS` (4) cars, spectators, joining a running game.

## 1. What the game gives the network

- **Input is tiny.** `CarInput` is five booleans: one byte per car per tick.
- **State is large and grows with damage.** The sedan has 36,186 surface points; their positions alone are about 430 KB per car, plus the lattice, parts, rapier bodies and contacts. Sent at 60 Hz that is tens of MB/s.
- **Fixed step** of 1/60 s, no wall clock inside a step, seeded generators.
- **Determinism exists, with one gap.** The same build on the same machine repeats its hashes. Windows and Linux differ for some car scenes; the cause is known and the fix is one line, not yet applied (section 7).
- **Much looks-only state** (paint wear, broken glass, debris, sparks, sound) is driven by the simulation and is not hashed.

## 2. Three models

| | Deterministic lockstep | Rollback | Server-authoritative snapshots |
|---|---|---|---|
| Sent per tick | inputs, a few bytes | inputs, a few bytes | state of every car (large, or a delta scheme to write) |
| Own car reacts after | the input delay (2 to 3 ticks, 33 to 50 ms) | at once | a round trip, or prediction (which is rollback again) |
| Needs bit-exact simulation | yes | yes | no for the client, if it simulates nothing |
| Needs save and restore of `CarSim` | no | yes, every tick | no (serialisation instead) |
| Extra CPU | none | resimulates N ticks in one frame | serialising on the host |
| Change to the engine | small | large | large |

**Rollback** costs more here than in most games. `PhysicsWorld` of rapier 0.36.1 is not `Clone` (its sets would be copied one by one), each car holds several point arrays of tens of thousands of entries, and a crushing step already costs 2 to 4 ms on the reference machine, so resimulating 5 ticks during a crash can use most of a frame. Events (sounds, debris, glass) would also have to be taken back.

**Snapshots** would send the deformation, which is the large part, or let the client deform the car from a list of hits, which needs the same determinism as lockstep without its simplicity.

**Recommendation: deterministic lockstep with a small input delay.** On a wired LAN the round trip is about 1 ms, so 2 ticks of delay is enough; on Wi-Fi 3 or 4 ticks cover jitter. Rollback can be added later on top of the same input stream if the delay is felt to be too long; nothing below blocks it.

## 3. Per-tick input

Today `CarSim::step(input)` gives `input` to the driven car and makes the others coast (handbrake when nearly at rest). Network play needs the inputs of all cars in one call:

```rust
/// One byte on the wire: bit 0 throttle, 1 reverse, 2 left, 3 right, 4 handbrake,
/// bit 5 "restart the scene"; bits 6 and 7 must be 0.
pub struct PlayerInput { pub car: CarInput, pub restart: bool }

impl CarSim {
    /// Inputs by car place; a car without one coasts.
    pub fn step_inputs(&mut self, inputs: &[Option<CarInput>]);
    /// Unchanged behaviour: the input for the driven car only.
    pub fn step(&mut self, input: CarInput);
}
```

- "Which car the local player sees and hears" (camera, sound, status line) stays `driven`; "which car gets which input" comes from `step_inputs`. Each peer sets `driven` to its own car, so `driven` must never change the simulation in network play. `step_inputs` must not read it.
- Everything that changes the simulation must be in the input stream or fixed before tick 0. `R` becomes the restart bit, applied by both peers in the same tick. In a network game the editor, `Enter`, `Tab`, `Backspace`, scene loading, type changes and the car-data hot reload are off.
- The simulation takes no other input during the game. Camera and pause of the local view stay local.

## 4. Protocol and transport

`std::net::UdpSocket`, non-blocking, polled once per frame from the main loop. No threads, no async runtime, no new crate.

- **Start.** The joiner sends `Hello { protocol, build, scene_hash }` every 100 ms; the host answers `Start { scene, car of each player, input delay }` or `Refuse { reason }`. `build` is the git commit of the executable; `scene_hash` covers the scene, the car data files and the models, so that different assets are refused at once and not found as a desync.
- **Game.** Each packet: `first_tick: u32`, a count, that many input bytes (all inputs not yet acknowledged, at most 32), `ack: u32` (the newest tick received from the other side), and optionally `(hash_tick, hash)`. A lost packet is repaired by the next one, so no reliability layer is needed. Under 50 bytes, 60 times a second.
- **Lockstep rule.** The input sampled while tick `T` is the next one is for tick `T + delay`. Tick `T` runs only when both inputs for `T` are present. Otherwise the peer waits and draws the last state. The `Accumulator` must not build up time while waiting (keep at most one step), so no catch-up burst follows a stall.
- **Lost peer.** No packet for 5 s: the game reports it and stops.
- Decoding checks every length and value and drops bad packets; it never panics. Only the address of the handshake is listened to after `Start`.

TCP with `set_nodelay` would be less code (no redundancy, no acks), but one lost packet on Wi-Fi then stalls both games until the retransmission, typically 200 ms or more.

## 5. Desync detection

- Every 30 ticks (2 Hz) each peer puts `state_hash()` of that tick into its packet and compares it with the other's for the same tick.
- On a mismatch: stop the game, print the tick and, per car, a hash per component (pose and velocities, wheels, surface points, drive damage, parts, lattice), and write the input log of the game to a file. `--replay <log>` headless then reproduces it on both machines.
- `state_hash` does not cover rapier's internal state (warm-start impulses, broad phase) or the wheel cylinders. A difference there shows up in the hashed values some ticks later, which is late but not lost.
- Cost: FNV over about 900 KB for two sedans, expected near 1 ms; to be measured in step 2. If it is too slow, hash 8 bytes at a time.

## 6. First experiment

Two headless processes over `127.0.0.1`, no window:

```powershell
cargo run --release -p slice -- --car --scene scenes/test-two-head-on.json --ticks 1000 --headless-hash --net-host 47000
```

```powershell
cargo run --release -p slice -- --car --scene scenes/test-two-head-on.json --ticks 1000 --headless-hash --net-join 127.0.0.1:47000
```

Each peer drives its own car with a scripted input (the second car gets a script of its own). Passes when both print the same hash, and it equals the hash of one process fed both scripts. A unit test does the same with two sessions in one process over loopback, dropping and reordering packets with a seeded generator.

This shows the protocol and the input structure. It does not show determinism across machines: the same executable on the same CPU always agrees.

## 7. Determinism requirements

- **Portable math.** Every `sin`, `cos`, `asin`, `acos`, `atan2`, `exp`, `powf` on a path into the simulation must come from one implementation. glibc and the Microsoft CRT differ in the last bit for a few percent of inputs (measured 2026-12-22).
  - **Cause of today's difference:** the engine's `glam` 0.34 uses the platform math. The wheel poses differ from the first ticks; from there the cylinders that follow the wheels differ, and then the loose parts that touch them. With the `libm` feature of `glam` all 11 headless hashes on Linux equal the Windows ones, and no Windows hash changes.
  - **Not covered by that feature:** rapier 0.36.1 and parry 0.31.1 still call the standard methods of `f32` in some places (hinge limits and motors among them). Their inputs there are constants of this game, which give the same bits on both systems today. A new hinge angle could break that; the CI guard below would show it.
  - The same may apply between two Windows PCs: the CRT can take different code paths on CPUs with and without FMA3 (known behaviour, not verified here).
- **Stable order.** No iteration over `HashMap` or `HashSet` may affect the state.
- **No threads in the simulation** unless the result does not depend on their timing. rapier's `parallel` feature stays off with `enhanced-determinism`.
- **Level of detail and other optimisations are looks only.** The simulation must never depend on the camera, the frame rate or the machine.
- **A guard.** CI runs the headless hashes of the car scenes on Linux and Windows and fails when they differ from the recorded values.

## 8. Ordered steps

Who: each step goes to a Sonnet coder agent with a written brief; the main session reviews, runs the checks and commits. One step per session.

| # | Step | Files | Waits for |
|---|------|-------|-----------|
| 0 | `libm` feature of `glam`; tests with recorded car hashes that run on both systems | `crates/engine/Cargo.toml`, `Cargo.lock` (now); tests in `car.rs` (after the merge) | owner's OK; the tests also wait for the merge of `feature/car-crossover` |
| 1 | `CarSim::step_inputs`, `PlayerInput` byte encoding, second scripted input | `car.rs`, `car/pair.rs` if the split needs it, `vehicle.rs` | the same merge |
| 2 | Component hashes and the input log with `--replay` | `car.rs`, `slice/src/main.rs` | 1 |
| 3 | Protocol and lockstep buffer, no window, with loss tests | new `engine/src/net.rs`, `lib.rs` | 1 (the packet code needs none of `car.rs` and can start earlier) |
| 4 | Headless two-process experiment (section 6) | `slice/src/main.rs`, `net.rs` | 2, 3 |
| 5 | Window: `--net-host`, `--net-join`, lockstep loop, editor and hot reload off, state in the title | `window.rs`, `editor.rs`, `car_renderer.rs` (second chase view only), `slice/src/main.rs` | 4 |
| 6 | Two PCs on the real LAN: delay setting, stall behaviour, firewall notes in the README | `net.rs`, `README.md` | 5 |

Must wait: everything that touches `car.rs`, `window.rs`, `editor.rs` or `car_renderer.rs` waits for the two-car work to be in `main`. The optimisation, LOD and editor plans touch the same files; steps 1 and 5 should not run at the same time as them. Damage between cars (step 8 of the multi-car plan) does not block any step: lockstep sends inputs, so simulation changes need no protocol change.

## 9. Decisions for the owner

1. **Model:** lockstep first (recommended), or rollback from the start.
2. **Transport:** UDP with repeated inputs (recommended), or TCP.
3. **Cross-platform play** (Windows with Linux): required, or only the same build on the same OS. The fix of step 0 is wanted either way; this decides whether a Linux check is part of "done".
4. **Restart:** may either player restart the scene, or only the host (recommended: host).
5. **Contact of the two cars** is what multiplayer is for, and damage between cars is still to come (step 8 of the multi-car plan). Network first, or that damage first (recommended: that damage first, as it changes the same files).
6. **Finding the host:** typed address (recommended for now), or a broadcast search later.
