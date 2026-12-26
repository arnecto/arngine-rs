//! How the finished picture is changed before the UI goes over it (`Tick::set_screen_effect`),
//! as plain data. It only looks: no simulation reads it and no state hash has it. The pass that
//! draws it is `render::post`.

use std::ops::RangeInclusive;

/// One way to change the finished picture. Each has a strength, and 0 is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEffect {
    /// The picture bulges as through a wide lens, 0 to 1. The middle of the picture stays where
    /// it is and looks nearer; for as much to be seen as before take a larger field of view.
    WideLens,
    /// Dark corners, 0 to 1.
    Vignette,
    /// The noise of a small sensor, 0 to 1, stronger in the dark.
    Grain,
    /// Coloured edges away from the middle, as of a cheap lens, 0 to 1.
    Fringe,
    /// -1, half as bright, to 1, twice as bright.
    Exposure,
    /// -1, flat, to 1, hard.
    Contrast,
    /// Less colour, 0 to 1, which is black and white.
    Desaturate,
    /// The picture smears while the camera turns, 0 to 1. What moves by itself does not smear.
    Smear,
}

const COUNT: usize = 8;

impl ScreenEffect {
    /// In the order of the numbers of `ScreenLook`.
    pub(crate) const ALL: [Self; COUNT] = [
        Self::WideLens,
        Self::Vignette,
        Self::Grain,
        Self::Fringe,
        Self::Exposure,
        Self::Contrast,
        Self::Desaturate,
        Self::Smear,
    ];

    /// What a script calls it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::WideLens => "wide_lens",
            Self::Vignette => "vignette",
            Self::Grain => "grain",
            Self::Fringe => "fringe",
            Self::Exposure => "exposure",
            Self::Contrast => "contrast",
            Self::Desaturate => "desaturate",
            Self::Smear => "smear",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.name() == name)
    }

    fn range(self) -> RangeInclusive<f32> {
        match self {
            Self::Exposure | Self::Contrast => -1.0..=1.0,
            _ => 0.0..=1.0,
        }
    }
}

/// The strengths of all effects; all off at first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenLook([f32; COUNT]);

impl ScreenLook {
    /// An error for a strength that the effect does not have; nothing changes then.
    pub(crate) fn set(&mut self, effect: ScreenEffect, strength: f32) -> Result<(), String> {
        let range = effect.range();
        if !range.contains(&strength) {
            let (name, low, high) = (effect.name(), range.start(), range.end());
            return Err(format!(
                "the strength of \"{name}\" must be from {low} to {high}"
            ));
        }
        self.0[effect as usize] = strength;
        Ok(())
    }

    pub(crate) fn strength(&self, effect: ScreenEffect) -> f32 {
        self.0[effect as usize]
    }

    /// Whether every effect is off, so that the picture stays as it is.
    pub(crate) fn is_plain(&self) -> bool {
        self.0.iter().all(|strength| *strength == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_has_a_name_a_place_and_limits() {
        let mut look = ScreenLook::default();
        for (index, effect) in ScreenEffect::ALL.into_iter().enumerate() {
            assert_eq!(effect as usize, index);
            assert_eq!(ScreenEffect::named(effect.name()), Some(effect));
            assert!(look.is_plain());
            look.set(effect, 1.0).expect("a strength");
            assert_eq!(look.strength(effect), 1.0);
            assert!(!look.is_plain());
            for bad in [1.01, -1.01, f32::NAN, f32::INFINITY] {
                let why = look.set(effect, bad).expect_err("too much");
                assert!(why.contains(effect.name()), "{why}");
            }
            assert_eq!(look.strength(effect), 1.0);
            look.set(effect, 0.0).expect("off");
        }
        assert!(look.set(ScreenEffect::Exposure, -0.5).is_ok());
        assert!(look.set(ScreenEffect::Grain, -0.5).is_err());
        assert_eq!(ScreenEffect::named("bloom"), None);
    }
}
