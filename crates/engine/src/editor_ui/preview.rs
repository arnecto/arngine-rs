//! Trying out a sound file from the asset browser. The audio output is opened on a thread of
//! its own when a sound is first asked for, so that the window does not wait for the device.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use crate::audio::{Audio, PlayParams, SoundId};
use crate::log;

/// Larger files are not tried out: a sound is read whole before it starts.
const MAX_BYTES: u64 = 64 << 20;

#[derive(Default)]
pub(super) struct Preview {
    audio: Option<Audio>,
    opening: Option<Receiver<Audio>>,
    /// The one slot of `audio` that every file is read into.
    sound: Option<SoundId>,
    /// Asked for, not started yet: the path in the index and the file.
    wanted: Option<(String, PathBuf)>,
    playing: Option<String>,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview")
            .field("playing", &self.playing)
            .finish_non_exhaustive()
    }
}

impl Preview {
    /// With an output that is there already.
    #[cfg(test)]
    pub(super) fn with(audio: Audio) -> Self {
        Self {
            audio: Some(audio),
            ..Self::default()
        }
    }

    /// The path of the sound that plays or is about to.
    pub(super) fn current(&self) -> Option<&str> {
        let wanted = self.wanted.as_ref().map(|(path, _)| path.as_str());
        wanted.or(self.playing.as_deref())
    }

    /// Whether the output was tried and there is none.
    pub(super) fn silent(&self) -> bool {
        self.audio.as_ref().is_some_and(|audio| !audio.is_active())
    }

    /// Plays the file at `file`, in place of what plays; `update` starts it.
    pub(super) fn play(&mut self, path: &str, file: PathBuf) {
        self.stop();
        if fs::metadata(&file).is_ok_and(|data| data.len() > MAX_BYTES) {
            let most = MAX_BYTES >> 20;
            log::warning(
                "audio",
                format_args!("{path}: not played, larger than {most} MiB"),
            );
            return;
        }
        self.wanted = Some((path.to_string(), file));
        if self.audio.is_none() && self.opening.is_none() {
            let (sender, receiver) = mpsc::channel();
            let opened = thread::Builder::new()
                .name("audio preview".to_string())
                .spawn(move || {
                    // Nobody listens any more if the editor is gone.
                    let _ = sender.send(Audio::new());
                });
            match opened {
                Ok(_) => self.opening = Some(receiver),
                Err(error) => {
                    log::error("audio", format_args!("cannot start a thread: {error}"));
                    self.wanted = None;
                }
            }
        }
    }

    pub(super) fn stop(&mut self) {
        self.wanted = None;
        if self.playing.take().is_some()
            && let Some(audio) = &mut self.audio
        {
            audio.stop_one_shots();
        }
    }

    /// Once a frame: starts what was asked for and notices the end of a sound.
    pub(super) fn update(&mut self) {
        match self.opening.as_ref().map(Receiver::try_recv) {
            Some(Ok(audio)) => {
                self.audio = Some(audio);
                self.opening = None;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.opening = None;
                self.wanted = None;
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let Some(audio) = &mut self.audio else {
            return;
        };
        if let Some((path, file)) = self.wanted.take() {
            let sound = match self.sound {
                Some(sound) => {
                    audio.replace(sound, &file);
                    sound
                }
                None => *self.sound.insert(audio.load(&file)),
            };
            if audio.play(sound, PlayParams::default()) {
                self.playing = Some(path);
            }
        } else if self.playing.is_some() && !audio.one_shot_playing() {
            self.playing = None;
        }
    }
}
