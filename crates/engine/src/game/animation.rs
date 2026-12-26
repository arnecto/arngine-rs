//! What a game gives and gets about the clips that a character plays, as plain data.

/// How a clip is played (`Tick::play_animation`).
///
/// ```
/// # use engine::AnimationPlay;
/// let reload = AnimationPlay {
///     looped: false,
///     from_bone: Some("spine"),
///     ..AnimationPlay::default()
/// };
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationPlay<'a> {
    /// In how many seconds the character goes over from the pose it has; 0 for at once. In
    /// the upper layer a clip that is over fades out in the same time.
    pub fade: f32,
    /// Whether it begins again at its end. Else it plays once and `Event::AnimationDone`
    /// tells when it is over.
    pub looped: bool,
    /// How fast, from -4 to 4: 1 as it was made, below 0 backwards. A clip that plays once
    /// begins at its end if it goes backwards.
    pub speed: f32,
    /// `None`: the clip moves the whole body, in the lower layer. Else it plays in the upper
    /// layer and moves this bone and all that hang on it, whatever the lower layer does with
    /// them. The bone keeps the turn that it has in the clip, seen from the character, also
    /// if what is below it turns: who aims while walking goes on aiming at the same place.
    pub from_bone: Option<&'a str>,
    /// A second loop that is mixed into this one, for example `run` into `walk`. It needs
    /// `looped`.
    pub blend: Option<AnimationBlend<'a>>,
}

/// A second loop beside that of an `AnimationPlay`.
///
/// Both are always at the same share of their rounds, however long each is, so the steps of
/// two gaits fall together if both clips begin with the same foot. A round of the mix takes a
/// time between those of the two: with the weight the rounds a second go from the one to the
/// other. The step of a character that is mixed so goes from the one to the other, too, and
/// with it how fast it has to move that its feet do not slide. A change from the mix to one
/// of the loops alone begins that anew, so between gaits a game stays with the mix, which at
/// 0 and at 1 costs no more than one clip.
///
/// ```
/// /// For `walk`, 1.0 s at 1.2 m/s, and `run`, 0.667 s at 3.2 m/s.
/// fn natural_speed(weight: f32) -> f32 {
///     let mixed = |walk: f32, run: f32| walk + (run - walk) * weight;
///     // Metres in a round, and rounds in a second.
///     mixed(1.2 * 1.0, 3.2 * 0.667) * mixed(1.0 / 1.0, 1.0 / 0.667)
/// }
/// // To go at 2 m/s: this weight, and this as the `speed` of the clips.
/// let weight = (2.0 - 1.2) / (3.2 - 1.2);
/// let speed = 2.0 / natural_speed(weight);
/// assert!((0.9..1.1).contains(&speed));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationBlend<'a> {
    /// Its name in the file.
    pub clip: &'a str,
    /// From 0, the first loop alone, to 1, this one alone. It may change in every step.
    pub weight: f32,
}

/// How a clip is added to what a character plays (`Tick::add_animation`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationAdd<'a> {
    /// How much of it, from 0 to 1.
    pub weight: f32,
    /// In how many seconds it takes the place of what was added before, and in how many it
    /// goes after its end. A clip whose first and last frame are the same needs none.
    pub fade: f32,
    /// Whether it begins again at its end, as in `AnimationPlay`.
    pub looped: bool,
    /// From -4 to 4, as in `AnimationPlay`.
    pub speed: f32,
    /// Only this bone and all that hang on it; `None` for the whole body.
    pub from_bone: Option<&'a str>,
}

impl Default for AnimationAdd<'_> {
    /// All of it to the whole body, once, at the speed it was made for, with a fade of
    /// 0.05 s.
    fn default() -> Self {
        Self {
            weight: 1.0,
            fade: 0.05,
            looped: false,
            speed: 1.0,
            from_bone: None,
        }
    }
}

impl Default for AnimationPlay<'_> {
    /// Over and over with the whole body, at the speed it was made for, after a fade of
    /// 0.15 s.
    fn default() -> Self {
        Self {
            fade: 0.15,
            looped: true,
            speed: 1.0,
            from_bone: None,
            blend: None,
        }
    }
}

/// One of the things that a character can play at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimationLayer {
    /// That of the whole body.
    Lower,
    /// That which takes a part of the body over, from a bone on.
    Upper,
    /// That which adds to both (`Tick::add_animation`).
    Added,
}

impl AnimationLayer {
    pub const ALL: [Self; 3] = [Self::Lower, Self::Upper, Self::Added];

    /// Its name, for a script or a file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
            Self::Added => "added",
        }
    }
}

/// What a layer plays (`Tick::animation`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationState<'a> {
    /// The name of the clip; the first of two that are mixed (`AnimationBlend`). The second is
    /// at the same share of its own length.
    pub clip: &'a str,
    /// Where in the clip it is, in seconds from 0 to `length`, whatever its speed.
    pub time: f32,
    /// How long the clip is at a speed of 1, in seconds.
    pub length: f32,
}
