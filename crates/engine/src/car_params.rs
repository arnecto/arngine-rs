//! The car's parameters as data (spec section 3.12): `assets/cars/<type>.json` (see
//! `CarType::data_file`), read at start and hot reloaded.
//!
//! The field names below are the keys of the file and carry the units. Change them only
//! together with `FORMAT_VERSION`. `CarParams::default` holds the built-in values, used
//! when the file is missing or broken; a test keeps them equal to the shipped file.
//!
//! Everything read is checked (`CarParams::from_json`): an unknown version, unknown or
//! missing fields and values outside their range are errors, never panics. The ranges
//! keep the simulation finite and stable at the fixed step.
//!
//! What stays in code is geometry tied to the model (body points, collision parts, wheel
//! size and positions, the rigid core box, hinge axes), solver settings and the scene.
//! No window, GPU or wall-clock dependency.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::car::{CarSim, GRAVITY};
use crate::car_type::CarType;
use crate::debris::MAX_PIECES;
use crate::vehicle::WHEEL_COUNT;

/// The only version that can be read.
pub const FORMAT_VERSION: u32 = 9;
/// Larger files are not read.
const MAX_FILE_BYTES: u64 = 1 << 16;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarParams {
    pub version: u32,
    pub wheel_model: WheelModel,
    pub mass: MassParams,
    pub engine: EngineParams,
    pub brakes: BrakeParams,
    pub steering: SteeringParams,
    pub suspension: SuspensionParams,
    pub tyres: TyreParams,
    pub own_tyres: OwnTyreParams,
    pub own_wheels: OwnWheelParams,
    pub damage_zones: ZoneSet,
    pub parts: PartsParams,
    pub driving_damage: DriveDamageParams,
    pub breakage: BreakageParams,
    pub air: AirParams,
}

/// What moves the wheels of a car (`vehicle`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WheelModel {
    /// rapier's vehicle controller, with the tyres of `TyreParams`.
    Library,
    /// The engine's own wheels, with the tyres of `OwnTyreParams`.
    #[default]
    Own,
}

impl WheelModel {
    pub const ALL: [Self; 2] = [Self::Library, Self::Own];

    /// The name in the car data and on the command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Own => "own",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| model.name() == name)
    }

    /// All names, for messages.
    pub fn names() -> String {
        Self::ALL.map(Self::name).join(", ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MassParams {
    pub mass_kg: f32,
    /// Above flat ground with the car at rest.
    pub centre_of_mass_height_m: f32,
    /// Principal inertia about the car's x axis.
    pub inertia_roll_kgm2: f32,
    /// About y.
    pub inertia_yaw_kgm2: f32,
    /// About z.
    pub inertia_pitch_kgm2: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineParams {
    /// Total drive force on the rear wheels, fading out towards the top speed.
    pub drive_force_n: f32,
    pub top_speed_mps: f32,
    pub reverse_force_n: f32,
    pub top_reverse_speed_mps: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrakeParams {
    /// Brake limits per wheel, as impulse per step.
    pub front_impulse_ns_per_step: f32,
    pub rear_impulse_ns_per_step: f32,
    /// Of the library's wheels; the own ones have theirs in `OwnWheelParams`.
    pub handbrake_impulse_ns_per_step: f32,
    /// Engine braking and rolling resistance when no pedal is pressed.
    pub coast_impulse_ns_per_step: f32,
    /// Below this forward speed the pedal for the other direction drives instead of
    /// braking.
    pub direction_change_speed_mps: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringParams {
    /// Largest front wheel angle, at a standstill.
    pub max_angle_rad: f32,
    /// At this speed the largest angle has halved.
    pub halving_speed_mps: f32,
    /// Steering speed towards a larger angle and back towards straight.
    pub rate_radps: f32,
    pub return_rate_radps: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuspensionParams {
    pub rest_length_m: f32,
    /// How far the suspension may move from the rest length.
    pub travel_m: f32,
    /// Spring force per wheel = stiffness * compression * car mass.
    pub stiffness_per_s2: f32,
    pub damping_compression_per_s: f32,
    pub damping_relaxation_per_s: f32,
    pub max_force_n: f32,
    /// The bump stops work from this far before the end of the upward travel on.
    pub bump_stop_length_m: f32,
    /// How far beyond the end they let a wheel come: the give of rubber and tyre.
    pub bump_stop_give_m: f32,
    /// A stop pushes only once stopping the wheel in time takes more than this.
    pub bump_stop_deceleration_mps2: f32,
    /// The most that one stop bears; a harder fall brings the body down to the ground.
    pub bump_stop_max_force_n: f32,
}

/// The tyres of `WheelModel::Library`; `roll_influence` is for both models.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TyreParams {
    /// Tyre friction relative to the load on the wheel.
    pub front_grip: f32,
    pub rear_grip: f32,
    pub handbrake_rear_grip: f32,
    /// How much of the real lever arm a tyre's side force has for rolling the body
    /// (1 = physical).
    pub roll_influence: f32,
}

/// The tyres of `WheelModel::Own` (`vehicle/tyre.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnTyreParams {
    /// The most friction, relative to the load on the wheel, which a tyre has at its peak
    /// slip. More at the rear keeps the tail behind in a slide.
    pub front_grip: f32,
    pub rear_grip: f32,
    /// Sideways over forward speed of a tyre at its best grip (0.12 is 6.8 degrees). Grip
    /// over peak slip says how stiff an axle is: the more it is alike in front and at the
    /// rear, the less the car pushes over its front wheels.
    pub front_peak_slip: f32,
    pub rear_peak_slip: f32,
    /// How much more steeply the side force rises at first than the straight line to the
    /// peak: more makes the car answer to the first bit of steering.
    pub steepness: f32,
    /// Share of the grip left to a tyre that only slides.
    pub slide_share: f32,
    /// A tyre has two thirds of a new side force after rolling this far.
    pub relaxation_length_m: f32,
}

/// The wheels of `WheelModel::Own` as things that turn, and the pedals that turn and brake
/// them (`vehicle/own.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnWheelParams {
    /// Of one wheel about its axle, brake disc and tyre included.
    pub inertia_kgm2: f32,
    /// What the handbrake takes from each rear wheel per step, at the surface of the tyre.
    /// It locks the wheel if that is more than the grip.
    pub handbrake_impulse_ns_per_step: f32,
    /// A pedal, and the handbrake, is all the way down or up this long after its key.
    pub pedal_build_up_s: f32,
    pub pedal_release_s: f32,
    /// The most that the differential takes from the faster rear wheel for the slower one
    /// per step, at the surface of the tyre. 0 is an open differential; more than the grip
    /// locks both wheels together.
    pub differential_impulse_ns_per_step: f32,
}

/// How one kind of structure gives way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneParams {
    /// Contact impulse of one step up to which the structure holds.
    pub threshold_ns_per_step: f32,
    /// Share of the impulse above the threshold that the structure does not pass on: the
    /// car keeps that momentum and moves on into the obstacle.
    pub softness: f32,
    /// Width of the smooth transition around the contact area.
    pub radius_m: f32,
    /// Largest depth that this zone adds.
    pub max_depth_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneSet {
    /// Front and rear ends.
    pub crumple: ZoneParams,
    /// Doors, roof, bonnet and fender skin.
    pub panel: ZoneParams,
    /// Passenger cell, engine block and frame rails; also what is left of an end once its
    /// crumple zone is used up.
    pub core: ZoneParams,
    /// Share of the threshold that a point-like contact (the pillar, a corner) meets.
    pub narrow_contact_strength: f32,
    /// A contact area at least this wide meets the full strength of the structure.
    pub full_strength_width_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartParams {
    pub mass_kg: f32,
    /// Displacement of a body point of the part above which it comes loose.
    pub loosen_m: f32,
    /// And above which it breaks off.
    pub break_off_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartsParams {
    pub bumpers: PartParams,
    pub hood: PartParams,
    pub doors: PartParams,
    pub rear_doors: PartParams,
    /// The boot lid.
    pub trunk: PartParams,
    /// A hinge whose two sides are pulled further apart than this tears off.
    pub hinge_break_stretch_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriveDamageParams {
    /// A wheel mounting pushed further than this bends the wheel; at `wheel_bend_full_m`
    /// it is bent as far as it goes.
    pub wheel_bend_start_m: f32,
    pub wheel_bend_full_m: f32,
    pub max_toe_rad: f32,
    pub max_camber_rad: f32,
    /// The engine loses power as the front is pushed in from the start to the full depth,
    /// down to `lowest_engine_power` (a share of the full force).
    pub engine_damage_start_m: f32,
    pub engine_damage_full_m: f32,
    pub lowest_engine_power: f32,
    /// The bent frame (body lattice): a turn of the frame at a wheel up to the start angle
    /// does nothing; at the full angle the wheel counts as fully misaligned.
    pub frame_bend_start_rad: f32,
    pub frame_bend_full_rad: f32,
    /// Most that the frame turns (beyond the start angle) or leans a wheel.
    pub max_frame_angle_rad: f32,
    /// What steers is this times the square of the frame's turn (beyond the start angle),
    /// so that a badly bent car pulls much harder than a slightly bent one, and the most
    /// it steers. The drawn wheel takes the whole turn.
    pub frame_toe_per_rad: f32,
    pub max_frame_toe_rad: f32,
    /// Lean of a wheel per metre that the frame has moved it sideways.
    pub frame_camber_radpm: f32,
    /// Share of the drive force lost with all four wheels fully misaligned.
    pub frame_drive_loss: f32,
    /// Added brake limit of a fully misaligned wheel that is not driven.
    pub frame_scrub_impulse_ns_per_step: f32,
}

/// Breaking glass and lamps and the debris. Looks only: none of it changes the driving.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakageParams {
    /// A window cracks or shatters when a hit of this speed is felt at it. A hit is felt
    /// less the further away it is, down to nothing at `glass_reach_m`.
    pub glass_crack_speed_mps: f32,
    pub glass_shatter_speed_mps: f32,
    pub glass_reach_m: f32,
    /// And when a point of the pane has been moved this far by dents.
    pub glass_crack_strain_m: f32,
    pub glass_shatter_strain_m: f32,
    /// The same for the lamps, which break at once.
    pub lamp_break_speed_mps: f32,
    pub lamp_reach_m: f32,
    pub lamp_break_strain_m: f32,
    /// Most shards and chips on the ground and in the air; the oldest are used again.
    pub max_pieces: u32,
    pub shards_per_m2: f32,
    pub lamp_shards: u32,
    /// Chips of paint and plastic per metre of crushing.
    pub body_pieces_per_m: f32,
    /// Sparks fly where the body slides faster than this along something.
    pub spark_scrape_speed_mps: f32,
    /// Most sparks started in one step; 0 turns them off.
    pub sparks_per_step: u32,
}

/// Air resistance (spec section 3.12, world physics). The drag acts at the centre of mass,
/// per car axis, as `0.5 * density * drag area * speed^2` against the motion along that
/// axis. In the air (no wheel and no body part touching anything) a moment also turns the
/// leading end of the car towards where it is going, so a car in flight lowers its nose
/// as it falls; it is stronger than a real car's, which hardly turns in a short flight.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirParams {
    pub density_kgpm3: f32,
    /// Drag coefficient times area, along the car (x), up (y) and across (z).
    pub drag_area_front_m2: f32,
    pub drag_area_top_m2: f32,
    pub drag_area_side_m2: f32,
    /// In flight: moment per (m/s)^2 of speed and per unit of the sine of the angle between
    /// the leading end and the direction of travel.
    pub flight_turn_nms2pm2: f32,
    /// In flight: damping of the turning (pitch and yaw), per m/s of speed.
    pub flight_damping_nmspm: f32,
}

impl Default for CarParams {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            wheel_model: WheelModel::Own,
            mass: MassParams {
                mass_kg: 1500.0,
                centre_of_mass_height_m: 0.6,
                // A solid 4.5 x 1.4 x 1.8 box.
                inertia_roll_kgm2: 650.0,
                inertia_yaw_kgm2: 2936.0,
                inertia_pitch_kgm2: 2776.0,
            },
            engine: EngineParams {
                drive_force_n: 6000.0,
                top_speed_mps: 45.0,
                reverse_force_n: 4000.0,
                top_reverse_speed_mps: 8.0,
            },
            brakes: BrakeParams {
                front_impulse_ns_per_step: 60.0,
                rear_impulse_ns_per_step: 40.0,
                handbrake_impulse_ns_per_step: 80.0,
                coast_impulse_ns_per_step: 4.0,
                direction_change_speed_mps: 0.5,
            },
            steering: SteeringParams {
                max_angle_rad: 0.6,
                halving_speed_mps: 6.5,
                rate_radps: 1.2,
                return_rate_radps: 2.5,
            },
            // Stiffness 12 gives about 1.1 Hz and 0.2 m of sag at rest.
            suspension: SuspensionParams {
                rest_length_m: 0.55,
                travel_m: 0.35,
                stiffness_per_s2: 12.0,
                damping_compression_per_s: 1.4,
                damping_relaxation_per_s: 2.0,
                max_force_n: 25_000.0,
                bump_stop_length_m: 0.08,
                bump_stop_give_m: 0.02,
                bump_stop_deceleration_mps2: 30.0,
                bump_stop_max_force_n: 40_000.0,
            },
            // The physical rolling moment (1) lets quick left-right steering lift two
            // wheels far off the ground.
            tyres: TyreParams {
                front_grip: 1.0,
                rear_grip: 1.1,
                handbrake_rear_grip: 0.7,
                roll_influence: 0.65,
            },
            // With these the car slides at the front before the rear, grips about as well as
            // with the library, and is straight again 0.2 to 0.4 s after a turn.
            own_tyres: OwnTyreParams {
                front_grip: 1.05,
                rear_grip: 1.6,
                front_peak_slip: 0.09,
                rear_peak_slip: 0.15,
                steepness: 1.6,
                slide_share: 0.82,
                relaxation_length_m: 0.65,
            },
            // The handbrake is well above the grip of a rear tyre, so it locks the wheels. With
            // an open differential the car follows the steering best.
            own_wheels: OwnWheelParams {
                inertia_kgm2: 1.2,
                handbrake_impulse_ns_per_step: 150.0,
                pedal_build_up_s: 0.15,
                pedal_release_s: 0.1,
                differential_impulse_ns_per_step: 0.0,
            },
            damage_zones: ZoneSet {
                crumple: ZoneParams {
                    threshold_ns_per_step: 4200.0,
                    softness: 1.0,
                    radius_m: 0.45,
                    max_depth_m: 0.72,
                },
                panel: ZoneParams {
                    threshold_ns_per_step: 3000.0,
                    softness: 0.9,
                    radius_m: 0.55,
                    max_depth_m: 0.26,
                },
                core: ZoneParams {
                    threshold_ns_per_step: 14_000.0,
                    softness: 0.5,
                    radius_m: 0.35,
                    max_depth_m: 0.1,
                },
                narrow_contact_strength: 0.6,
                full_strength_width_m: 1.2,
            },
            parts: PartsParams {
                bumpers: PartParams {
                    mass_kg: 12.0,
                    loosen_m: 0.08,
                    break_off_m: 0.4,
                },
                hood: PartParams {
                    mass_kg: 18.0,
                    loosen_m: 0.2,
                    break_off_m: 0.52,
                },
                doors: PartParams {
                    mass_kg: 28.0,
                    loosen_m: 0.08,
                    break_off_m: 0.2,
                },
                // They reach into the rear crumple zone, so they need more than the
                // front doors, or a moderate rear hit would open them.
                rear_doors: PartParams {
                    mass_kg: 24.0,
                    loosen_m: 0.14,
                    break_off_m: 0.3,
                },
                trunk: PartParams {
                    mass_kg: 20.0,
                    loosen_m: 0.16,
                    break_off_m: 0.5,
                },
                hinge_break_stretch_m: 0.3,
            },
            driving_damage: DriveDamageParams {
                wheel_bend_start_m: 0.04,
                wheel_bend_full_m: 0.12,
                max_toe_rad: 0.06,
                max_camber_rad: 0.16,
                engine_damage_start_m: 0.08,
                engine_damage_full_m: 0.65,
                lowest_engine_power: 0.4,
                frame_bend_start_rad: 0.015,
                frame_bend_full_rad: 0.3,
                max_frame_angle_rad: 0.3,
                frame_toe_per_rad: 0.45,
                max_frame_toe_rad: 0.035,
                frame_camber_radpm: 0.6,
                frame_drive_loss: 0.25,
                frame_scrub_impulse_ns_per_step: 8.0,
            },
            breakage: BreakageParams {
                glass_crack_speed_mps: 8.0,
                glass_shatter_speed_mps: 15.0,
                glass_reach_m: 4.5,
                glass_crack_strain_m: 0.015,
                glass_shatter_strain_m: 0.08,
                lamp_break_speed_mps: 5.0,
                lamp_reach_m: 1.2,
                lamp_break_strain_m: 0.04,
                max_pieces: 4000,
                shards_per_m2: 350.0,
                lamp_shards: 60,
                body_pieces_per_m: 300.0,
                spark_scrape_speed_mps: 4.0,
                sparks_per_step: 4,
            },
            air: AirParams {
                density_kgpm3: 1.2,
                // 0.3 x 2.2 m2 frontal, 1.0 x 7 m2 from above, 0.9 x 6 m2 from the side.
                drag_area_front_m2: 0.66,
                drag_area_top_m2: 7.0,
                drag_area_side_m2: 5.4,
                flight_turn_nms2pm2: 60.0,
                flight_damping_nmspm: 300.0,
            },
        }
    }
}

/// Why a car data file could not be read or used.
#[derive(Debug)]
pub enum ParamsError {
    Io(io::Error),
    TooLarge,
    /// Not JSON, or not the structure of the format (with line and column).
    Json(serde_json::Error),
    UnsupportedVersion(u64),
    /// A value outside its range; NaN and infinity are outside every range.
    OutOfRange {
        key: &'static str,
        value: f32,
        min: f32,
        max: f32,
    },
    /// Values that are each in range but do not fit together.
    Inconsistent(&'static str),
}

impl fmt::Display for ParamsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::TooLarge => write!(f, "the file is larger than {MAX_FILE_BYTES} bytes"),
            Self::Json(error) => write!(f, "{error}"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "unsupported version {version} (this build reads version {FORMAT_VERSION})"
            ),
            Self::OutOfRange {
                key,
                value,
                min,
                max,
            } => write!(f, "{key} is {value}, allowed {min} to {max}"),
            Self::Inconsistent(rule) => write!(f, "{rule}"),
        }
    }
}

impl std::error::Error for ParamsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

/// Checks `min <= value <= max`; fails for NaN.
fn check(key: &'static str, value: f32, min: f32, max: f32) -> Result<(), ParamsError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ParamsError::OutOfRange {
            key,
            value,
            min,
            max,
        })
    }
}

fn require(holds: bool, rule: &'static str) -> Result<(), ParamsError> {
    if holds {
        Ok(())
    } else {
        Err(ParamsError::Inconsistent(rule))
    }
}

/// Only the version, read first so that a newer file gets a clear message.
#[derive(Deserialize)]
struct VersionProbe {
    version: u64,
}

impl CarParams {
    /// Parses and checks the text of a car data file.
    pub fn from_json(text: &str) -> Result<Self, ParamsError> {
        // Some Windows editors put a byte order mark in front; the parser refuses it.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let probe: VersionProbe = serde_json::from_str(text).map_err(ParamsError::Json)?;
        if probe.version != u64::from(FORMAT_VERSION) {
            return Err(ParamsError::UnsupportedVersion(probe.version));
        }
        let params: Self = serde_json::from_str(text).map_err(ParamsError::Json)?;
        params.validate()?;
        Ok(params)
    }

    pub fn load(path: &Path) -> Result<Self, ParamsError> {
        let mut text = String::new();
        File::open(path)
            .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_string(&mut text))
            .map_err(ParamsError::Io)?;
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(ParamsError::TooLarge);
        }
        Self::from_json(&text)
    }

    /// Checks every value against its range and the values against each other.
    fn validate(&self) -> Result<(), ParamsError> {
        let m = &self.mass;
        check("mass_kg", m.mass_kg, 200.0, 10_000.0)?;
        check(
            "centre_of_mass_height_m",
            m.centre_of_mass_height_m,
            0.2,
            1.2,
        )?;
        for (key, inertia) in [
            ("inertia_roll_kgm2", m.inertia_roll_kgm2),
            ("inertia_yaw_kgm2", m.inertia_yaw_kgm2),
            ("inertia_pitch_kgm2", m.inertia_pitch_kgm2),
        ] {
            // Relative to the mass, because the suspension forces grow with the mass.
            check(key, inertia, 0.2 * m.mass_kg, 10.0 * m.mass_kg)?;
        }

        let e = &self.engine;
        check("drive_force_n", e.drive_force_n, 0.0, 100_000.0)?;
        check("top_speed_mps", e.top_speed_mps, 1.0, 120.0)?;
        check("reverse_force_n", e.reverse_force_n, 0.0, 100_000.0)?;
        check("top_reverse_speed_mps", e.top_reverse_speed_mps, 1.0, 120.0)?;

        let b = &self.brakes;
        for (key, impulse) in [
            ("front_impulse_ns_per_step", b.front_impulse_ns_per_step),
            ("rear_impulse_ns_per_step", b.rear_impulse_ns_per_step),
            (
                "handbrake_impulse_ns_per_step",
                b.handbrake_impulse_ns_per_step,
            ),
            ("coast_impulse_ns_per_step", b.coast_impulse_ns_per_step),
        ] {
            check(key, impulse, 0.0, 2000.0)?;
        }
        check(
            "direction_change_speed_mps",
            b.direction_change_speed_mps,
            0.05,
            5.0,
        )?;

        let s = &self.steering;
        check("max_angle_rad", s.max_angle_rad, 0.0, 1.2)?;
        check("halving_speed_mps", s.halving_speed_mps, 0.5, 200.0)?;
        check("rate_radps", s.rate_radps, 0.1, 20.0)?;
        check("return_rate_radps", s.return_rate_radps, 0.1, 20.0)?;

        let s = &self.suspension;
        check("rest_length_m", s.rest_length_m, 0.2, 1.0)?;
        check("travel_m", s.travel_m, 0.05, 1.0)?;
        check("stiffness_per_s2", s.stiffness_per_s2, 5.0, 100.0)?;
        check(
            "damping_compression_per_s",
            s.damping_compression_per_s,
            0.0,
            8.0,
        )?;
        check(
            "damping_relaxation_per_s",
            s.damping_relaxation_per_s,
            0.0,
            8.0,
        )?;
        check("max_force_n", s.max_force_n, 1000.0, 1_000_000.0)?;
        check("bump_stop_length_m", s.bump_stop_length_m, 0.0, 0.3)?;
        check("bump_stop_give_m", s.bump_stop_give_m, 0.0, 0.1)?;
        check(
            "bump_stop_deceleration_mps2",
            s.bump_stop_deceleration_mps2,
            0.0,
            1000.0,
        )?;
        check(
            "bump_stop_max_force_n",
            s.bump_stop_max_force_n,
            0.0,
            10_000_000.0,
        )?;
        require(
            s.travel_m <= s.rest_length_m,
            "travel_m must not exceed rest_length_m",
        )?;
        require(
            GRAVITY / (WHEEL_COUNT as f32 * s.stiffness_per_s2) <= s.travel_m,
            "the sag at rest (9.81 / (4 * stiffness_per_s2)) must not exceed travel_m",
        )?;

        let t = &self.tyres;
        check("front_grip", t.front_grip, 0.0, 5.0)?;
        check("rear_grip", t.rear_grip, 0.0, 5.0)?;
        check("handbrake_rear_grip", t.handbrake_rear_grip, 0.0, 5.0)?;
        check("roll_influence", t.roll_influence, 0.0, 1.0)?;

        let t = &self.own_tyres;
        check("own_tyres front_grip", t.front_grip, 0.0, 5.0)?;
        check("own_tyres rear_grip", t.rear_grip, 0.0, 5.0)?;
        check("front_peak_slip", t.front_peak_slip, 0.02, 1.0)?;
        check("rear_peak_slip", t.rear_peak_slip, 0.02, 1.0)?;
        check("steepness", t.steepness, 1.0, 10.0)?;
        check("slide_share", t.slide_share, 0.3, 0.98)?;
        check("relaxation_length_m", t.relaxation_length_m, 0.05, 2.0)?;

        let w = &self.own_wheels;
        check("inertia_kgm2", w.inertia_kgm2, 0.1, 20.0)?;
        for (key, impulse) in [
            (
                "own_wheels handbrake_impulse_ns_per_step",
                w.handbrake_impulse_ns_per_step,
            ),
            (
                "differential_impulse_ns_per_step",
                w.differential_impulse_ns_per_step,
            ),
        ] {
            check(key, impulse, 0.0, 2000.0)?;
        }
        check("pedal_build_up_s", w.pedal_build_up_s, 0.0, 1.0)?;
        check("pedal_release_s", w.pedal_release_s, 0.0, 1.0)?;

        let z = &self.damage_zones;
        for zone in [&z.crumple, &z.panel, &z.core] {
            check(
                "threshold_ns_per_step",
                zone.threshold_ns_per_step,
                100.0,
                10_000_000.0,
            )?;
            check("softness", zone.softness, 0.0, 1.0)?;
            check("radius_m", zone.radius_m, 0.05, 3.0)?;
            check("max_depth_m", zone.max_depth_m, 0.0, 1.2)?;
        }
        check(
            "narrow_contact_strength",
            z.narrow_contact_strength,
            0.05,
            1.0,
        )?;
        check("full_strength_width_m", z.full_strength_width_m, 0.1, 5.0)?;

        let p = &self.parts;
        for part in [&p.bumpers, &p.hood, &p.doors, &p.rear_doors, &p.trunk] {
            check("parts mass_kg", part.mass_kg, 0.5, 200.0)?;
            check("loosen_m", part.loosen_m, 0.005, 3.0)?;
            check("break_off_m", part.break_off_m, 0.005, 3.0)?;
            require(
                part.loosen_m <= part.break_off_m,
                "loosen_m must not exceed break_off_m",
            )?;
        }
        check("hinge_break_stretch_m", p.hinge_break_stretch_m, 0.05, 2.0)?;

        let d = &self.driving_damage;
        check("wheel_bend_start_m", d.wheel_bend_start_m, 0.0, 1.0)?;
        check("wheel_bend_full_m", d.wheel_bend_full_m, 0.001, 2.0)?;
        check("max_toe_rad", d.max_toe_rad, 0.0, 0.5)?;
        check("max_camber_rad", d.max_camber_rad, 0.0, 0.6)?;
        check("engine_damage_start_m", d.engine_damage_start_m, 0.0, 2.0)?;
        check("engine_damage_full_m", d.engine_damage_full_m, 0.001, 3.0)?;
        check("lowest_engine_power", d.lowest_engine_power, 0.0, 1.0)?;
        check("frame_bend_start_rad", d.frame_bend_start_rad, 0.0, 0.5)?;
        check("frame_bend_full_rad", d.frame_bend_full_rad, 0.001, 1.0)?;
        check("max_frame_angle_rad", d.max_frame_angle_rad, 0.0, 0.5)?;
        check("frame_toe_per_rad", d.frame_toe_per_rad, 0.0, 5.0)?;
        check("max_frame_toe_rad", d.max_frame_toe_rad, 0.0, 0.2)?;
        check("frame_camber_radpm", d.frame_camber_radpm, 0.0, 3.0)?;
        check("frame_drive_loss", d.frame_drive_loss, 0.0, 0.9)?;
        check(
            "frame_scrub_impulse_ns_per_step",
            d.frame_scrub_impulse_ns_per_step,
            0.0,
            200.0,
        )?;
        require(
            d.frame_bend_start_rad < d.frame_bend_full_rad,
            "frame_bend_start_rad must be below frame_bend_full_rad",
        )?;
        require(
            d.wheel_bend_start_m < d.wheel_bend_full_m,
            "wheel_bend_start_m must be below wheel_bend_full_m",
        )?;
        require(
            d.engine_damage_start_m < d.engine_damage_full_m,
            "engine_damage_start_m must be below engine_damage_full_m",
        )?;

        let b = &self.breakage;
        for (key, speed) in [
            ("glass_crack_speed_mps", b.glass_crack_speed_mps),
            ("glass_shatter_speed_mps", b.glass_shatter_speed_mps),
            ("lamp_break_speed_mps", b.lamp_break_speed_mps),
        ] {
            check(key, speed, 0.5, 200.0)?;
        }
        check("glass_reach_m", b.glass_reach_m, 0.1, 20.0)?;
        check("lamp_reach_m", b.lamp_reach_m, 0.1, 20.0)?;
        for (key, strain) in [
            ("glass_crack_strain_m", b.glass_crack_strain_m),
            ("glass_shatter_strain_m", b.glass_shatter_strain_m),
            ("lamp_break_strain_m", b.lamp_break_strain_m),
        ] {
            check(key, strain, 0.001, 3.0)?;
        }
        check("max_pieces", b.max_pieces as f32, 0.0, MAX_PIECES as f32)?;
        check("shards_per_m2", b.shards_per_m2, 0.0, 2000.0)?;
        check("lamp_shards", b.lamp_shards as f32, 0.0, 500.0)?;
        check("body_pieces_per_m", b.body_pieces_per_m, 0.0, 2000.0)?;
        check(
            "spark_scrape_speed_mps",
            b.spark_scrape_speed_mps,
            0.5,
            200.0,
        )?;
        check("sparks_per_step", b.sparks_per_step as f32, 0.0, 32.0)?;

        let a = &self.air;
        check("density_kgpm3", a.density_kgpm3, 0.0, 10.0)?;
        for (key, area) in [
            ("drag_area_front_m2", a.drag_area_front_m2),
            ("drag_area_top_m2", a.drag_area_top_m2),
            ("drag_area_side_m2", a.drag_area_side_m2),
        ] {
            check(key, area, 0.0, 50.0)?;
        }
        // Relative to the pitch inertia, like the suspension: the step must stay stable.
        let inertia = m.inertia_pitch_kgm2.min(m.inertia_yaw_kgm2);
        check(
            "flight_turn_nms2pm2",
            a.flight_turn_nms2pm2,
            0.0,
            0.2 * inertia,
        )?;
        check(
            "flight_damping_nmspm",
            a.flight_damping_nmspm,
            0.0,
            2.0 * inertia,
        )?;
        require(
            b.glass_crack_speed_mps <= b.glass_shatter_speed_mps,
            "glass_crack_speed_mps must not exceed glass_shatter_speed_mps",
        )?;
        require(
            b.glass_crack_strain_m <= b.glass_shatter_strain_m,
            "glass_crack_strain_m must not exceed glass_shatter_strain_m",
        )
    }
}

/// A line for the editor panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub error: bool,
}

/// The car data files of all types: the values last read from each and what its last
/// reading gave. The only reader of the files: cars are built from these values.
#[derive(Debug)]
pub struct CarFiles {
    /// The assets directory, if there is one.
    assets: Option<PathBuf>,
    /// The last good values of each type; the built-in defaults before there are any.
    params: [CarParams; CarType::ALL.len()],
    /// The wheel model of every type, whatever its file says.
    forced_model: Option<WheelModel>,
    statuses: [Status; CarType::ALL.len()],
}

impl CarFiles {
    /// Reads the file of every type for a scene that is about to start and builds `sim`
    /// with the values of its cars' types (undamaged cars, so call it before `sim` is
    /// used). `assets` is the assets directory. A type without a good file has the
    /// built-in defaults, and its status says why.
    pub fn start(assets: Option<PathBuf>, sim: &mut CarSim) -> Self {
        Self::start_with_model(assets, sim, None)
    }

    /// `start` with every car on `model`, if it is given, now and after each reload,
    /// whatever the files say.
    pub fn start_with_model(
        assets: Option<PathBuf>,
        sim: &mut CarSim,
        model: Option<WheelModel>,
    ) -> Self {
        let defaults = CarParams::default();
        let defaults = CarParams {
            wheel_model: model.unwrap_or(defaults.wheel_model),
            ..defaults
        };
        let mut files = Self {
            assets,
            params: [defaults; CarType::ALL.len()],
            forced_model: model,
            statuses: std::array::from_fn(|_| Status {
                text: String::new(),
                error: false,
            }),
        };
        let mut rebuild = false;
        for car_type in CarType::ALL {
            files.statuses[car_type.index()] = match files.read(car_type) {
                Ok(params) => {
                    files.params[car_type.index()] = params;
                    sim.set_type_params(car_type, params);
                    rebuild |= car_type == sim.car_type();
                    Self::loaded_status(car_type)
                }
                Err(error) => {
                    if model.is_some() {
                        sim.set_type_params(car_type, defaults);
                        rebuild |= car_type == sim.car_type();
                    }
                    Status {
                        text: one_line(&format!("{error}; using the built-in defaults")),
                        error: true,
                    }
                }
            };
        }
        if rebuild {
            sim.reset();
        }
        files
    }

    /// The values that cars of `car_type` are built from.
    pub fn params(&self, car_type: CarType) -> CarParams {
        self.params[car_type.index()]
    }

    pub fn status(&self, car_type: CarType) -> &Status {
        &self.statuses[car_type.index()]
    }

    /// The path of a type's file, if there is an assets directory.
    fn path(&self, car_type: CarType) -> Option<PathBuf> {
        self.assets
            .as_ref()
            .map(|dir| dir.join(car_type.data_file()))
    }

    fn read(&self, car_type: CarType) -> Result<CarParams, String> {
        match self.path(car_type) {
            Some(path) => self
                .load(&path)
                .map_err(|e| format!("cannot load car parameters {}: {e}", path.display())),
            None => Err(format!(
                "cannot load car parameters {}: cannot find the `assets` directory",
                car_type.data_file()
            )),
        }
    }

    /// Loads a file and puts in the forced wheel model.
    fn load(&self, path: &Path) -> Result<CarParams, ParamsError> {
        let mut params = CarParams::load(path)?;
        if let Some(model) = self.forced_model {
            params.wheel_model = model;
        }
        Ok(params)
    }

    fn loaded_status(car_type: CarType) -> Status {
        Status {
            text: format!("Loaded {}.", car_type.data_file()),
            error: false,
        }
    }

    /// Reads the file of `car_type` again and applies it to every car of that type in
    /// `sim`, whichever is driven, and to those built later. A file that cannot be used
    /// changes nothing: the last good values stay. The status tells which it was.
    pub fn reload(&mut self, car_type: CarType, sim: &mut CarSim) {
        let Some(path) = self.path(car_type) else {
            return;
        };
        self.statuses[car_type.index()] = match self.load(&path) {
            Ok(params) => {
                self.params[car_type.index()] = params;
                sim.set_type_params(car_type, params);
                Self::loaded_status(car_type)
            }
            Err(error) => Status {
                text: one_line(&format!(
                    "{} reload failed, keeping the last good values: {error}",
                    car_type.data_file()
                )),
                error: true,
            },
        };
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::{CAR_REST_HEIGHT, scripted_input};
    use crate::vehicle::CarInput;

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn shipped() -> PathBuf {
        assets().join(CarType::Sedan.data_file())
    }

    fn text() -> String {
        std::fs::read_to_string(shipped()).expect("read")
    }

    /// The shipped text with one piece replaced.
    fn edited(from: &str, to: &str) -> String {
        let good = text();
        assert!(good.contains(from), "{from}");
        good.replacen(from, to, 1)
    }

    fn scripted_hash(sim: &mut CarSim) -> u64 {
        for tick in 0..1000 {
            sim.step(scripted_input(tick));
        }
        sim.state_hash()
    }

    #[test]
    fn the_shipped_file_equals_the_built_in_defaults() {
        let loaded = CarParams::load(&shipped()).expect("loads");
        assert_eq!(loaded, CarParams::default());
        let marked = format!("\u{feff}{}", text());
        assert_eq!(CarParams::from_json(&marked).expect("loads"), loaded);
        let mut sim = CarSim::new();
        let files = CarFiles::start(Some(assets()), &mut sim);
        for car_type in CarType::ALL {
            let status = files.status(car_type);
            assert!(!status.error, "{}", status.text);
        }
        assert_eq!(scripted_hash(&mut sim), scripted_hash(&mut CarSim::new()));
    }

    #[test]
    fn the_crossover_file_is_the_sedans_with_its_own_mass_and_drag() {
        let path = assets().join(CarType::Crossover.data_file());
        let loaded = CarParams::load(&path).expect("loads");
        let mut expected = CarParams {
            mass: MassParams {
                mass_kg: 1600.0,
                centre_of_mass_height_m: 0.66,
                inertia_roll_kgm2: 693.3,
                inertia_yaw_kgm2: 3131.7,
                inertia_pitch_kgm2: 2961.1,
            },
            ..CarParams::default()
        };
        expected.air.drag_area_front_m2 = 0.78;
        assert_eq!(loaded, expected);
        // The inertias are the sedan's scaled by the ratio of the masses.
        let sedan = CarParams::default().mass;
        let ratio = loaded.mass.mass_kg / sedan.mass_kg;
        for (new, old) in [
            (loaded.mass.inertia_roll_kgm2, sedan.inertia_roll_kgm2),
            (loaded.mass.inertia_yaw_kgm2, sedan.inertia_yaw_kgm2),
            (loaded.mass.inertia_pitch_kgm2, sedan.inertia_pitch_kgm2),
        ] {
            assert!((new / old - ratio).abs() < 1e-3, "{new} {old}");
        }
    }

    #[test]
    fn every_types_file_is_read_at_the_start() {
        let mut sim = CarSim::new();
        let files = CarFiles::start(Some(assets()), &mut sim);
        for car_type in CarType::ALL {
            assert_eq!(
                files.status(car_type).text,
                format!("Loaded {}.", car_type.data_file())
            );
        }
        assert_eq!(files.params(CarType::Crossover).mass.mass_kg, 1600.0);
        assert_eq!(*sim.params(), files.params(CarType::Sedan));
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_one_line() {
        let mut sim = CarSim::new();
        for dir in [None, Some(PathBuf::from("no/such"))] {
            let files = CarFiles::start(dir, &mut sim);
            for car_type in CarType::ALL {
                let status = files.status(car_type);
                assert!(status.error && status.text.contains(car_type.name()));
                assert!(!status.text.contains('\n'));
                assert_eq!(files.params(car_type), CarParams::default());
            }
            assert_eq!(*sim.params(), CarParams::default());
        }
    }

    #[test]
    fn bad_files_are_errors() {
        let error = |text: &str| CarParams::from_json(text).expect_err("must fail");
        assert!(matches!(error(""), ParamsError::Json(_)));
        assert!(matches!(error("{}"), ParamsError::Json(_)));
        assert!(matches!(
            error(&edited("\"version\": 9", "\"version\": 10")),
            ParamsError::UnsupportedVersion(10)
        ));
        assert!(matches!(
            error(&edited("\"mass_kg\": 1500.0", "\"mass\": 1500.0")),
            ParamsError::Json(_)
        ));
        assert!(matches!(
            error(&edited("\"own\"", "\"mine\"")),
            ParamsError::Json(_)
        ));
        // The parser itself refuses a number too large for `f32`.
        assert!(matches!(
            error(&edited("\"mass_kg\": 1500.0", "\"mass_kg\": 1e39")),
            ParamsError::Json(_)
        ));
        for (from, to) in [
            ("\"mass_kg\": 1500.0", "\"mass_kg\": -1.0"),
            ("\"mass_kg\": 1500.0", "\"mass_kg\": 0.0"),
            ("\"radius_m\": 0.45", "\"radius_m\": 0.0"),
            ("\"halving_speed_mps\": 6.5", "\"halving_speed_mps\": 0.0"),
            ("\"rate_radps\": 1.2", "\"rate_radps\": -1.2"),
            ("\"bump_stop_give_m\": 0.02", "\"bump_stop_give_m\": -0.02"),
            ("\"rear_peak_slip\": 0.15", "\"rear_peak_slip\": 0.0"),
            ("\"slide_share\": 0.82", "\"slide_share\": 1.0"),
            ("\"inertia_kgm2\": 1.2", "\"inertia_kgm2\": 0.0"),
            ("\"pedal_release_s\": 0.1", "\"pedal_release_s\": -0.1"),
        ] {
            let error = error(&edited(from, to));
            assert!(
                matches!(error, ParamsError::OutOfRange { .. }),
                "{to}: {error}"
            );
        }
        for (from, to) in [
            ("\"loosen_m\": 0.08", "\"loosen_m\": 0.5"),
            ("\"travel_m\": 0.35", "\"travel_m\": 0.1"),
            ("\"wheel_bend_full_m\": 0.12", "\"wheel_bend_full_m\": 0.04"),
        ] {
            let error = error(&edited(from, to));
            assert!(
                matches!(error, ParamsError::Inconsistent(_)),
                "{to}: {error}"
            );
        }
    }

    /// A directory of car files for one test: the shipped ones, to be edited.
    fn temp_assets(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arngine-car-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cars")).expect("temp dir");
        for car_type in CarType::ALL {
            std::fs::copy(
                assets().join(car_type.data_file()),
                dir.join(car_type.data_file()),
            )
            .expect("copy");
        }
        dir
    }

    #[test]
    fn reload_keeps_the_last_good_values() {
        let dir = temp_assets("reload");
        let path = dir.join(CarType::Sedan.data_file());
        std::fs::write(
            &path,
            edited("\"drive_force_n\": 6000.0", "\"drive_force_n\": 9000.0"),
        )
        .expect("write");
        let mut sim = CarSim::new();
        let mut files = CarFiles::start(Some(dir.clone()), &mut sim);
        assert_eq!(sim.params().engine.drive_force_n, 9000.0);
        let other = files.status(CarType::Crossover).clone();
        let kept = |files: &CarFiles, sim: &CarSim| {
            let status = files.status(CarType::Sedan);
            assert!(status.error && status.text.starts_with("cars/sedan.json"));
            assert!(!status.text.contains('\n'));
            assert_eq!(files.params(CarType::Sedan).engine.drive_force_n, 9000.0);
            assert_eq!(sim.params().engine.drive_force_n, 9000.0);
            assert_eq!(files.status(CarType::Crossover), &other);
        };
        for bad in [
            "{ not json".to_string(),
            edited("\"mass_kg\": 1500.0", "\"mass_kg\": -5.0"),
        ] {
            std::fs::write(&path, bad).expect("write");
            files.reload(CarType::Sedan, &mut sim);
            kept(&files, &sim);
        }
        std::fs::remove_file(&path).expect("remove");
        files.reload(CarType::Sedan, &mut sim);
        kept(&files, &sim);
        std::fs::write(&path, text()).expect("write");
        files.reload(CarType::Sedan, &mut sim);
        assert!(!files.status(CarType::Sedan).error);
        assert_eq!(*sim.params(), CarParams::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wheel_model_comes_from_the_file_unless_it_is_forced() {
        assert_eq!(CarParams::default().wheel_model, WheelModel::Own);
        for model in WheelModel::ALL {
            assert_eq!(WheelModel::from_name(model.name()), Some(model));
            let named = format!("\"wheel_model\": \"{}\"", model.name());
            let read = CarParams::from_json(&edited("\"wheel_model\": \"own\"", &named));
            assert_eq!(read.expect("loads").wheel_model, model);
        }
        let dir = temp_assets("wheel-model");
        let path = dir.join(CarType::Sedan.data_file());
        for (file, forced, expected) in [
            ("own", None, WheelModel::Own),
            ("own", Some(WheelModel::Library), WheelModel::Library),
            ("library", Some(WheelModel::Own), WheelModel::Own),
        ] {
            let text = |file: &str| {
                let named = format!("\"wheel_model\": \"{file}\"");
                edited("\"wheel_model\": \"own\"", &named)
            };
            std::fs::write(&path, text(file)).expect("write");
            let mut sim = CarSim::new();
            let mut files = CarFiles::start_with_model(Some(dir.clone()), &mut sim, forced);
            assert_eq!(sim.params().wheel_model, expected);
            assert_eq!(files.params(CarType::Sedan).wheel_model, expected);
            // A reload changes the running car, but not a forced model.
            std::fs::write(&path, text("library")).expect("write");
            files.reload(CarType::Sedan, &mut sim);
            assert!(!files.status(CarType::Sedan).error);
            let expected = forced.unwrap_or(WheelModel::Library);
            assert_eq!(sim.params().wheel_model, expected);
        }
        let _ = std::fs::remove_dir_all(&dir);
        // Without any file too.
        let mut sim = CarSim::new();
        let files = CarFiles::start_with_model(None, &mut sim, Some(WheelModel::Own));
        assert_eq!(sim.params().wheel_model, WheelModel::Own);
        assert_eq!(
            files.params(CarType::Crossover).wheel_model,
            WheelModel::Own
        );
    }

    #[test]
    fn a_change_to_the_file_of_a_type_that_is_not_driven_applies() {
        let dir = temp_assets("other-type");
        let mut sim = CarSim::new();
        let mut files = CarFiles::start(Some(dir.clone()), &mut sim);
        let pose = sim.layout().cars[0].pose;
        let mut beside = pose;
        beside.position.z += 4.0;
        let path = dir.join(CarType::Crossover.data_file());
        let text = std::fs::read_to_string(&path).expect("read");
        let heavier = |kg: &str| text.replacen("\"mass_kg\": 1600.0", kg, 1);
        // Before there is a car of the type or assets for one.
        std::fs::write(&path, heavier("\"mass_kg\": 1700.0")).expect("write");
        files.reload(CarType::Crossover, &mut sim);
        assert_eq!(files.params(CarType::Crossover).mass.mass_kg, 1700.0);
        sim.set_kit(CarType::Crossover, None, files.params(CarType::Crossover));
        assert_eq!(sim.add_car(CarType::Crossover, beside), Ok(1));
        std::fs::write(&path, heavier("\"mass_kg\": 1800.0")).expect("write");
        files.reload(CarType::Crossover, &mut sim);
        let mass =
            |sim: &CarSim, index: usize| sim.cars().nth(index).expect("car").params().mass.mass_kg;
        assert_eq!(sim.driven_index(), 0);
        assert_eq!((mass(&sim, 0), mass(&sim, 1)), (1500.0, 1800.0));
        // A car added later gets them too.
        beside.position.z += 4.0;
        assert_eq!(sim.add_car(CarType::Crossover, beside), Ok(2));
        assert_eq!(mass(&sim, 2), 1800.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn drive(sim: &mut CarSim, input: CarInput, ticks: u32) {
        for _ in 0..ticks {
            sim.step(input);
        }
    }

    const THROTTLE: CarInput = CarInput {
        throttle: true,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };

    #[test]
    fn changed_values_change_the_running_car() {
        let speed = |sim: &CarSim| sim.car_velocity().0.length();
        let (mut plain, mut changed) = (CarSim::new(), CarSim::new());
        for sim in [&mut plain, &mut changed] {
            drive(sim, CarInput::default(), 120);
        }
        let mut params = CarParams::default();
        params.engine.drive_force_n = 12_000.0;
        changed.set_params(params);
        for sim in [&mut plain, &mut changed] {
            drive(sim, THROTTLE, 120);
        }
        assert!(speed(&changed) > speed(&plain) * 1.5);

        // A heavier car accelerates less.
        let mut params = CarParams::default();
        params.mass.mass_kg = 3000.0;
        params.mass.inertia_roll_kgm2 = 1300.0;
        let mut heavy = CarSim::new();
        drive(&mut heavy, CarInput::default(), 120);
        heavy.set_params(params);
        drive(&mut heavy, THROTTLE, 120);
        assert!(speed(&heavy) < speed(&plain) * 0.7);

        // The suspension change moves the mountings, so the car keeps its height.
        let mut params = CarParams::default();
        params.suspension.stiffness_per_s2 = 30.0;
        let mut stiff = CarSim::new();
        drive(&mut stiff, CarInput::default(), 120);
        stiff.set_params(params);
        drive(&mut stiff, CarInput::default(), 600);
        let height = stiff.car_pose().position.y;
        assert!((height - CAR_REST_HEIGHT).abs() < 0.03, "{height}");
    }

    #[test]
    fn a_reload_keeps_the_damage() {
        let mut sim = CarSim::new();
        drive(&mut sim, THROTTLE, 420);
        let (version, points) = (sim.damage_version(), sim.body().points.clone());
        let power = sim.engine_power();
        assert!(version > 0 && power < 1.0);
        let mut params = CarParams::default();
        params.mass.mass_kg = 1600.0;
        params.damage_zones.crumple.max_depth_m = 0.3;
        params.driving_damage.lowest_engine_power = 1.0;
        sim.set_params(params);
        assert_eq!(sim.damage_version(), version);
        assert_eq!(sim.body().points, points);
        assert_eq!(sim.engine_power(), power);
        sim.reset();
        assert_eq!(*sim.params(), params);
        assert_eq!(sim.damage_version(), 0);
    }

    /// The ends of the ranges must not break the simulation.
    #[test]
    fn extreme_values_stay_finite() {
        let mut low = CarParams {
            wheel_model: WheelModel::Library,
            mass: MassParams {
                mass_kg: 200.0,
                centre_of_mass_height_m: 1.2,
                inertia_roll_kgm2: 40.0,
                inertia_yaw_kgm2: 40.0,
                inertia_pitch_kgm2: 40.0,
            },
            ..CarParams::default()
        };
        low.engine.drive_force_n = 100_000.0;
        low.engine.top_speed_mps = 120.0;
        low.suspension.stiffness_per_s2 = 100.0;
        low.suspension.damping_compression_per_s = 8.0;
        low.suspension.damping_relaxation_per_s = 8.0;
        low.suspension.max_force_n = 1_000_000.0;
        low.suspension.bump_stop_length_m = 0.3;
        low.suspension.bump_stop_give_m = 0.0;
        low.suspension.bump_stop_deceleration_mps2 = 0.0;
        low.suspension.bump_stop_max_force_n = 10_000_000.0;
        low.tyres.front_grip = 5.0;
        low.tyres.rear_grip = 5.0;
        low.tyres.roll_influence = 1.0;
        for zone in [
            &mut low.damage_zones.crumple,
            &mut low.damage_zones.panel,
            &mut low.damage_zones.core,
        ] {
            zone.threshold_ns_per_step = 100.0;
            zone.softness = 1.0;
            zone.radius_m = 3.0;
            zone.max_depth_m = 1.2;
        }
        for part in [
            &mut low.parts.bumpers,
            &mut low.parts.hood,
            &mut low.parts.doors,
            &mut low.parts.rear_doors,
            &mut low.parts.trunk,
        ] {
            part.mass_kg = 200.0;
        }
        low.air = AirParams {
            density_kgpm3: 10.0,
            drag_area_front_m2: 50.0,
            drag_area_top_m2: 50.0,
            drag_area_side_m2: 50.0,
            flight_turn_nms2pm2: 8.0,
            flight_damping_nmspm: 8.0,
        };
        let mut high = low;
        high.mass = MassParams {
            mass_kg: 10_000.0,
            centre_of_mass_height_m: 0.2,
            inertia_roll_kgm2: 2000.0,
            inertia_yaw_kgm2: 100_000.0,
            inertia_pitch_kgm2: 2000.0,
        };
        high.suspension.stiffness_per_s2 = 7.1;
        high.suspension.damping_compression_per_s = 0.0;
        high.suspension.damping_relaxation_per_s = 0.0;
        high.suspension.max_force_n = 1000.0;
        high.suspension.bump_stop_length_m = 0.0;
        high.suspension.bump_stop_give_m = 0.1;
        high.suspension.bump_stop_deceleration_mps2 = 1000.0;
        high.suspension.bump_stop_max_force_n = 1000.0;
        // The own tyres at both ends of their ranges, on the car that suits them least.
        let mut sharp = low;
        sharp.wheel_model = WheelModel::Own;
        sharp.own_tyres = OwnTyreParams {
            front_grip: 5.0,
            rear_grip: 5.0,
            front_peak_slip: 0.02,
            rear_peak_slip: 0.02,
            steepness: 10.0,
            slide_share: 0.98,
            relaxation_length_m: 0.05,
        };
        sharp.own_wheels = OwnWheelParams {
            inertia_kgm2: 0.1,
            handbrake_impulse_ns_per_step: 2000.0,
            pedal_build_up_s: 0.0,
            pedal_release_s: 0.0,
            differential_impulse_ns_per_step: 2000.0,
        };
        let mut soft = high;
        soft.wheel_model = WheelModel::Own;
        soft.own_tyres = OwnTyreParams {
            front_grip: 0.0,
            rear_grip: 0.1,
            front_peak_slip: 1.0,
            rear_peak_slip: 1.0,
            steepness: 1.0,
            slide_share: 0.3,
            relaxation_length_m: 2.0,
        };
        soft.own_wheels = OwnWheelParams {
            inertia_kgm2: 20.0,
            handbrake_impulse_ns_per_step: 0.0,
            pedal_build_up_s: 1.0,
            pedal_release_s: 1.0,
            differential_impulse_ns_per_step: 0.0,
        };
        for params in [low, high, sharp, soft] {
            params.validate().expect("in range");
            let mut sim = CarSim::new();
            sim.set_params(params);
            sim.reset();
            for tick in 0..2000 {
                sim.step(scripted_input(tick % 1000));
                let pose = sim.car_pose();
                assert!(
                    pose.position.is_finite() && pose.rotation.is_finite(),
                    "{tick}"
                );
                assert!(sim.body().points.iter().all(|p| p.is_finite()), "{tick}");
            }
        }
    }
}
