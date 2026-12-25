# Local (LAN) multiplayer: plan

Status: written 2026-12-22 as a proposal; the owner took the recommendations of section 9 (lockstep, UDP with repeated inputs, only the host restarts, a typed address; point 3 is still open). Steps 0 to 5 are done (2026-12-25), step 6 is not started. Section 10 lists where the code differs from the text, which is otherwise as it was written. It reads the car scene with several cars, one driven, which is in `main` since `2e6bfe7` (the plan was written against `1c550a2` of that branch).

Scope: two players on one local network, one car each, the car scene. Not in scope: the internet (NAT, matchmaking), dedicated servers, more than `MAX_CARS` (4) cars, spectators, joining a running game.

## 1. What the game gives the network

- **Input is tiny.** `CarInput` is five booleans: one byte per car per tick.
- **State is large and grows with damage.** The sedan has 36,186 surface points; their positions alone are about 430 KB per car, plus the lattice, parts, rapier bodies and contacts. Sent at 60 Hz that is tens of MB/s.
- **Fixed step** of 1/60 s, no wall clock inside a step, seeded generators.
- **Determinism exists, with one gap.** The same build on the same machine repeats its hashes. Windows and Linux differ for some car scenes; the cause was the engine's math, fixed on 2026-12-22 (section 7).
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
  - **Cause of the difference found on 2026-12-22, now fixed (`libm` feature of `glam`):** the engine's `glam` 0.34 uses the platform math. The wheel poses differ from the first ticks; from there the cylinders that follow the wheels differ, and then the loose parts that touch them. With the feature all headless hashes on Linux equal the Windows ones, and no Windows hash changed.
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
| 0 | `libm` feature of `glam`; tests with recorded car hashes that run on both systems | done on 2026-12-22 | - |
| 1 | `CarSim::step_inputs`, `PlayerInput` byte encoding, second scripted input | `car.rs`, `car/pair.rs` if the split needs it, `vehicle.rs` | - |
| 2 | Component hashes and the input log with `--replay` | `car.rs`, `slice/src/main.rs` | 1 |
| 3 | Protocol and lockstep buffer, no window, with loss tests | new `engine/src/net.rs`, `lib.rs` | 1 (the packet code needs none of `car.rs` and can start earlier) |
| 4 | Headless two-process experiment (section 6) | `slice/src/main.rs`, `net.rs` | 2, 3 |
| 5 | Window: `--net-host`, `--net-join`, lockstep loop, editor and hot reload off, state on the screen | done on 2026-12-25 (section 10) | 4 |
| 6 | Two PCs on the real LAN: delay setting, stall behaviour, firewall notes in the README | `net.rs`, `README.md` | 5 |

Must wait: the optimisation, LOD and editor plans touch some of the same files; steps 1 and 5 should not run at the same time as them. Simulation changes (damage between cars, the physics plan) do not block any step: lockstep sends inputs, so they need no protocol change.

## 9. Decisions for the owner

1. **Model:** lockstep first (recommended), or rollback from the start.
2. **Transport:** UDP with repeated inputs (recommended), or TCP.
3. **Cross-platform play** (Windows with Linux): required, or only the same build on the same OS. The fix of step 0 is wanted either way; this decides whether a Linux check is part of "done".
4. **Restart:** may either player restart the scene, or only the host (recommended: host).
5. **Order of the work:** network now, or after the editor, optimisation and physics work that changes some of the same files (recommended: steps 1 to 4 can start now, step 5 after the editor work).
6. **Finding the host:** typed address (recommended for now), or a broadcast search later.

## 10. Where the code differs (2026-12-25)

The plan was written before the engine and the cars were two crates. The engine knows no car, so what it has for the network is about bytes only.

**Step 1.** `CarSim::step_inputs` was there already; it takes `[Option<CarInput>; MAX_CARS]` and does not read which car is driven. `PlayerInput` and its byte are in `crates/cars/src/players.rs`, with `Players`: which car each player drives, and the only way a tick with players is run (`Players::step`). It applies the restart, which is that of the first player only, before the tick, as the scene was started: `reset`, then every car's launch. That is `Enter`, not `R`, so that a scene like `test-two-head-on` begins again as it began. `--players <n>` drives n cars of a scene with scripts in one process.

**Step 2.** The components of section 5 are `car::state::Component`, and `state_hash` is written from them in the same order as before, so no recorded hash changed. What two runs compare is `StateHashes::total`, a hash of the component hashes, and not `state_hash`: one pass over the state then gives both the number to send and the parts to print. The cost is 1.6 ms for two damaged cars (about 81,000 points; release build, median of 200), once in 30 ticks, so nothing was made faster. The log is `cars::input_log::InputLog`, a JSON file that holds the scene itself (not its path), the car and the input bytes of each player, and the component hashes every 30 ticks and at the end. `--record <path>` writes one for any headless run, `--replay <path>` runs it again, compares every hash in it and names the first tick, the cars and the components that differ (exit code 1). It also says when the car files are not those the log was made with (`content_hash`).

**Step 3.** `crates/engine/src/net.rs` and `net/`, shown to modules as `engine::module::net` and not to games yet. An input is `N` bytes (1 to 8) that only the game understands; the game says which are valid.

- `Session` (handshake, lockstep, hashes, end) has no socket and no clock, so the loss tests give it packets and times by hand and repeat exactly; `Connection` is a session on a `UdpSocket`.
- The host's `Start` does not carry the scene: both sides start the same one, which the content hash in `Hello` checks. It carries the delay and up to 64 bytes for the game.
- `build` and `content` are numbers that the program chooses (step 4).
- Every packet has the number of its session, chosen by the joiner, so that packets of an earlier game on the same port do not count.
- `ack` is the first tick whose input is missing (`need`), not the newest received: nothing received yet needs no special value.
- The delay is at most 15 ticks. Then all inputs that the other side may lack are at most 32, so each packet repairs every loss before it, and an input further ahead than an honest side can be is dropped.
- New: a side that leaves says so (`Farewell`), and so does one that found a difference; the other then stops at once and not after 5 s. New too: `finish`, for a game of a fixed length. A side goes only when both know that both have everything.
- A flood is read at most 256 datagrams at a time. Packets are not encrypted or signed: see the residual risks in the description of `net.rs`.
- The `Accumulator` rule of section 4 (no catch-up after a stall) belongs to the window loop and came with step 5.

**Step 4.** `crates/slice/src/net_run.rs`: `--net-host <port>` or `<address>:<port>`, `--net-join <address>:<port>`, `--net-delay <ticks>` (host, 2 if not given).

- A port alone listens on all networks, for which Windows asks about the firewall once; `127.0.0.1:<port>` stays on this computer. Use it for the experiment of section 6.
- `build` is a hash of the program's file, not the git commit: a commit says nothing about changes that were not committed, about the compiler or about the profile. So both computers need the same `.exe` (copy the folder of `tools/package.ps1`); two builds of one commit made on two computers refuse each other. Play between Windows and Linux (point 3 of section 9) would need another rule.
- The files are compared before the game: the scene, the car list, and the model and data file of every car in the scene.
- The reference in one process is `--players 2`; its hash for `test-two-head-on` is in a test. The first `delay` ticks of a game have no input; the scripts hold nothing in the first second, so they lose nothing by it.
- After a difference each side prints the component hashes of its own state at that tick and writes `desync-host.json` or `desync-joiner.json` (or the file of `--record`).
- Both sides run as fast as they can. The pace of 60 ticks a second came with the window in step 5.

**Step 5.** `crates/slice/src/net_window.rs` is the program of the window, around the engine's `SceneApp`; the game itself is still `net_run.rs`, now for both. No other file of the plan's list changed much: the second chase view is the ordinary one, on the car that each side watches.

- `cars::players::Track` is what players drive on: `CarSim` without a window, `SceneTrack` (the engine's scene) in it. Both give the same hashes.
- The engine got one method: `App::try_step` may say that no step can run now. The window then drops the time that is due (`Accumulator::drop_time`), all of it and not all but one step as section 4 has it: a side that runs ahead falls back a little and gives the packets of the other time to arrive.
- The packets are exchanged in every frame, before the steps and once after them, so an input goes out in the frame it was given in.
- What may not happen is kept out by a list of what may: of the keys only C, M and R reach anything. The editor, Tab, Enter, Backspace, the launch keys and scene loading are not reachable, and the car data files are not watched. Shaders and effects still reload.
- **No pause.** Esc opens a menu while the game goes on, with the player's hands off the car. A pause of one side alone cannot be: without its inputs the other side stands, too. The other choice was a pause for both, which would need a packet of its own and lets either player stop the other for as long as they like.
- `R` restarts, as an input of the host. It does what `Enter` does elsewhere.
- The two sides wait for each other without a limit, as the user can close the window; with `--ticks` for 60 s.
- New packet `Details` (protocol 2): after a difference each side sends its hashes for some seconds, so that both can name the cars and components, on the screen and without a window.
- What moves besides the cars (movable models of a level) is in the compared hash, and the files of the models are in the content hash. An input log runs the cars alone, so a level with movable models cannot be replayed from it.
- The round trip that is shown is measured from the inputs: from sending one to hearing that it is there. It has the waits of both programs for their next frame in it, about 20 ms on one computer.
- A minimised window goes on playing, but slower than 60 ticks a second (47 measured), and so does the other side.
- `--ticks <n> --scripted` plays n ticks by script in the window and prints the hash.

Status of step 6 (2026-12-26): the owner played release 0.1.2 between two different computers (Wi-Fi and Ethernet, same router): it worked, with no desync. Tuning of the input delay was not needed and was not measured.
