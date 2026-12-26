//! Things at the bones of characters (`docs/PLAN_ANIMATION.md`, 3.5): a model, or one node
//! of it, that is drawn where a bone is. They are no objects: no collider, no id, no ray hits
//! them and they are not in the state hash. They only look.

use std::sync::Arc;

use super::Scene;
use super::animation::listed;
use crate::level::quoted;
use crate::model_object;
use crate::world::ObjectId;

/// The most things at the bones of one character.
const MOST_ATTACHED: usize = 8;

/// One thing at one bone.
#[derive(Debug, PartialEq)]
pub(crate) struct Attached {
    object: ObjectId,
    /// See `Rig::bone`.
    pub(crate) bone: usize,
    /// The file, relative to `assets`.
    pub(crate) model: Arc<str>,
    /// The node of the file; `None` for all of it.
    pub(crate) part: Option<Arc<str>>,
}

/// What is at the bones of all characters of a level.
#[derive(Debug, Default)]
pub(crate) struct Attachments {
    /// In the order of the objects and then of their bones.
    all: Vec<Attached>,
}

impl Attachments {
    pub(super) fn clear(&mut self) {
        self.all.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Those of one character, in the order of its bones.
    pub(crate) fn of(&self, id: ObjectId) -> &[Attached] {
        let first = self.all.partition_point(|thing| thing.object < id);
        let end = self.all.partition_point(|thing| thing.object <= id);
        &self.all[first..end]
    }

    fn find(&self, id: ObjectId, bone: usize) -> Result<usize, usize> {
        self.all
            .binary_search_by_key(&(id, bone), |thing| (thing.object, thing.bone))
    }

    /// The object is gone.
    pub(super) fn remove(&mut self, id: ObjectId) {
        self.all.retain(|thing| thing.object != id);
    }
}

impl Scene {
    /// Bone, file and node of all that is at the bones of a character.
    #[cfg(test)]
    pub(crate) fn attached(&self, id: ObjectId) -> Vec<(usize, &str, Option<&str>)> {
        let things = self.runtime.attachments.of(id).iter();
        let facts = things.map(|t| (t.bone, &*t.model, t.part.as_deref()));
        facts.collect()
    }

    /// See `Tick::attach`.
    pub(crate) fn attach(
        &mut self,
        id: ObjectId,
        bone: &str,
        path: &str,
        part: Option<&str>,
    ) -> Result<(), String> {
        let failed = |why: &str| format!("attaching \"{}\": {why}", quoted(path));
        let object = self.runtime.find(&self.layout, id);
        let model = object.and_then(|object| object.object.values.model());
        let own = &model.ok_or_else(|| failed("there is no such model"))?.path;
        let geometry = self.library.load(own).geometry.as_ref();
        let geometry = geometry.map_err(|why| failed(&format!("{own}: {why}")))?;
        let rig = geometry.rig.as_ref();
        let rig = rig.ok_or_else(|| failed(&format!("{own} has no bones")))?;
        let number = rig.bone(bone).ok_or_else(|| {
            let (name, names) = (quoted(bone), listed(rig.bone_names()));
            failed(&format!("{own} has no bone \"{name}\", only: {names}"))
        })?;
        let found = self.runtime.attachments.find(id, number);
        if let Ok(index) = found {
            let now = &self.runtime.attachments.all[index];
            if *now.model == *path && now.part.as_deref() == part {
                return Ok(());
            }
        } else if self.runtime.attachments.of(id).len() >= MOST_ATTACHED {
            return Err(failed("a character holds at most 8 things"));
        }
        // Before anything is read: nothing outside `assets`.
        model_object::check_path(path).map_err(failed)?;
        let path: Arc<str> = path.into();
        let geometry = self.library.load(&path).geometry.as_ref();
        let geometry = geometry.map_err(|why| failed(why))?;
        if let Some(name) = part
            && geometry.piece(Some(name)).is_none()
        {
            let names = listed(geometry.piece_names());
            let name = quoted(name);
            let has = if names.is_empty() {
                "no named parts".to_string()
            } else {
                format!("only: {names}")
            };
            return Err(failed(&format!("the file has no part \"{name}\", {has}")));
        }
        let thing = Attached {
            object: id,
            bone: number,
            model: path,
            part: part.map(Arc::from),
        };
        let all = &mut self.runtime.attachments.all;
        match found {
            Ok(index) => all[index] = thing,
            Err(index) => all.insert(index, thing),
        }
        Ok(())
    }

    /// See `Tick::detach`.
    pub(crate) fn detach(&mut self, id: ObjectId, bone: &str) -> bool {
        let object = self.runtime.find(&self.layout, id);
        let model = object.and_then(|object| object.object.values.model());
        let rig = model.and_then(|model| self.library.rig(&model.path));
        let Some(number) = rig.and_then(|rig| rig.bone(bone)) else {
            return false;
        };
        let attachments = &mut self.runtime.attachments;
        let found = attachments.find(id, number);
        if let Ok(index) = found {
            attachments.all.remove(index);
        }
        found.is_ok()
    }
}
