//! Sound output over `kira`: loading sounds, one-shots and loops with volume, pitch and a
//! position relative to a listener (the camera). Which sound plays when is not decided
//! here; that is game logic outside the engine.
//!
//! Never fatal: without an audio device, or when the device does not start within
//! `START_TIMEOUT`, one error line is logged and every call does nothing. A missing or broken
//! sound file logs one error line and that sound stays silent.
//!
//! Cost: the output, its listener and the one-shot voices are made once at start, and loops
//! when they are started. Per frame, changing a loop or the listener only writes commands
//! for the audio thread (no allocation, no locks, no waiting). Starting a one-shot makes a
//! small allocation inside `kira`, so one-shots are limited: at most `MAX_ONE_SHOTS` play
//! at once, and the same sound does not start again within its minimum repeat time unless
//! it is at least twice as loud.
//!
//! No `kira` type is part of this module's interface.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use glam::{Mat3, Quat, Vec3};
use kira::listener::ListenerHandle;
use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::track::{SpatialTrackBuilder, SpatialTrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Tween};

use crate::log;

/// Directory of the sound files inside `assets`.
pub const SOUNDS_DIR: &str = "sounds";
/// The most one-shots that play at the same time.
pub(crate) const MAX_ONE_SHOTS: usize = 12;
/// The most loops that exist at the same time.
pub(crate) const MAX_LOOPS: usize = 8;
/// The same one-shot does not start again within this many seconds, unless louder.
pub(crate) const DEFAULT_MIN_REPEAT: f32 = 0.08;
/// How long the start waits for the audio device.
const START_TIMEOUT: Duration = Duration::from_secs(3);
/// A positioned sound is at full volume up to this distance (m) from the listener and
/// silent from `FAR` on; the volume in decibels falls linearly in between.
const NEAR: f32 = 4.0;
const FAR: f32 = 150.0;
/// How much a positioned sound is panned between the ears (0 none, 1 full).
const SPATIAL_STRENGTH: f32 = 0.7;
/// The loudest gain accepted (about +12 dB), so that a bad value cannot blast.
const MAX_GAIN: f32 = 4.0;
/// Pitch (playback rate) limits.
const MIN_PITCH: f32 = 0.25;
const MAX_PITCH: f32 = 4.0;
/// Changes of a loop are smoothed over this time, so that they do not click.
const LOOP_SMOOTHING: Duration = Duration::from_millis(50);
/// Fade of a stopped or paused sound.
const FADE: Duration = Duration::from_millis(60);

/// How a sound plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayParams {
    /// Linear gain: 1 as recorded, 0 silent; at most `MAX_GAIN`.
    pub volume: f32,
    /// Playback rate: 1 as recorded, 2 an octave higher and twice as fast.
    pub pitch: f32,
    /// In the world; `None` plays it at the listener, unpanned and unattenuated.
    pub position: Option<Vec3>,
}

impl Default for PlayParams {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch: 1.0,
            position: None,
        }
    }
}

impl PlayParams {
    pub fn new(volume: f32, pitch: f32) -> Self {
        Self {
            volume,
            pitch,
            position: None,
        }
    }

    /// The same, played at `position` in the world.
    pub fn at(self, position: Vec3) -> Self {
        Self {
            position: Some(position),
            ..self
        }
    }
}

/// A loaded sound (or one that failed to load and stays silent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundId(u16);

impl SoundId {
    /// Its number, for the list of calls of scripts.
    pub(crate) fn raw(self) -> u16 {
        self.0
    }

    /// The sound of a number that `raw` gave.
    pub(crate) fn from_raw(number: u16) -> Self {
        Self(number)
    }
}

/// A started loop (or a silent stand-in when it could not start).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoopId(u8);

struct SoundSlot {
    /// `None` when loading failed or there is no output.
    data: Option<StaticSoundData>,
    min_repeat: f64,
    /// Start time (s) and volume of the last start.
    last: Option<(f64, f32)>,
}

/// A one-shot voice: a positioned track that plays one sound at a time.
struct Voice {
    track: SpatialTrackHandle,
    sound: Option<StaticSoundHandle>,
    started: f64,
    volume: f32,
}

impl Voice {
    fn state(&self) -> VoiceState {
        VoiceState {
            busy: self
                .sound
                .as_ref()
                .is_some_and(|s| s.state() != PlaybackState::Stopped),
            started: self.started,
            volume: self.volume,
        }
    }
}

struct LoopVoice {
    track: SpatialTrackHandle,
    sound: StaticSoundHandle,
}

/// The running output. Its parts are dropped in field order; dropping the manager tells
/// `kira`'s stream thread to end (it is not waited for).
struct Output {
    voices: Vec<Voice>,
    listener: ListenerHandle,
    manager: AudioManager<DefaultBackend>,
}

/// The engine's sound output. See the module documentation.
pub struct Audio {
    output: Option<Output>,
    sounds: Vec<SoundSlot>,
    /// Indexed by `LoopId`; `None` for a silent loop or a stopped one.
    loops: Vec<Option<LoopVoice>>,
    listener_position: Vec3,
    muted: bool,
    clock: Instant,
}

impl Default for Audio {
    fn default() -> Self {
        Self::silent()
    }
}

impl Audio {
    /// Opens the default audio device. Without one, logs one error line and returns a
    /// silent output. Waits at most `START_TIMEOUT` for the device.
    pub fn new() -> Self {
        match start_output() {
            Ok(output) => Self {
                output: Some(output),
                ..Self::silent()
            },
            Err(err) => {
                log::error(
                    "audio",
                    format_args!("no audio output ({err}); running without sound"),
                );
                Self::silent()
            }
        }
    }

    /// An output that plays nothing (no device is opened).
    pub fn silent() -> Self {
        Self {
            output: None,
            sounds: Vec::new(),
            loops: Vec::new(),
            listener_position: Vec3::ZERO,
            muted: false,
            clock: Instant::now(),
        }
    }

    /// Whether a device is open.
    pub fn is_active(&self) -> bool {
        self.output.is_some()
    }

    /// Reads a sound file (WAV, 16-bit PCM is what the shipped files use). A missing or
    /// broken file logs one error line and gives a sound that stays silent. Without an
    /// output nothing is read.
    pub fn load(&mut self, path: &Path) -> SoundId {
        let data = if self.output.is_some() {
            match decode(path) {
                Ok(data) => Some(data),
                Err(err) => {
                    log::error("audio", format_args!("{err}; that sound stays silent"));
                    None
                }
            }
        } else {
            None
        };
        let Ok(index) = u16::try_from(self.sounds.len()) else {
            return SoundId(u16::MAX);
        };
        self.sounds.push(SoundSlot {
            data,
            min_repeat: f64::from(DEFAULT_MIN_REPEAT),
            last: None,
        });
        SoundId(index)
    }

    /// Reads `path` into `sound`, in place of what it held, so that trying out many files
    /// does not pile them up. Returns whether it can be played.
    #[cfg(feature = "editor")]
    pub(crate) fn replace(&mut self, sound: SoundId, path: &Path) -> bool {
        let Some(slot) = self.sounds.get_mut(usize::from(sound.0)) else {
            return false;
        };
        slot.last = None;
        slot.data = None;
        if self.output.is_some() {
            match decode(path) {
                Ok(data) => slot.data = Some(data),
                Err(err) => log::error("audio", format_args!("{err}")),
            }
        }
        slot.data.is_some()
    }

    /// Whether a one-shot is still heard.
    #[cfg(feature = "editor")]
    pub(crate) fn one_shot_playing(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|output| output.voices.iter().any(|voice| voice.state().busy))
    }

    /// Sets how soon (s) the same one-shot may start again, unless at least twice as loud.
    pub fn set_min_repeat(&mut self, sound: SoundId, seconds: f32) {
        if let Some(slot) = self.sounds.get_mut(usize::from(sound.0)) {
            slot.min_repeat = f64::from(seconds.max(0.0));
        }
    }

    /// Starts a one-shot. Returns whether it started: not without output, for a silent
    /// sound, for a repeat within the minimum repeat time, or when all voices play louder
    /// sounds (otherwise the oldest quieter one is cut off).
    pub fn play(&mut self, sound: SoundId, params: PlayParams) -> bool {
        let now = self.clock.elapsed().as_secs_f64();
        let listener = self.listener_position;
        let (Some(output), Some(slot)) =
            (&mut self.output, self.sounds.get_mut(usize::from(sound.0)))
        else {
            return false;
        };
        let Some(data) = &slot.data else {
            return false;
        };
        let volume = gain(params.volume);
        if volume <= 0.0 || !repeat_allowed(slot.last, slot.min_repeat, now, volume) {
            return false;
        }
        let Some(index) = pick_voice(output.voices.iter().map(Voice::state), volume) else {
            return false;
        };
        let voice = &mut output.voices[index];
        if let Some(old) = &mut voice.sound {
            old.stop(fade());
        }
        let immediate = Tween {
            duration: Duration::ZERO,
            ..Tween::default()
        };
        let (position, strength) = match params.position {
            Some(position) if position.is_finite() => (position, SPATIAL_STRENGTH),
            _ => (listener, 0.0),
        };
        voice.track.set_position(position, immediate);
        voice.track.set_spatialization_strength(strength, immediate);
        let settings = StaticSoundSettings::new()
            .volume(decibels(volume))
            .playback_rate(f64::from(pitch(params.pitch)));
        match voice.track.play(data.with_settings(settings)) {
            Ok(handle) => {
                voice.sound = Some(handle);
                voice.started = now;
                voice.volume = volume;
                slot.last = Some((now, volume));
                true
            }
            Err(_) => false,
        }
    }

    /// Fades out every one-shot (a restart of the scene, say). Loops go on.
    pub fn stop_one_shots(&mut self) {
        if let Some(output) = &mut self.output {
            for voice in &mut output.voices {
                if let Some(sound) = &mut voice.sound {
                    sound.stop(fade());
                }
                voice.sound = None;
            }
        }
    }

    /// Starts `sound` looping. Always returns an id; without output, for a silent sound,
    /// or with `MAX_LOOPS` loops already started, the loop is silent. Meant for the start
    /// of a scene: it adds a track to the mixer.
    pub fn start_loop(&mut self, sound: SoundId, params: PlayParams) -> LoopId {
        if self.loops.len() >= MAX_LOOPS {
            return LoopId(u8::MAX);
        }
        let id = LoopId(self.loops.len() as u8);
        let data = self
            .sounds
            .get(usize::from(sound.0))
            .and_then(|slot| slot.data.as_ref());
        let voice = match (&mut self.output, data) {
            (Some(output), Some(data)) => {
                start_loop_voice(output, data, params, self.listener_position)
            }
            _ => None,
        };
        self.loops.push(voice);
        id
    }

    /// Changes a loop's volume, pitch and position, smoothed over `LOOP_SMOOTHING`.
    pub fn set_loop(&mut self, id: LoopId, params: PlayParams) {
        let listener = self.listener_position;
        let Some(Some(voice)) = self.loops.get_mut(usize::from(id.0)) else {
            return;
        };
        let smooth = Tween {
            duration: LOOP_SMOOTHING,
            ..Tween::default()
        };
        voice
            .sound
            .set_volume(decibels(gain(params.volume)), smooth);
        voice
            .sound
            .set_playback_rate(f64::from(pitch(params.pitch)), smooth);
        let (position, strength) = match params.position {
            Some(position) if position.is_finite() => (position, SPATIAL_STRENGTH),
            _ => (listener, 0.0),
        };
        voice.track.set_position(position, smooth);
        voice.track.set_spatialization_strength(strength, smooth);
    }

    /// Pauses a loop (fading out); `resume_loop` goes on where it stopped.
    pub fn pause_loop(&mut self, id: LoopId) {
        if let Some(Some(voice)) = self.loops.get_mut(usize::from(id.0)) {
            voice.sound.pause(fade());
        }
    }

    pub fn resume_loop(&mut self, id: LoopId) {
        if let Some(Some(voice)) = self.loops.get_mut(usize::from(id.0)) {
            voice.sound.resume(fade());
        }
    }

    /// Pauses every loop, or lets them go on.
    pub(crate) fn pause_loops(&mut self, paused: bool) {
        for index in 0..self.loops.len() {
            let id = LoopId(index as u8);
            if paused {
                self.pause_loop(id);
            } else {
                self.resume_loop(id);
            }
        }
    }

    /// Stops a loop for good; its id stays used.
    pub fn stop_loop(&mut self, id: LoopId) {
        if let Some(slot) = self.loops.get_mut(usize::from(id.0))
            && let Some(mut voice) = slot.take()
        {
            voice.sound.stop(fade());
        }
    }

    /// Puts the listener at `eye`, looking along `forward`, with +y up.
    pub fn set_listener(&mut self, eye: Vec3, forward: Vec3) {
        if !eye.is_finite() || !forward.is_finite() {
            return;
        }
        self.listener_position = eye;
        if let Some(output) = &mut self.output {
            let immediate = Tween {
                duration: Duration::ZERO,
                ..Tween::default()
            };
            output.listener.set_position(eye, immediate);
            output
                .listener
                .set_orientation(look_orientation(forward, Vec3::Y), immediate);
        }
    }

    /// Silences everything (fading) or brings it back.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(output) = &mut self.output {
            let volume = if muted {
                Decibels::SILENCE
            } else {
                Decibels::IDENTITY
            };
            output.manager.main_track().set_volume(volume, fade());
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }
}

fn fade() -> Tween {
    Tween {
        duration: FADE,
        ..Tween::default()
    }
}

/// Opens the device on a thread of its own, so that a device that hangs cannot stop the
/// program: after `START_TIMEOUT` the thread is left behind (it ends with the process).
fn start_output() -> Result<Output, String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("audio start".to_string())
        .spawn(move || {
            // After a timeout nobody receives; the output is then dropped here.
            let _ = sender.send(open_output());
        })
        .map_err(|err| format!("cannot start a thread: {err}"))?;
    match receiver.recv_timeout(START_TIMEOUT) {
        Ok(result) => result,
        Err(_) => Err(format!(
            "the device did not start within {} s",
            START_TIMEOUT.as_secs()
        )),
    }
}

fn open_output() -> Result<Output, String> {
    let mut manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default())
        .map_err(|err| err.to_string())?;
    let listener = manager
        .add_listener(Vec3::ZERO, Quat::IDENTITY)
        .map_err(|err| err.to_string())?;
    let mut voices = Vec::with_capacity(MAX_ONE_SHOTS);
    for _ in 0..MAX_ONE_SHOTS {
        let track = manager
            .add_spatial_sub_track(listener.id(), Vec3::ZERO, track_builder())
            .map_err(|err| err.to_string())?;
        voices.push(Voice {
            track,
            sound: None,
            started: 0.0,
            volume: 0.0,
        });
    }
    Ok(Output {
        voices,
        listener,
        manager,
    })
}

/// A positioned track; a stopped sound may still fade while the next one starts.
fn track_builder() -> SpatialTrackBuilder {
    SpatialTrackBuilder::new()
        .distances((NEAR, FAR))
        .spatialization_strength(SPATIAL_STRENGTH)
        .sound_capacity(4)
}

fn start_loop_voice(
    output: &mut Output,
    data: &StaticSoundData,
    params: PlayParams,
    listener: Vec3,
) -> Option<LoopVoice> {
    let (position, strength) = match params.position {
        Some(position) if position.is_finite() => (position, SPATIAL_STRENGTH),
        _ => (listener, 0.0),
    };
    let builder = track_builder().spatialization_strength(strength);
    let mut track = output
        .manager
        .add_spatial_sub_track(output.listener.id(), position, builder)
        .ok()?;
    let settings = StaticSoundSettings::new()
        .loop_region(..)
        .volume(decibels(gain(params.volume)))
        .playback_rate(f64::from(pitch(params.pitch)));
    let sound = track.play(data.with_settings(settings)).ok()?;
    Some(LoopVoice { track, sound })
}

/// Reads and decodes a sound file. The error names the file.
fn decode(path: &Path) -> Result<StaticSoundData, String> {
    StaticSoundData::from_file(path)
        .map_err(|err| format!("cannot load sound {}: {err}", path.display()))
}

/// A gain within [0, `MAX_GAIN`]; not-a-number is silent.
fn gain(volume: f32) -> f32 {
    if volume.is_nan() {
        0.0
    } else {
        volume.clamp(0.0, MAX_GAIN)
    }
}

fn pitch(rate: f32) -> f32 {
    if rate.is_nan() {
        1.0
    } else {
        rate.clamp(MIN_PITCH, MAX_PITCH)
    }
}

/// A linear gain in decibels; 0 (and anything at or below -60 dB) is silence.
fn decibels(gain: f32) -> Decibels {
    if gain <= 0.001 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * gain.log10()).max(Decibels::SILENCE.0))
    }
}

/// The rotation of a listener looking along `forward`: it takes -z to `forward` and +x to
/// its right, with `up` as up as far as possible (as `kira` expects: unrotated, a listener
/// faces -z with +x to the right and +y up).
pub(crate) fn look_orientation(forward: Vec3, up: Vec3) -> Quat {
    let forward = forward.normalize_or(Vec3::NEG_Z);
    let right = forward.cross(up);
    // Looking straight up or down: any right will do.
    let right = if right.length_squared() < 1e-8 {
        forward.any_orthonormal_vector()
    } else {
        right.normalize()
    };
    let up = right.cross(forward);
    Quat::from_mat3(&Mat3::from_cols(right, up, -forward)).normalize()
}

/// What `pick_voice` needs to know about a voice.
#[derive(Clone, Copy, Debug, PartialEq)]
struct VoiceState {
    busy: bool,
    started: f64,
    volume: f32,
}

/// Whether a one-shot of `volume` may start at `now` (s), given the start time and volume
/// of the last start of the same sound.
fn repeat_allowed(last: Option<(f64, f32)>, min_repeat: f64, now: f64, volume: f32) -> bool {
    match last {
        None => true,
        Some((time, loudness)) => now - time >= min_repeat || volume >= 2.0 * loudness,
    }
}

/// The voice a new one-shot of `volume` takes: the first free one, else the one that started
/// first among those not louder than it; `None` drops the new one.
fn pick_voice(voices: impl Iterator<Item = VoiceState>, volume: f32) -> Option<usize> {
    let mut oldest: Option<(usize, f64)> = None;
    for (index, voice) in voices.enumerate() {
        if !voice.busy {
            return Some(index);
        }
        if voice.volume <= volume && oldest.is_none_or(|(_, started)| voice.started < started) {
            oldest = Some((index, voice.started));
        }
    }
    oldest.map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .join(SOUNDS_DIR)
            .join(name)
    }

    #[test]
    fn repeats_are_rate_limited_unless_much_louder() {
        assert!(repeat_allowed(None, 0.08, 0.0, 0.1));
        let last = Some((1.0, 0.5));
        assert!(!repeat_allowed(last, 0.08, 1.05, 0.5));
        assert!(!repeat_allowed(last, 0.08, 1.05, 0.9));
        assert!(repeat_allowed(last, 0.08, 1.05, 1.0));
        assert!(repeat_allowed(last, 0.08, 1.08, 0.2));
        assert!(repeat_allowed(last, 0.0, 1.0, 0.1));
    }

    #[test]
    fn a_new_one_shot_takes_a_free_voice_or_the_oldest_quieter_one() {
        let voice = |busy, started, volume| VoiceState {
            busy,
            started,
            volume,
        };
        let some_free = [
            voice(true, 1.0, 0.1),
            voice(false, 0.0, 0.0),
            voice(false, 0.0, 0.0),
        ];
        assert_eq!(pick_voice(some_free.into_iter(), 0.5), Some(1));
        let all_busy = [
            voice(true, 3.0, 0.2),
            voice(true, 1.0, 0.9),
            voice(true, 2.0, 0.4),
        ];
        // The oldest is louder than the new one, so the next oldest goes.
        assert_eq!(pick_voice(all_busy.into_iter(), 0.5), Some(2));
        assert_eq!(pick_voice(all_busy.into_iter(), 1.0), Some(1));
        assert_eq!(pick_voice(all_busy.into_iter(), 0.1), None);
        assert_eq!(pick_voice(std::iter::empty(), 1.0), None);
    }

    #[test]
    fn gains_and_pitches_are_kept_in_range() {
        assert_eq!(decibels(1.0), Decibels::IDENTITY);
        assert_eq!(decibels(0.0), Decibels::SILENCE);
        assert_eq!(decibels(gain(f32::NAN)), Decibels::SILENCE);
        assert!((decibels(0.5).0 + 6.02).abs() < 0.01);
        assert_eq!(decibels(1e-9), Decibels::SILENCE);
        assert_eq!(gain(100.0), MAX_GAIN);
        assert_eq!(pitch(f32::NAN), 1.0);
        assert_eq!(pitch(0.0), MIN_PITCH);
        assert_eq!(pitch(10.0), MAX_PITCH);
    }

    #[test]
    fn the_listener_faces_along_the_view() {
        for forward in [Vec3::X, Vec3::new(-1.0, -0.3, 2.0), Vec3::NEG_Y, Vec3::Y] {
            let q = look_orientation(forward, Vec3::Y);
            let forward = forward.normalize();
            assert!((q * Vec3::NEG_Z).distance(forward) < 1e-5, "{forward}");
            let right = q * Vec3::X;
            assert!(right.dot(forward).abs() < 1e-5);
            assert!(right.y.abs() < 1e-5, "right stays level: {right}");
            assert!((q * Vec3::Y).y >= -1e-5, "not upside down");
        }
        // Looking along -x, the right ear points to -z.
        let q = look_orientation(Vec3::NEG_X, Vec3::Y);
        assert!((q * Vec3::X).distance(Vec3::NEG_Z) < 1e-5);
    }

    #[test]
    fn a_silent_output_takes_every_call() {
        let mut audio = Audio::silent();
        assert!(!audio.is_active());
        let sound = audio.load(Path::new("no/such/file.wav"));
        audio.set_min_repeat(sound, 0.2);
        assert!(!audio.play(sound, PlayParams::new(1.0, 1.0).at(Vec3::ONE)));
        let id = audio.start_loop(sound, PlayParams::default());
        audio.set_loop(id, PlayParams::new(f32::NAN, f32::INFINITY));
        audio.pause_loop(id);
        audio.resume_loop(id);
        audio.stop_loop(id);
        audio.stop_loop(LoopId(u8::MAX));
        audio.set_listener(Vec3::new(1.0, 2.0, 3.0), Vec3::X);
        audio.set_listener(Vec3::NAN, Vec3::X);
        audio.set_muted(true);
        assert!(audio.muted());
        audio.stop_one_shots();
        for _ in 0..MAX_LOOPS + 2 {
            audio.start_loop(SoundId(u16::MAX), PlayParams::default());
        }
        assert_eq!(audio.loops.len(), MAX_LOOPS);
    }

    #[test]
    fn the_shipped_sounds_decode_and_broken_files_are_errors() {
        // All of `assets/sounds` (sources in `assets/sounds/SOURCES.md`), whoever plays them.
        let mut count = 0;
        for entry in std::fs::read_dir(shipped("")).expect("the folder of sounds") {
            let path = entry.expect("readable").path();
            if path.extension().is_none_or(|extension| extension != "wav") {
                continue;
            }
            let name = path.display().to_string();
            let data = decode(&path).expect(&name);
            assert!(data.num_frames() > 1000, "{name}");
            assert!(data.duration() < Duration::from_secs(3), "{name}");
            count += 1;
        }
        assert!(count >= 8, "only {count} sounds");
        let broken = std::env::temp_dir().join("arngine_audio_test_broken.wav");
        std::fs::write(&broken, b"RIFF\x10\x00\x00\x00WAVEjunkjunkjunk").expect("temp file");
        let Err(error) = decode(&broken) else {
            panic!("a broken file decoded");
        };
        let _ = std::fs::remove_file(&broken);
        assert!(error.contains("arngine_audio_test_broken.wav"), "{error}");
        assert!(decode(Path::new("no/such/file.wav")).is_err());
    }
}
