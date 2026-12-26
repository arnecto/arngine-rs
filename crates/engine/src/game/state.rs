//! What a running game has besides its own data and the module's simulation: the input of
//! the step, timers, who is in which zone, the camera and the sound.

use std::collections::BTreeMap;
use std::path::PathBuf;

use glam::Vec3;

use super::Error;
use super::actions::{Actions, Held, PlayerId, Players};
use super::camera::Camera;
use super::event::{Event, TimerId};
use super::save::Save;
use crate::assets::Folders;
use crate::audio::{Audio, SOUNDS_DIR, SoundId};
use crate::level;
use crate::random::XorShift64Star;
use crate::scene::Contacts;
use crate::screen_look::ScreenLook;
use crate::time::DT;
use crate::world::ObjectId;
use crate::zone::Zones;

pub(super) struct State {
    pub(super) actions: Actions,
    pub(super) players: Players,
    /// Steps since the level began.
    pub(super) steps: u64,
    pub(super) timers: Timers,
    pub(super) presence: Presence,
    /// Which objects touched after the last step.
    pub(super) contacts: Contacts,
    /// What the camera follows; `None` leaves it to the module.
    pub(super) followed: Option<ObjectId>,
    /// Where the game has put the camera, which then follows nothing.
    pub(super) camera: Option<Camera>,
    /// The game wants the mouse for itself, while it is played and not paused.
    pub(super) captures_mouse: bool,
    pub(super) crosshair: bool,
    /// The screen effects. They are no part of the simulation.
    pub(super) look: ScreenLook,
    pub(super) audio: Audio,
    /// The sounds that have been read, by their file, over all levels.
    pub(super) sound_files: BTreeMap<String, SoundId>,
    /// What `Tick::random` draws from; the same after every start of a level.
    pub(super) random: XorShift64Star,
    pub(super) levels: Option<PathBuf>,
    pub(super) sounds: Option<PathBuf>,
    pub(super) paused: bool,
    /// The game has asked for the program to end.
    pub(super) quit: bool,
    /// What the game has asked for the level, done after its step.
    pub(super) request: Option<Request>,
    pub(super) save: Save,
}

/// Seed of `Tick::random` at the start of every level.
const RANDOM_SEED: u64 = 0x6a09_e667_f3bc_c909;

pub(super) enum Request {
    Restart,
    Level(PathBuf),
}

impl State {
    /// Of a game that has not begun, whose levels, sounds and models are in `folders`.
    pub(super) fn new(actions: Actions, folders: &Folders, audio: Audio, save: Save) -> Self {
        Self {
            actions,
            players: Players::default(),
            steps: 0,
            timers: Timers::default(),
            presence: Presence::default(),
            contacts: Contacts::default(),
            followed: None,
            camera: None,
            captures_mouse: false,
            crosshair: false,
            look: ScreenLook::default(),
            audio,
            sound_files: BTreeMap::new(),
            random: XorShift64Star::new(RANDOM_SEED),
            levels: folders.scenes.clone(),
            sounds: folders.content_assets().map(|dir| dir.join(SOUNDS_DIR)),
            paused: false,
            quit: false,
            request: None,
            save,
        }
    }

    /// Everything that belongs to one try is as at the beginning.
    pub(super) fn begin(&mut self) {
        self.players = Players::default();
        self.steps = 0;
        self.random = XorShift64Star::new(RANDOM_SEED);
        self.timers.running.clear();
        self.presence.inside.clear();
        self.contacts.clear();
        self.followed = None;
        self.camera = None;
        self.captures_mouse = false;
        self.crosshair = false;
        self.look = ScreenLook::default();
        self.paused = false;
        self.request = None;
        self.audio.stop_one_shots();
    }

    /// Pausing writes what has not been written of the save.
    pub(super) fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.save.write_or_report();
        }
    }

    /// The file of the level called `name`.
    pub(super) fn level_path(&self, name: &str) -> Result<PathBuf, Error> {
        let failed = |why: &str| level_error(name, why);
        let folder = self.levels.as_ref();
        let folder = folder.ok_or_else(|| failed("there is no folder of levels"))?;
        let plain = level::plain_name(name).map_err(|error| failed(&error.to_string()))?;
        Ok(level::path_in(folder, plain))
    }

    pub(super) fn held(&self, player: PlayerId) -> Held {
        self.players
            .get(player.index())
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn time(&self) -> f32 {
        self.steps as f32 * DT
    }
}

pub(super) fn level_error(name: &str, why: &str) -> Error {
    Error::new(format!("level \"{}\": {why}", level::quoted(name)))
}

/// The timers that run, by the step after which each is done.
#[derive(Default)]
pub(super) struct Timers {
    /// In the order in which they were started.
    running: Vec<(TimerId, u64)>,
    started: u32,
}

impl Timers {
    /// Of `seconds` from the step number `now` on, but at least one step.
    pub(super) fn start(&mut self, now: u64, seconds: f32) -> TimerId {
        let id = TimerId(self.started);
        self.started += 1;
        // A cast takes what is no number for 0.
        let steps = (seconds / DT).round() as u64;
        self.running.push((id, now.saturating_add(steps.max(1))));
        id
    }

    pub(super) fn stop(&mut self, id: TimerId) {
        self.running.retain(|&(of, _)| of != id);
    }

    /// In seconds; 0 for a timer that does not run.
    pub(super) fn left(&self, now: u64, id: TimerId) -> f32 {
        let found = self.running.iter().find(|&&(of, _)| of == id);
        found.map_or(0.0, |&(_, end)| end.saturating_sub(now) as f32 * DT)
    }

    /// Takes out those that are done after the step number `now`.
    pub(super) fn finish(&mut self, now: u64, events: &mut Vec<Event>) {
        self.running.retain(|&(id, end)| {
            let done = end <= now;
            if done {
                events.push(Event::TimerDone(id));
            }
            !done
        });
    }
}

/// Which object is in which zone.
#[derive(Default)]
pub(super) struct Presence {
    /// Zone and object.
    inside: Vec<(ObjectId, ObjectId)>,
}

impl Presence {
    pub(super) fn is_inside(&self, zone: ObjectId, object: ObjectId) -> bool {
        self.inside.contains(&(zone, object))
    }

    /// Looks where the `movers` are after a step. First come those pairs of which a part is
    /// gone, then zone by zone and in it object by object what has changed.
    pub(super) fn update(
        &mut self,
        zones: &Zones,
        movers: &[(ObjectId, Vec3)],
        events: &mut Vec<Event>,
    ) {
        self.inside.retain(|&(zone, object)| {
            let there = zones.get(zone).is_some() && movers.iter().any(|&(of, _)| of == object);
            if !there {
                events.push(Event::ZoneLeft { zone, object });
            }
            there
        });
        for (id, zone) in zones.iter() {
            for &(object, position) in movers {
                let pair = (id, object);
                let before = self.inside.iter().position(|&inside| inside == pair);
                match (before, zone.contains(position)) {
                    (None, true) => {
                        self.inside.push(pair);
                        events.push(Event::ZoneEntered { zone: id, object });
                    }
                    (Some(index), false) => {
                        self.inside.remove(index);
                        events.push(Event::ZoneLeft { zone: id, object });
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;
    use crate::base::Pose;
    use crate::world::ObjectIds;
    use crate::zone::{Zone, ZoneShape};

    #[test]
    fn a_timer_is_done_once_after_its_time() {
        let mut timers = Timers::default();
        let long = timers.start(10, 0.5);
        let short = timers.start(10, 2.0 * DT);
        // Never in the past, whatever is asked.
        let least = [0.0, -3.0, f32::NAN].map(|seconds| timers.start(10, seconds));
        assert_eq!(timers.left(10, long), 0.5);
        let mut events = Vec::new();
        timers.finish(10, &mut events);
        assert!(events.is_empty());
        timers.finish(11, &mut events);
        assert_eq!(events, least.map(Event::TimerDone));
        timers.finish(12, &mut events);
        assert_eq!(events[3..], [Event::TimerDone(short)]);
        assert_eq!((timers.left(12, short), timers.left(39, long)), (0.0, DT));
        timers.stop(long);
        timers.finish(100, &mut events);
        assert_eq!(events.len(), 4);
        assert!(timers.start(0, f32::INFINITY) > long);
    }

    fn zone(name: &str, x: f32) -> Zone {
        Zone {
            name: name.to_string(),
            pose: Pose {
                position: Vec3::X * x,
                rotation: Quat::IDENTITY,
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::ONE,
            },
        }
    }

    #[test]
    fn coming_and_going_is_told_once_and_in_order() {
        let mut ids = ObjectIds::default();
        let mut zones = Zones::with_ids(&[zone("a", 0.0), zone("b", 1.5)], &mut ids);
        let [a, b] = ["a", "b"].map(|name| zones.id_of(name).expect("it is there"));
        let [first, second] = [(); 2].map(|()| ids.issue());
        let mut presence = Presence::default();
        let mut told = |movers: &[(ObjectId, f32)], zones: &Zones| {
            let at: Vec<_> = movers.iter().map(|&(id, x)| (id, Vec3::X * x)).collect();
            let mut events = Vec::new();
            presence.update(zones, &at, &mut events);
            events
        };
        let entered = |zone, object| Event::ZoneEntered { zone, object };
        let left = |zone, object| Event::ZoneLeft { zone, object };
        // Both zones hold x = 1.
        assert_eq!(
            told(&[(first, 1.0), (second, 0.0)], &zones),
            [entered(a, first), entered(a, second), entered(b, first)]
        );
        assert_eq!(told(&[(first, 1.0), (second, 0.4)], &zones), []);
        assert_eq!(
            told(&[(first, 2.0), (second, 9.0)], &zones),
            [left(a, first), left(a, second)]
        );
        assert_eq!(
            told(&[(second, 0.0)], &zones),
            [left(b, first), entered(a, second)]
        );
        // The zone is taken out of the level.
        assert!(zones.remove(a));
        assert_eq!(told(&[(second, 0.0)], &zones), [left(a, second)]);
        // A position that is no number is nowhere.
        assert_eq!(told(&[(second, f32::NAN)], &zones), []);
    }
}
