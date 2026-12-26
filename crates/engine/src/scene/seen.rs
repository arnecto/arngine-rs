//! What of the picture an object is seen in: a game can show the hands of the player without
//! their shadow, and let a body that is not seen cast one. It only looks: rays and bodies do
//! not notice it and it is not in the state hash.

use super::Scene;
use crate::world::ObjectId;

/// What a model is drawn in, with what is at its bones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SeenIn {
    /// It is seen and casts a shadow.
    #[default]
    Both,
    /// It is seen but casts no shadow.
    Picture,
    /// Only its shadow is seen.
    Shadow,
}

/// The objects of a level that are not seen in both.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// In the order of the objects.
    all: Vec<(ObjectId, SeenIn)>,
}

impl Seen {
    pub(super) fn clear(&mut self) {
        self.all.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn find(&self, id: ObjectId) -> Result<usize, usize> {
        self.all.binary_search_by_key(&id, |&(object, _)| object)
    }

    pub(crate) fn of(&self, id: ObjectId) -> SeenIn {
        self.find(id)
            .map_or(SeenIn::Both, |index| self.all[index].1)
    }

    fn set(&mut self, id: ObjectId, seen: SeenIn) {
        match (self.find(id), seen) {
            (Ok(index), SeenIn::Both) => {
                self.all.remove(index);
            }
            (Err(_), SeenIn::Both) => {}
            (Ok(index), _) => self.all[index].1 = seen,
            (Err(index), _) => self.all.insert(index, (id, seen)),
        }
    }

    /// The object is gone.
    pub(super) fn remove(&mut self, id: ObjectId) {
        self.set(id, SeenIn::Both);
    }
}

impl Scene {
    /// See `Tick::set_seen_in`.
    pub(crate) fn set_seen_in(&mut self, id: ObjectId, seen: SeenIn) -> bool {
        let shown = self.model_of(id).is_some();
        if shown {
            self.runtime.seen.set(id, seen);
        }
        shown
    }

    #[cfg(test)]
    pub(crate) fn seen_in(&self, id: ObjectId) -> SeenIn {
        self.runtime.seen.of(id)
    }
}
