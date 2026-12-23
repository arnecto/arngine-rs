# Plan: better world physics

Status: **approved by the owner on 2026-12-22 (section 8). Steps 0 to 3 are done on 2026-12-23 (branch `feature/physics-steps`); step 4 is next.** The findings in sections 1 to 4 describe the game before these steps.

The owner says the physics "feels so-so" but cannot say why. This plan is the result of reading the physics code, measuring it, and comparing it with open sources. Steps are ordered by how much a player should notice.

## 1. Short answer

1. **Crashes stick to walls.** While the body crushes, friction is charged for a far harder hit than the car really feels. A 30 degree hit on a wall, which should scrape along it, stops dead.
2. **Tyres sink into the ground on landings.** The suspension has no bump stop.
3. **The car corners on rails.** The tyres reach full grip at 1 to 2 degrees of slip and never lose any. Wheels cannot lock or spin.
4. **A hit is an on/off event.** Crush force is constant, almost nothing bounces back, and fast hits run out of crush depth.
5. Smaller: uneven motion in 2 to 6 % of frames, ghost-like parts, an immovable world.

Most basic numbers are already fine (section 3), so this is not a rewrite.

## 2. How it was measured

- Code: `feature/car-crossover` at `1c550a2`, release build, in a separate throwaway worktree. The unfinished car-to-car code (step 8 of the multi-car plan) was read only, not measured.
- A temporary headless program drove the real `CarSim` with the shipped car files. Sedan unless noted; the crossover was also measured for straight driving, cornering, drops, wall taps and rest, and behaves alike.
- The real game was run for 600 frames in three scenes with simulation steps per frame logged (60 Hz screen, vsync; first 60 frames ignored).
- Not done: driving by hand, judging by eye, Linux. "Feel" below is inferred from numbers.

## 3. What is already plausible (leave alone)

| Behaviour | Measured |
|---|---|
| Acceleration | 0-50 km/h 3.9 s, 0-100 km/h 9.2 s |
| Braking from 100 km/h | 47 m, 8.1 m/s^2 (crossover 50 m) |
| Cornering at 80 km/h | 8.9 m/s^2, roll 8.8 degrees (soft on purpose, spec 3.12) |
| Drop from 0.3 m | one rebound of 2 cm, settled in 1.2 s |
| Slide on the roof from 50 km/h | 9.7 m, 4.6 m/s^2 (0.47 g); measured rollovers average 0.44 g [10] |
| Crush deceleration up to about 56 km/h | 17 g; a 50 km/h wall hit takes 83 ms |
| Small debris | 912 pieces, most at rest after 1.3 s |

## 4. What is implausible, and why

### 4.1 Friction while crushing (a bug)

Wall hit at 60 km/h; speed along the wall just before contact and 5 steps later:

| Angle to the wall | Before | After | Outcome |
|---|---|---|---|
| 20 degrees | 15.7 m/s | 10.8 m/s | slides on |
| 30 degrees | 14.4 m/s | 1.7 m/s | stops at the wall |
| 45 degrees | 11.8 m/s | 1.8 m/s | stops at the wall |

At 30 degrees the car lost 12.9 m/s along the wall for 9.7 m/s into it: an effective friction of **1.33** (up to 2.6 in a single step), while the colliders are set to 0.6.

Cause: each step the solver first stops the car as if the wall and car were rigid, with friction to match. `crush_against` (`car.rs`) then returns the normal impulse above the zone threshold, but **not the friction that came with it**. `hand_back` in the unfinished `car/pair.rs` also returns only the normal part, so car-to-car hits probably share the fault (not measured).

### 4.2 No bump stop

From rest a wheel can rise 0.146 m. Beyond that rapier clamps the spring length, so the force stops growing while the body keeps sinking.

| Case | Tyre below the ground | For |
|---|---|---|
| Drop 1.0 m | 0.15 m | 32 steps |
| Drop 1.5 m | 0.24 m | 40 steps |
| Ramp jump at 60 km/h | 0.29 m | 47 steps (0.8 s) |

The tyre radius is 0.32 m, so after a jump nearly half the wheel is in the road. Landings also feel soft: after a 1.5 m drop the push at the lowest point is only 0.9 g.

### 4.3 Tyres

Side force (in g) with the slip angle held:

| Speed | 0.5 deg | 1 deg | 2 deg | 5 deg | 20 deg |
|---|---|---|---|---|---|
| 20 km/h | 0.33 | 0.66 | 0.95 | 1.05 | 1.05 |
| 60 km/h | 0.88 | 1.02 | 1.05 | 1.05 | 1.06 |
| 100 km/h | 0.98 | 1.05 | 1.05 | 1.05 | 1.07 |

- **No peak and no loss of grip.** Sliding holds as well as gripping, so there is no moment at which the car lets go. For comparison, Jolt's default curve peaks at 3 degrees and falls by a sixth by 20 [1].
- **Stiffness grows with speed.** The library (a port of Bullet's ray-cast vehicle) removes a fixed 20 % of the sideways speed per wheel per step, whatever the angle.
- **Too immediate.** After letting go of the steering at 50 to 110 km/h the turn ends within 0.05 to 0.08 s. Full throttle with full lock from 30 km/h gives only 4 degrees of body slip.
- **No wheel speed.** A wheel's rotation is copied from the ground speed. With the handbrake from 50 km/h the rear wheels, which should be locked, turned 3,054 degrees over 17 m: exactly free rolling. Wheelspin cannot happen either.
- **Pedals act instantly**, at full strength from the first step.
- **Parked cars creep**: about 3.5 cm/s on a 15 degree slope with the handbrake on.

### 4.4 Shape of a hit

| Wall hit | Peak | Rebound / impact speed |
|---|---|---|
| 5 km/h | 8 g, 1 step | 0.011 |
| 40 km/h | 17 g, 4 steps | 0.013 |
| 56 km/h | 17 g, 6 steps | 0.004 |
| 80 km/h | **87 g** | 0.02 |
| 120 km/h | **107 g** | 0.01 |

- **No rebound.** Published frontal barrier tests give about 0.03 to 0.2 [8], more at low speed [9]. Ours looks glued to the wall.
- **Constant force.** The structure gives way at one threshold (4,200 N s per step, about 252 kN). The full 0.72 m then absorbs about 181 kJ, the energy of a 56 km/h hit; anything faster ends in the rigid core within a step or two.
- **Little body movement.** The nose rises 1 to 4 degrees and never dives. Whether a dive is right should be checked against the owner's crash-test frames; no source was found.

### 4.5 Uneven motion on screen

The last finished step is drawn without interpolation. With a 60 Hz screen, 2.2 to 5.7 % of frames showed 0 or 2 steps instead of 1. At 100 km/h a doubled step is an extra 0.46 m jump. This is the stutter described in [6].

### 4.6 Parts and world

- A part that came off passes through the car body, other cars and other parts; a hanging one passes through everything (collision groups in `parts.rs`). In front hits the bumper's centre was inside the body for up to 6 steps.
- Otherwise free parts behave acceptably: at 80 km/h the bumper travels 6.4 m and tumbles about twice.
- Every obstacle is immovable, so nothing in the world reacts to the car.

## 5. How others do it

Only ideas are taken, **no code is copied**. GPL projects (VDrift, Stunt Rally, Rigs of Rods) were checked for licence only; their source was not opened.

| Source | Licence / kind | Idea to use |
|---|---|---|
| [1] [Jolt, wheeled vehicle](https://github.com/jrouwe/JoltPhysics/blob/master/Jolt/Physics/Vehicle/WheeledVehicleController.h) | MIT, source read | Friction from slip curves, separately along and across; each wheel has its own spin |
| [2] [Jolt, vehicle constraint](https://github.com/jrouwe/JoltPhysics/blob/master/Jolt/Physics/Vehicle/VehicleConstraint.cpp) | MIT, source read | A hard limit when the suspension is fully compressed |
| [3] [PhysX vehicle guide](https://nvidia-omniverse.github.io/PhysX/physx/5.3.0/docs/Vehicles.html) | BSD-3, docs read | Resolve over-compression by pushing the car up; a separate low-speed "sticky" mode; substeps for the stiff parts |
| [4] [BeamNG on tyres](https://www.beamng.com/game/news/blog/a-look-at-tire-development-in-beamng-part-2) | Article read | Their old tyre also lacked a peak, and they blame it for vague handling |
| [5] [Car Physics for Games](https://rsms.me/etc/car-physics/) (M. Monster) | Article read | Slip ratio, load transfer, simple turning at low speed |
| [6] [Fix Your Timestep](https://gafferongames.com/post/fix_your_timestep/) | Article read | Interpolate between the last two states |
| [7] [Rapier integration parameters](https://rapier.rs/docs/user_guides/rust/integration_parameters/) | Docs; Apache-2.0 crate, source read | Current settings are the defaults and are not the cause |
| [8] [J.S. Held, crush and restitution](https://www.jsheld.com/uploads/Restitution-Modeling-for-Crush-Analysis-Theory-and-Validation.pdf) | Search summary only (it did not say which of two J.S. Held papers) | Rebound range 0.03 to 0.2 |
| [9] [SAE 1999-01-0097](https://saemobilus.sae.org/papers/determination-mechanisms-motor-vehicle-structural-restitution-crash-test-data-1999-01-0097) | Search summary only | Rebound falls as speed rises |
| [10] [SAE 2009-01-0093](https://saemobilus.sae.org/articles/development-a-variable-deceleration-rate-approach-rollover-crash-reconstruction-2009-01-0093) and related rollover papers | Search summary only | 0.36 to 0.65 g while rolling over, 0.44 g average |
| [11] [Batista, two-car restitution](https://arxiv.org/abs/physics/0601168) | Paper, partly read | Contact force grows linearly with crush; constant rebound speed |
| [12] [Chrono tyre models](https://api.projectchrono.org/wheeled_tire.html) | BSD-3, docs read | TMeasy: a tyre curve from few, understandable numbers |

Also relevant but not watched: the GDC talk [Vehicle Physics and Tire Dynamics in Just Cause 4](https://gdcvault.com/play/1026035/Vehicle-Physics-and-Tire-Dynamics) (abstract read).

## 6. Steps

Sizes: S = part of a session, M = one session, L = two or more. Targets are proposals. Each step is its own commit, and the owner tries it before the next.

### Step 0. Keep the measurements (S) - done
Result: `crates/cars/examples/physics_probe.rs` (in `crates/engine` until 2026-12-23).

Turn the temporary program into tests or an example, so every later step shows before and after. No behaviour change, hashes unchanged.

### Step 1. Correct friction while crushing (S to M) - done
Result: done in the multi-car work (`car/friction.rs`). Measured again: at 30 degrees and 60 km/h the car keeps 10.7 m/s along the wall (1.7 before), effective friction 0.58.

- Do: hand back the friction that belongs to the returned normal impulse, for boxes and in `pair.rs`.
- Expect: at 30 degrees and 60 km/h the car keeps at least 7 m/s along the wall and scrapes on; effective friction at most 0.65. Straight wall hits change little.
- Risk: rapier's default friction model solves friction per group of contacts, not per point, so the share may have to come from the car's change in velocity. Off-centre hits will turn the car differently; dents and test limits move slightly.

### Step 2. Bump stop (S to M) - done
Result: spec 3.12 "Bump stop". The tyre is at most 0.02 m in the ground after a 1.5 m drop and the 60 km/h ramp jump, 0.034 m after the ramp at 40 km/h. The wheels are drawn where they stand after the step, so this is also what the player sees. Open: hard landings make no sound now, as the body no longer touches the ground.

- Do: past the end of travel, add a stiff, damped push per wheel, computed from the real ray distance (rapier's clamped length hides it).
- Expect: a tyre at most 3 cm in the ground after a 1.5 m drop or a 60 km/h ramp jump; a short, firm landing.
- Risk: too stiff throws the car up again at 60 steps per second, so the force per step must be limited. Hard landings may start to dent the floor.

### Step 3. Own tyre and wheel model (L) - done
Result (2026-12-23): spec 3.12 "Wheels and tyres". The owner drove the new model and confirmed it; it is the only one now, the library's is removed (commit `7446c42`). Slightly off the expected values: the turn ends after 0.18 s at 50 km/h, the side force of the whole car peaks at 8 to 10 degrees, cornering at 110 km/h is 13 % lower. No driver aid was added. Open: the nose can be up to 0.03 m (rarely 0.04) inside a pillar in the step of first contact, and a car with a badly bent frame takes longer to 50 km/h (7.7 instead of 6.5 s after an 88 km/h side hit).

- Both models stay in the program until the owner has driven the new one and confirmed it. The car data file names the model (`library` or `own`); its hot reload switches a running car, so the two can be compared on the same drive. `library` stays the default, and its hashes stay unchanged, until the owner confirms. Only then does the default change; removing the old model is a separate commit.
- Do, in our own code on rapier ray casts, beside the library's vehicle controller:
  - 3a: side and forward force from slip curves with a peak and a lower sliding value, sharing one grip limit; forces fade in over a short rolling distance; parking hold at low speed.
  - 3b: a spin speed per wheel, so wheels lock, spin and are drawn that way; pedals build up over about 0.1 to 0.2 s.
- Expect: grip peaks at about 5 to 8 degrees and falls 10 to 25 % when sliding; the turn ends 0.2 to 0.4 s after release; locked wheels stand still; no creep on 15 degrees. Braking distance and 0-100 stay within 10 %.
- Risk: the car can become too easy to spin with keyboard steering, so a light steering or stability aid may be needed. It gets its own strength value in the car file (0 = off) and is added only if driving shows the need. Tyre models are unstable near standstill. Curves and slip are computed without trigonometry (section 7, portable maths). The bent-wheel pull has to be tuned again. The car file format needs a new version.

### Step 4. Softer start, stronger end, small rebound (M)
- Do: let the crush force grow with depth instead of one threshold; give back a small rebound speed, larger in slow hits.
- Expect: rebound 0.1 to 0.2 at 5 to 10 km/h and 0.03 to 0.1 at 50; no single step above about 40 g at 80 km/h; dents at 30 and 50 km/h within 15 % of today.
- Risk: changes the look of dents the owner has approved, and the thresholds of parts and glass. Compare screenshots.

### Step 5. Smooth motion between steps (M)
- Do: keep the last two states of cars, wheels, parts and debris, and draw in between; the camera follows the drawn car.
- Expect: no visible jumps when a frame has 0 or 2 steps. **Hashes do not change.**
- Risk: the picture is up to one step (17 ms) behind. Reset, launch and car switch must not blend. Touches the renderer, which other branches also change.

### Step 6. Solid parts (M)
- Do: free parts collide with car bodies, other cars and each other, starting a few steps after they come off.
- Expect: a hood slides off the roof and a car can push a bumper along.
- Risk: a part born inside the body gets thrown out, hence the delay; more contacts cost time.

### Step 7. Later: a world that reacts (M to L)
Movable props (cones, barrels, light barriers) as dynamic bodies. New content and scene format, so decide separately.

## 7. Rules for all steps

- **When:** steps 1 to 6 touch `car.rs`, `car_params.rs`, `parts.rs`, the renderer or files next to them. They start only after `feature/car-crossover` is in `main`. This plan changes no file of that branch.
- **State hashes will change** in steps 1, 2, 3, 4 and 6. The hash is a fingerprint of the exact positions and speeds after a fixed run; different physics gives a different one. It is not an error. What must hold is that the same build gives the same value every time. Each step records old and new values and the reason. Steps 0 and 5 must not change any. The sphere and `--physics` hashes must never change.
- **Portable maths:** new simulation code must give the same bits on Windows and Linux, for the planned online play (`docs/PLAN_NETWORK.md` on `claude/network-determinism-f54cfe`). Use only `+ - * /` and square roots, as `lattice.rs` does. No system `sin`, `cos`, `atan2`, `exp`, `powf` or similar, directly or hidden in `glam` calls such as `Quat::from_rotation_y`; no `mul_add`. Slip is a ratio of speeds instead of an angle from `atan2`; angles in data files are converted once by a function of our own built from those operations. If a step cannot do without a library function, ask first: `libm` is already in `Cargo.lock` through rapier, but using it directly would be a new dependency.
- **What this does not promise:** today some car scenes already give different hashes on the two systems, and the cause is not found (step 0 of the network plan). New code must not add to it; the whole game matching is that plan's work. CI compares nothing across systems yet, so a Linux check of each step needs a pushed branch, which needs the owner's OK.
- **Cost:** 3,000 headless car steps took about 1.07 s in the journal (0.36 ms per step). Limit: at most 0.2 ms more per step for steps 1 to 4 together.
- **Crates:** none are needed.
- **Memory:** 8 GB machine, one cargo build at a time.

## 8. Decisions of the owner (2026-12-22)

1. The order is approved. Start with steps 0, 1 and 2 after `feature/car-crossover` is merged into `main`.
2. Step 3, our own tyre and wheel model, is approved. The old model stays switchable until the owner has driven the new one and confirmed it.
3. Handling: grippy, with a slide that can be caught; a light driver aid if needed.
4. Step 7 (movable props): later.
5. New code uses portable maths, the same on Windows and Linux, for the future online play.
6. New crates only with the owner's permission.
