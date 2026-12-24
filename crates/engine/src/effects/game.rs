//! What a game asks of the effects: own effects by name, bursts and emitters. Like all of
//! the effects it only looks and has no part in a run.

use glam::Vec3;

use super::{
    BuiltinEffect, Burst, Effect, Effects, Emission, Emitter, EmitterId, MAX_PARTICLES, Particles,
    library,
};
use crate::base::Pose;
use crate::world::ObjectId;

/// The most emitters that run at once.
const MAX_EMITTERS: usize = 64;

pub(super) struct Running {
    id: EmitterId,
    /// The effect as it was when the emitter was started.
    effect: Effect,
    emitter: Emitter,
    /// The part of a particle that is due.
    due: f32,
}

impl Effects {
    /// Gives `effect` the name `name`, in place of one that had it.
    pub(crate) fn add(&mut self, name: &str, effect: Effect) -> Result<(), String> {
        if !library::is_name(name) {
            return Err(format!(
                "`{}` cannot name an effect: up to 64 of a-z, 0-9, - and _",
                name.escape_debug()
            ));
        }
        if BuiltinEffect::named(name).is_some() {
            return Err(format!(
                "`{name}` is built in; the file effects/{name}.json changes it"
            ));
        }
        check(&effect)?;
        match self.code.iter_mut().find(|(known, _)| known == name) {
            Some((_, known)) => *known = effect,
            None => self.code.push((name.to_string(), effect)),
        }
        Ok(())
    }

    /// The effect called `name`: one of the code, else one of the files, else a built-in one.
    pub(crate) fn find(&self, name: &str) -> Option<Effect> {
        let code = self.code.iter().find(|(known, _)| known == name);
        code.map(|(_, effect)| *effect)
            .or_else(|| match BuiltinEffect::named(name) {
                Some(builtin) => Some(self.library.builtins[builtin as usize].effect),
                None => {
                    let own = self.library.own.iter().find(|(known, _)| known == name);
                    own.map(|(_, definition)| definition.effect)
                }
            })
    }

    pub(crate) fn named(&self, name: &str) -> Result<Effect, String> {
        self.find(name)
            .ok_or_else(|| format!("there is no effect `{}`", name.escape_debug()))
    }

    /// One burst. Nothing while all effects are switched off.
    pub(crate) fn emit(&mut self, effect: Effect, emission: &Emission) -> Result<(), String> {
        check(&effect)?;
        check_emission(emission)?;
        if self.all {
            let count = emission.count.unwrap_or(effect.count);
            release(&mut self.particles, effect, emission, count);
        }
        Ok(())
    }

    pub(crate) fn start_emitter(
        &mut self,
        effect: Effect,
        emitter: Emitter,
    ) -> Result<EmitterId, String> {
        check(&effect)?;
        check_emission(&emitter.emission)?;
        if !(emitter.rate.is_finite() && emitter.rate >= 0.0) {
            return Err("the rate of an emitter must be a number, 0 or more".to_string());
        }
        if emitter.seconds.is_some_and(f32::is_nan) {
            return Err("the time of an emitter is no number".to_string());
        }
        if self.emitters.len() >= MAX_EMITTERS {
            return Err(format!("there can be {MAX_EMITTERS} emitters at most"));
        }
        let id = EmitterId(self.started);
        self.started = self.started.wrapping_add(1);
        self.emitters.push(Running {
            id,
            effect,
            emitter,
            due: 0.0,
        });
        Ok(id)
    }

    /// Ends an emitter; its particles live on. Nothing for one that has ended.
    pub(crate) fn stop_emitter(&mut self, id: EmitterId) {
        self.emitters.retain(|running| running.id != id);
    }

    /// The particles that are due from the emitters in a step of `dt` seconds. `pose` says
    /// where an object or a zone is.
    pub(crate) fn run_emitters(&mut self, dt: f32, pose: impl Fn(ObjectId) -> Option<Pose>) {
        let Self {
            emitters,
            particles,
            all,
            ..
        } = self;
        emitters.retain_mut(|running| {
            let emitter = &mut running.emitter;
            let mut emission = emitter.emission;
            if let Some(object) = emitter.on {
                let Some(pose) = pose(object) else {
                    return false;
                };
                emission.at = pose.position + pose.rotation * emission.at;
                emission.direction = pose.rotation * emission.direction;
            }
            let time = emitter.seconds.map_or(dt, |left| left.clamp(0.0, dt));
            running.due = (running.due + emitter.rate * time).min(MAX_PARTICLES as f32);
            // A rate that gives whole particles is not held back by rounding.
            let count = (running.due + 1.0e-3).floor();
            running.due -= count;
            if *all && count > 0.0 {
                release(particles, running.effect, &emission, count as u32);
            }
            let Some(left) = &mut emitter.seconds else {
                return true;
            };
            *left -= dt;
            *left > 1.0e-4
        });
    }
}

fn check(effect: &Effect) -> Result<(), String> {
    if effect.is_finite() {
        Ok(())
    } else {
        Err("the effect has a value that is no number".to_string())
    }
}

fn check_emission(emission: &Emission) -> Result<(), String> {
    let vectors: [Vec3; 3] = [emission.at, emission.direction, emission.velocity];
    let colour = emission.colour.iter().flatten().flatten();
    let scales = [emission.speed_scale, emission.size_scale];
    let fine =
        vectors.iter().all(|v| v.is_finite()) && colour.chain(&scales).all(|n| n.is_finite());
    if fine {
        Ok(())
    } else {
        Err("the emission has a value that is no number".to_string())
    }
}

/// `count` particles of `effect` as `emission` changes it.
fn release(particles: &mut Particles, mut effect: Effect, emission: &Emission, count: u32) {
    effect.count = count;
    effect.colour = emission.colour.unwrap_or(effect.colour);
    effect.speed = effect.speed.map(|speed| speed * emission.speed_scale);
    effect.size = effect.size.map(|size| size * emission.size_scale);
    effect.behaviour = emission.behaviour.or(effect.behaviour);
    particles.emit(
        effect,
        &Burst {
            at: emission.at,
            axis: emission.direction.normalize_or(Vec3::Y),
            carry: emission.velocity,
            strength: 1.0,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ParticleView;

    const DT: f32 = 1.0 / 60.0;

    fn alive(effects: &Effects) -> usize {
        effects.particles.alive().count()
    }

    #[test]
    fn a_name_is_looked_up_in_the_code_then_built_in_and_a_bad_one_is_an_error() {
        let mut effects = Effects::default();
        let one = Effect {
            count: 1,
            ..Effect::DUST
        };
        assert!(effects.named("mine").is_err());
        effects.add("mine", one).expect("a good name");
        effects
            .add("mine", Effect { count: 2, ..one })
            .expect("again");
        assert_eq!(effects.named("mine").expect("there").count, 2);
        assert_eq!(
            effects.named("dust").expect("built in").count,
            Effect::DUST.count
        );
        for name in ["", "Mine", "a b", "dust", "../x"] {
            assert!(effects.add(name, one).is_err(), "{name}");
        }
        let broken = Effect {
            drag: f32::NAN,
            ..one
        };
        assert!(effects.add("broken", broken).is_err());
        assert!(effects.emit(broken, &Emission::at(Vec3::Y)).is_err());
        let nowhere = Emission::at(Vec3::splat(f32::INFINITY));
        assert!(effects.emit(one, &nowhere).is_err());
        assert_eq!(alive(&effects), 0);
    }

    #[test]
    fn an_emission_changes_its_effect_and_the_switch_of_all_holds_it_back() {
        let mut effects = Effects::default();
        let emission = Emission {
            count: Some(7),
            colour: Some([[0.0, 1.0, 0.0, 1.0]; 2]),
            ..Emission::at(Vec3::Y)
        };
        // The switches of the built-in effects are about impacts only.
        effects.set(BuiltinEffect::Dust, false);
        effects.emit(Effect::DUST, &emission).expect("good");
        assert_eq!(alive(&effects), 7);
        for (_, _, colour) in effects.particles.alive() {
            assert_eq!(colour, [0.0, 1.0, 0.0, 1.0]);
        }
        effects.set_all(false);
        effects.emit(Effect::DUST, &emission).expect("good");
        assert_eq!(alive(&effects), 7);
        effects.set_all(true);
        let many = Emission {
            count: Some(u32::MAX),
            ..emission
        };
        effects.emit(Effect::DUST, &many).expect("good");
        assert_eq!(alive(&effects), MAX_PARTICLES);
    }

    #[test]
    fn a_behaviour_moves_colours_and_ends_particles() {
        fn rise(particle: &mut ParticleView) {
            particle.velocity = Vec3::Y * 2.0;
            particle.size = particle.progress();
            particle.colour = [particle.random(); 4];
            if particle.age() > 0.505 {
                particle.kill();
            }
        }
        fn broken(particle: &mut ParticleView) {
            particle.position = Vec3::NAN;
        }
        let mut effects = Effects::default();
        let effect = Effect {
            lifetime: [2.0, 2.0],
            gravity: 0.0,
            drag: 0.0,
            behaviour: Some(rise),
            ..Effect::DUST
        };
        effects.emit(effect, &Emission::at(Vec3::Y)).expect("good");
        for _ in 0..30 {
            effects.particles.step(DT, 0.0);
        }
        for (particle, _, colour) in effects.particles.alive() {
            assert!(particle.position.y > 1.5);
            assert!((particle.size - 0.25).abs() < 0.01, "{}", particle.size);
            assert!(colour[0] >= 0.0 && colour[0] < 1.0);
        }
        assert!(alive(&effects) > 0);
        effects.particles.step(DT, 0.0);
        assert_eq!(alive(&effects), 0);
        let emission = Emission {
            behaviour: Some(broken),
            ..Emission::at(Vec3::Y)
        };
        effects.emit(effect, &emission).expect("good");
        effects.particles.step(DT, 0.0);
        assert_eq!(alive(&effects), 0);
    }

    #[test]
    fn an_emitter_runs_at_its_rate_for_its_time_on_its_object_or_until_stopped() {
        let mut effects = Effects::default();
        let long = Effect {
            lifetime: [20.0, 20.0],
            gravity: 0.0,
            speed: [0.0, 0.0],
            ..Effect::DUST
        };
        // Half a second at 90 in a second.
        let emitter = Emitter {
            seconds: Some(0.5),
            ..Emitter::at(Vec3::Y, 90.0)
        };
        effects.start_emitter(long, emitter).expect("good");
        for _ in 0..90 {
            effects.run_emitters(DT, |_| None);
        }
        assert_eq!(alive(&effects), 45);
        assert!(effects.emitters.is_empty());

        effects.clear();
        let object: ObjectId = ObjectId::from_raw(7);
        let emitter = Emitter {
            on: Some(object),
            ..Emitter::at(Vec3::X, 60.0)
        };
        let first = effects.start_emitter(long, emitter).expect("good");
        let turned = Pose {
            position: Vec3::Z * 5.0,
            rotation: glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        };
        effects.run_emitters(DT, |id| (id == object).then_some(turned));
        let (particle, ..) = effects.particles.alive().next().expect("one");
        // One metre ahead along x, turned a quarter about y, is one back along z.
        let near = particle.position.distance(Vec3::new(0.0, 0.0, 4.0));
        assert!(near < 0.2, "{}", particle.position);
        effects.stop_emitter(first);
        effects.run_emitters(DT, |_| Some(turned));
        assert_eq!(alive(&effects), 1);

        // Gone with its object, and with the level; ids are not used again.
        let second = effects.start_emitter(long, emitter).expect("good");
        assert_ne!(second, first);
        effects.run_emitters(DT, |_| None);
        assert!(effects.emitters.is_empty());
        for _ in 0..MAX_EMITTERS {
            effects.start_emitter(long, emitter).expect("room");
        }
        assert!(effects.start_emitter(long, emitter).is_err());
        effects.clear();
        assert!(effects.emitters.is_empty());
        assert!(
            effects
                .start_emitter(long, Emitter::at(Vec3::Y, -1.0))
                .is_err()
        );
    }
}
