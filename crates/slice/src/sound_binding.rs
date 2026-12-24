//! TEMPORARY test binding of sounds to the car scene, so that the engine's audio can be
//! heard. It stands in for the game layer (later scripts), which will decide which sound
//! plays when; it is not engine code and is meant to be replaced, not extended.
//!
//! Impacts play a knock or a crash scaled by their speed, windows crack and shatter, lamps
//! break, parts clank, an engine loop follows speed and throttle through made-up gears,
//! and tyre and scrape loops follow how fast a tyre or the body slides. Edit mode pauses
//! the loops, a restart (R, Enter, loading a scene) cuts the one-shots, M mutes.
//!
//! With several cars the three loops follow the driven car (`CarsView::drive_status`, which
//! changes with Tab), while the one-shots play for every car, where it is. A hit between two
//! cars gives one impact event for each of them at about the same place; it plays once.

use std::path::Path;

use cars::breakage::{PaneKind, PaneState};
use cars::car::{CarsView, SimEvent};
use cars::hooks::{CarHooks, FrameInfo, KeyCode};
use cars::parts::PartState;
use engine::module::audio::{self, Audio, LoopId, PlayParams, SoundId};
use engine::module::log;

/// Top speed (m/s) of each made-up gear; the engine loop's pitch climbs through each.
const GEARS: [f32; 5] = [9.0, 17.0, 26.0, 36.0, 48.0];
/// Revs (0 idle, 1 the top of a gear) right after a gear change.
const REVS_AFTER_SHIFT: f32 = 0.4;
/// Revs with the pedal down and the car not yet moving.
const REVS_PEDAL: f32 = 0.3;
/// Playback rate of the engine loop at idle (revs 0). The loop is an idle recording, so it
/// plays at its own speed there.
const ENGINE_PITCH_IDLE: f32 = 1.0;
/// Playback rate of the engine loop at the top of a gear (revs 1). Much higher than this
/// one idle recording starts to sound sped up rather than revved.
const ENGINE_PITCH_TOP: f32 = 2.2;
/// Loudest volume of the tyre and scrape loops (full slide). The recordings are quieter
/// than the old synthesized loops, so these are higher than before (0.7 and 1.0).
const TYRE_GAIN: f32 = 1.0;
const SCRAPE_GAIN: f32 = 1.3;

struct Sounds {
    impact_light: SoundId,
    impact_heavy: SoundId,
    glass_crack: SoundId,
    glass_shatter: SoundId,
    part_clank: SoundId,
}

pub struct SoundBinding {
    audio: Audio,
    sounds: Sounds,
    engine: LoopId,
    tyre: LoopId,
    scrape: LoopId,
    /// `CarsView::restarts` as last seen.
    restarts: u64,
    editing: bool,
    /// Smoothed revs (0 to 1) and pedal (0 to 1).
    revs: f32,
    pedal: f32,
}

impl SoundBinding {
    /// Opens the audio output and loads the sounds from `sounds` in `assets`. Without a device
    /// or an assets directory everything stays silent (each logged once).
    pub fn new(assets: Option<&Path>) -> Self {
        let dir = assets.map(|dir| dir.join(audio::SOUNDS_DIR));
        // Without assets the window already reports it; no device is needed then.
        let mut audio = if dir.is_some() {
            Audio::new()
        } else {
            Audio::silent()
        };
        let dir = dir.unwrap_or_default();
        let mut load = |name: &str| audio.load(&dir.join(name));
        let sounds = Sounds {
            impact_light: load("impact_light.wav"),
            impact_heavy: load("impact_heavy.wav"),
            glass_crack: load("glass_crack.wav"),
            glass_shatter: load("glass_shatter.wav"),
            part_clank: load("part_clank.wav"),
        };
        let engine_sound = load("engine_loop.wav");
        let tyre_sound = load("tyre_loop.wav");
        let scrape_sound = load("scrape_loop.wav");
        audio.set_min_repeat(sounds.glass_crack, 0.05);
        let engine = audio.start_loop(engine_sound, engine_params(0.0, 0.0));
        let tyre = audio.start_loop(tyre_sound, PlayParams::new(0.0, 1.0));
        let scrape = audio.start_loop(scrape_sound, PlayParams::new(0.0, 1.0));
        Self {
            audio,
            sounds,
            engine,
            tyre,
            scrape,
            restarts: 0,
            editing: false,
            revs: 0.0,
            pedal: 0.0,
        }
    }

    /// After a restart of the scene the one-shots of the old one stop.
    fn follow_restart(&mut self, sim: CarsView) {
        if sim.restarts() != self.restarts {
            self.restarts = sim.restarts();
            self.audio.stop_one_shots();
            self.revs = 0.0;
            self.pedal = 0.0;
        }
    }

    fn play_event(&mut self, event: &SimEvent) {
        let s = &self.sounds;
        let (sound, params) = match *event {
            SimEvent::Impact {
                position,
                speed,
                ground,
                ..
            } => {
                let (heavy, volume, pitch) = impact_sound(speed);
                let volume = if ground { volume * 0.8 } else { volume };
                let sound = if heavy {
                    s.impact_heavy
                } else {
                    s.impact_light
                };
                (sound, PlayParams::new(volume, pitch).at(position))
            }
            SimEvent::Pane {
                kind,
                state,
                position,
                ..
            } => match (kind, state) {
                (_, PaneState::Intact) => return,
                (PaneKind::Window, PaneState::Cracked) => {
                    (s.glass_crack, PlayParams::new(1.0, 1.0).at(position))
                }
                (PaneKind::Window, PaneState::Broken) => {
                    (s.glass_shatter, PlayParams::new(1.0, 1.0).at(position))
                }
                // A lamp: a smaller, higher shatter.
                _ => (s.glass_shatter, PlayParams::new(0.45, 1.5).at(position)),
            },
            SimEvent::Part {
                state, position, ..
            } => match state {
                PartState::Attached => return,
                PartState::Loose => (s.part_clank, PlayParams::new(0.7, 1.0).at(position)),
                PartState::Off => (s.part_clank, PlayParams::new(1.0, 0.8).at(position)),
            },
        };
        self.audio.play(sound, params);
    }
}

impl CarHooks for SoundBinding {
    fn after_step(&mut self, sim: CarsView) {
        self.follow_restart(sim);
        let events = sim.step_events();
        for (index, event) in events.iter().enumerate() {
            if !is_twin(&events[..index], event) {
                self.play_event(event);
            }
        }
    }

    fn frame(&mut self, sim: CarsView, frame: &FrameInfo) {
        self.follow_restart(sim);
        self.audio.set_listener(frame.eye, frame.target - frame.eye);
        if frame.editing != self.editing {
            self.editing = frame.editing;
            for id in [self.engine, self.tyre, self.scrape] {
                if frame.editing {
                    self.audio.pause_loop(id);
                } else {
                    self.audio.resume_loop(id);
                }
            }
        }
        if frame.editing {
            return;
        }
        let status = sim.drive_status();
        let car = sim.car_pose().position;
        let pressed = status.input.throttle || status.input.reverse;
        let target = revs_for(status.forward_speed, pressed);
        self.revs += (target - self.revs) * (frame.seconds * 6.0).min(1.0);
        self.pedal += (f32::from(u8::from(pressed)) - self.pedal) * (frame.seconds * 10.0).min(1.0);
        self.audio
            .set_loop(self.engine, engine_params(self.revs, self.pedal).at(car));

        let tyre = if status.wheels_on_ground > 0 {
            ((status.tyre_slide_speed - 1.5) / 6.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let at = if tyre > 0.0 {
            status.tyre_slide_position
        } else {
            car
        };
        self.audio.set_loop(
            self.tyre,
            PlayParams::new(TYRE_GAIN * tyre, 0.9 + 0.25 * tyre).at(at),
        );

        let scrape = ((status.scrape_speed - 0.3) / 8.0).clamp(0.0, 1.0);
        let at = if scrape > 0.0 {
            status.scrape_position
        } else {
            car
        };
        self.audio.set_loop(
            self.scrape,
            PlayParams::new(SCRAPE_GAIN * scrape, 0.8 + 0.4 * scrape).at(at),
        );
    }

    fn key_pressed(&mut self, key: KeyCode) {
        if key == KeyCode::KeyM {
            let muted = !self.audio.muted();
            self.audio.set_muted(muted);
            log::info(
                "audio",
                format_args!("sound {}", if muted { "muted" } else { "on" }),
            );
        }
    }
}

/// Impacts of two cars closer than this (m) are one hit between them.
const TWIN_DISTANCE: f32 = 1.5;

/// Whether `event` is the second report of a hit already in `earlier` (the events of the
/// same step, before it): an impact of another car at about the same place. A hit between
/// two cars gives each of them an impact, but should sound once.
fn is_twin(earlier: &[SimEvent], event: &SimEvent) -> bool {
    let SimEvent::Impact { car, position, .. } = *event else {
        return false;
    };
    earlier.iter().any(|other| match *other {
        SimEvent::Impact {
            car: other_car,
            position: other_position,
            ..
        } => other_car != car && other_position.distance(position) < TWIN_DISTANCE,
        _ => false,
    })
}

/// Which impact sound, how loud and how high for a closing speed in m/s: a knock for light
/// touches, a crash from 4 m/s on, louder and lower the faster.
fn impact_sound(speed: f32) -> (bool, f32, f32) {
    let strength = ((speed - 0.5) / 12.0).clamp(0.0, 1.0);
    (speed >= 4.0, 0.2 + 0.8 * strength, 1.15 - 0.3 * strength)
}

/// The engine's revs (0 idle, 1 the top of a gear) at a speed in m/s, through the gears
/// of `GEARS`; with the pedal down at least `REVS_PEDAL`.
fn revs_for(speed: f32, pedal: bool) -> f32 {
    let speed = speed.abs();
    let mut low = 0.0;
    let mut revs = 1.0;
    for (gear, &high) in GEARS.iter().enumerate() {
        if speed < high {
            let share = (speed - low) / (high - low);
            let start = if gear == 0 { 0.0 } else { REVS_AFTER_SHIFT };
            revs = start + (1.0 - start) * share;
            break;
        }
        low = high;
    }
    if pedal { revs.max(REVS_PEDAL) } else { revs }
}

/// Volume and pitch of the engine loop for the smoothed revs and pedal.
fn engine_params(revs: f32, pedal: f32) -> PlayParams {
    PlayParams::new(
        0.3 + 0.25 * pedal + 0.15 * revs,
        ENGINE_PITCH_IDLE + (ENGINE_PITCH_TOP - ENGINE_PITCH_IDLE) * revs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revs_climb_through_each_gear_and_drop_at_a_shift() {
        assert_eq!(revs_for(0.0, false), 0.0);
        assert_eq!(revs_for(0.0, true), REVS_PEDAL);
        assert_eq!(revs_for(-4.5, false), revs_for(4.5, false));
        let mut last = 0.0;
        let mut shifts = 0;
        for step in 1..=600 {
            let revs = revs_for(step as f32 * 0.1, false);
            assert!((0.0..=1.0).contains(&revs), "{revs}");
            if revs < last {
                shifts += 1;
                assert!((revs - REVS_AFTER_SHIFT).abs() < 0.05, "{revs}");
            }
            last = revs;
        }
        assert_eq!(shifts, GEARS.len() - 1);
        assert_eq!(revs_for(100.0, false), 1.0);
    }

    #[test]
    fn engine_pitch_rises_from_the_recorded_idle_to_the_top() {
        let idle = engine_params(0.0, 0.0);
        let top = engine_params(1.0, 1.0);
        assert_eq!(idle.pitch, ENGINE_PITCH_IDLE);
        assert_eq!(top.pitch, ENGINE_PITCH_TOP);
        let mut last = 0.0;
        for step in 0..=100 {
            let pitch = engine_params(step as f32 / 100.0, 0.0).pitch;
            assert!(pitch > last && (1.0..=2.2).contains(&pitch), "{pitch}");
            last = pitch;
        }
        assert!(idle.volume < top.volume && top.volume <= 1.0);
    }

    /// An impact of `car` at the car start scaled by `scale`: 50 m from the origin at 1.
    fn impact(car: usize, scale: f32) -> SimEvent {
        SimEvent::Impact {
            car,
            other_car: None,
            position: cars::car::CAR_START * scale,
            normal: cars::car::CAR_START.normalize(),
            speed: 8.0,
            impulse: 1000.0,
            ground: false,
        }
    }

    /// How many sounds the one-shots of a step make.
    fn one_shots(events: &[SimEvent]) -> usize {
        (0..events.len())
            .filter(|&i| !is_twin(&events[..i], &events[i]))
            .count()
    }

    #[test]
    fn an_impact_of_every_car_plays_but_a_hit_between_two_cars_plays_once() {
        // Cars hitting something each, in two places: two sounds.
        assert_eq!(one_shots(&[impact(0, 1.0), impact(1, 0.5)]), 2);
        // One hit between cars reported for each of them at the same place: one sound.
        assert_eq!(one_shots(&[impact(0, 1.0), impact(1, 1.005)]), 1);
        // The same car's two impacts at a place are two hits.
        assert_eq!(one_shots(&[impact(0, 1.0), impact(0, 1.005)]), 2);
        // Glass and parts of any car always play.
        let pane = SimEvent::Pane {
            car: 1,
            kind: PaneKind::Window,
            state: PaneState::Broken,
            position: cars::car::CAR_START * 0.0,
        };
        let part = SimEvent::Part {
            car: 0,
            kind: cars::car_body::PartKind::Hood,
            state: PartState::Off,
            position: cars::car::CAR_START * 0.0,
        };
        assert_eq!(one_shots(&[impact(0, 1.0), pane, part, pane, part]), 5);
    }

    #[test]
    fn harder_impacts_are_louder_and_lower() {
        let (light, quiet, high) = impact_sound(1.0);
        let (heavy, loud, low) = impact_sound(15.0);
        assert!(!light && heavy);
        assert!(quiet < loud && loud <= 1.0 && quiet > 0.0);
        assert!(low < high);
    }
}
