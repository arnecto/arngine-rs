//! The sample `examples/goal` once more, in Rust: the same rules as `scripts/main.luau`, and
//! somebody who plays it well enough to win.

use std::f32::consts::{PI, TAU};

use engine::{
    Emission, Emitter, Error, Event, Game, ObjectId, PlayerId, Setup, Tick, TimerId, Vec3,
};
use glam::EulerRot;

const TIME: f32 = 60.0;
const SPEED: f64 = 8.0;
const TURN: f64 = 130.0;

/// The keys, in the order of `Goal::wanted`.
pub(super) const KEYS: [&str; 4] = ["forward", "back", "left", "right"];

#[derive(Default)]
pub(super) struct Goal {
    me: Option<ObjectId>,
    goal: Option<ObjectId>,
    clock: Option<TimerId>,
    pub(super) left: u32,
    /// Whether it was won, once it is over.
    pub(super) over: Option<bool>,
    pub(super) seconds: f32,
    /// What a good player holds in the next step.
    pub(super) wanted: [bool; 4],
}

impl Goal {
    fn ids(&self) -> (ObjectId, ObjectId) {
        let found = self.me.zip(self.goal);
        found.expect("the level has both")
    }

    fn drive(&self, cx: &mut Tick, gas: f32, turn: f32) {
        let (me, _) = self.ids();
        let pose = cx.pose(me).expect("it is never removed");
        let velocity = cx.velocity(me).expect("it moves");
        // As a script has it: yaw, pitch and roll in degrees, numbers of 64 bits and vectors
        // of 32.
        let (yaw, _, _) = pose.rotation.to_euler(EulerRot::YZX);
        let yaw = f64::from(yaw.to_degrees()).to_radians();
        let (sin, cos) = (libm::sin(yaw), libm::cos(yaw));
        let ahead = Vec3::new(cos as f32, 0.0, -sin as f32);
        let left = Vec3::new(-sin as f32, 0.0, -cos as f32);

        let missing = ahead * ((f64::from(gas) * SPEED) as f32) - velocity.linear;
        cx.apply_impulse(me, Vec3::new(missing.x, 0.0, missing.z) * 15.0);
        let spin = f64::from(velocity.angular.y);
        let push = left * (((f64::from(turn) * TURN.to_radians() - spin) * 14.0) as f32);
        cx.apply_impulse_at(me, push, pose.position + ahead / 2.0);
        cx.apply_impulse_at(me, -push, pose.position - ahead / 2.0);
    }

    /// Goes behind the first crate, as seen from the goal, and pushes.
    fn think(&mut self, cx: &Tick) {
        let (me, goal) = self.ids();
        let flat = |id| {
            let position = cx.pose(id).expect("it is there").position;
            Vec3::new(position.x, 0.0, position.z)
        };
        self.wanted = [false; 4];
        let target = cx.objects().find(|&id| id != me && cx.is_movable(id));
        let Some(target) = target else { return };
        let (own, target) = (flat(me), flat(target));
        let line = (flat(goal) - target).normalize();
        let from = own - target;
        let along = from.dot(line);
        let aside = from - line * along;
        let pushes = along < -0.9 && aside.length() < 0.3;
        let aim = if pushes {
            target
        } else if along < -1.8 {
            target - line * 3.0
        } else {
            // Around it.
            target - line * 3.0 + aside.normalize_or(Vec3::new(line.z, 0.0, -line.x)) * 2.5
        };
        let forward = cx.pose(me).expect("it is there").rotation * Vec3::X;
        let angle = |v: Vec3| (-v.z).atan2(v.x);
        let error = (angle(aim - own) - angle(forward) + PI).rem_euclid(TAU) - PI;
        // It turns first, so that it hits the crate straight.
        let straight = if along > -1.3 { 0.5 } else { 0.1 };
        self.wanted = [error.abs() < straight, false, error > 0.04, error < -0.04];
    }
}

impl Game for Goal {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("goal")
    }

    fn start(&mut self, cx: &mut Tick) {
        let me = cx.object("model 1");
        let zone = cx.zone("goal");
        *self = Self {
            me,
            goal: zone,
            ..Self::default()
        };
        let (own, goal) = self.ids();
        let crates = cx.objects().filter(|&id| id != own && cx.is_movable(id));
        self.left = crates.count() as u32;
        self.clock = Some(cx.start_timer(TIME));
        cx.follow(own);
        let mut place = cx.pose(goal).expect("it is there").position;
        place.y = 0.2;
        cx.start_emitter("light", Emitter::at(place, 60.0))
            .expect("the project has it");
        self.think(cx);
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        let (me, goal) = self.ids();
        match event {
            Event::ZoneEntered { zone, object }
                if zone == goal && object != me && self.over.is_none() =>
            {
                let place = cx.pose(object).expect("it is there").position;
                cx.emit("light", Emission::at(place)).expect("as above");
                cx.remove(object);
                self.left -= 1;
                if self.left == 0 {
                    self.over = Some(true);
                    self.seconds = cx.time();
                    cx.stop_timer(self.clock.expect("it was started"));
                }
            }
            Event::TimerDone(_) => self.over = Some(false),
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "restart") {
            cx.restart_level();
        }
        let axis = |cx: &Tick, a, b| match self.over {
            None => cx.axis(PlayerId::FIRST, a, b),
            Some(_) => 0.0,
        };
        let (gas, turn) = (axis(cx, "back", "forward"), axis(cx, "right", "left"));
        self.drive(cx, gas, turn);
        self.think(cx);
    }
}
