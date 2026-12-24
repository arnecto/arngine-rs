//! The effects there are: the built-in ones and those of the files `assets/effects/*.json`,
//! one effect to a file, named after it (`docs/EFFECTS.md`). A file with the name of a
//! built-in effect changes it; another one is a new effect, emitted by its trigger.
//!
//! The files are read at the start and again when they change. A file that cannot be used
//! is reported and counts as it was when it was last good; one that is gone counts no more.
//! Nothing here panics on what a file holds.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use serde_json::{Map, Value as Json};

use super::{BuiltinEffect, DUST_SPEED, Effect, ParticleShape, SHARD_SPEED, SPARK_SPEED};
use crate::log;

/// The folder of the effect files, in the assets.
pub(crate) const EFFECTS_DIR: &str = "effects";
/// The most effect files that are read; the first by name.
const MAX_FILES: usize = 32;
/// The largest effect file.
const MAX_BYTES: u64 = 16 * 1024;
/// The longest name of an effect.
const MAX_NAME: usize = 64;
/// The most particles of one burst at full strength that a file may ask for.
const MAX_COUNT: f64 = 500.0;
/// The least closing speed (m/s) of an impact, and so of a trigger.
pub(super) const MIN_SPEED: f32 = 2.0;

const FIELDS: [&str; 11] = [
    "count",
    "speed",
    "spread_degrees",
    "lifetime",
    "size",
    "colour",
    "gravity",
    "drag",
    "bounce",
    "shape",
    "trigger",
];
const TRIGGER_FIELDS: [&str; 3] = ["min_speed", "model", "replaces"];

/// Which impacts emit an effect.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Trigger {
    /// The least closing speed (m/s).
    pub min_speed: f32,
    /// Only impacts in which the model of this file takes part.
    pub model: Option<String>,
    /// The built-in effects that an impact does not get where it gets this one, by the
    /// order of `BuiltinEffect::ALL`.
    pub replaces: [bool; 3],
}

/// An effect and when it is emitted.
#[derive(Clone, Debug)]
pub(super) struct Definition {
    pub effect: Effect,
    /// `None`: no impact emits it.
    pub trigger: Option<Trigger>,
}

impl BuiltinEffect {
    fn name(self) -> &'static str {
        match self {
            Self::Sparks => "sparks",
            Self::Dust => "dust",
            Self::Shards => "shards",
        }
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.name() == name)
    }

    fn definition(self) -> Definition {
        let min_speed = match self {
            Self::Sparks => SPARK_SPEED,
            Self::Dust => DUST_SPEED,
            Self::Shards => SHARD_SPEED,
        };
        Definition {
            effect: self.data(),
            trigger: Some(Trigger {
                min_speed,
                model: None,
                replaces: [false; 3],
            }),
        }
    }
}

/// One file of the folder.
struct Entry {
    name: String,
    /// What the file held when it was last read, to tell whether it has changed.
    text: Vec<u8>,
    /// What was last good in it.
    good: Option<Definition>,
}

pub(super) struct Library {
    /// The built-in effects, in the order of `BuiltinEffect::ALL`, as their files have them.
    pub builtins: [Definition; 3],
    /// The other effects, by name.
    pub own: Vec<(String, Definition)>,
    /// By name.
    files: Vec<Entry>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            builtins: BuiltinEffect::ALL.map(BuiltinEffect::definition),
            own: Vec::new(),
            files: Vec::new(),
        }
    }
}

impl Library {
    /// Reads the folder `effects` of `assets` as it is now. Reports what is new about its
    /// files and nothing about those that have not changed.
    pub(super) fn load(&mut self, assets: Option<&Path>) {
        let Some(folder) = assets.map(|assets| assets.join(EFFECTS_DIR)) else {
            *self = Self::default();
            return;
        };
        let names = match file_names(&folder) {
            Ok(names) => names,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                let folder = folder.display();
                log::error(
                    "effects",
                    format_args!("cannot read {folder}: {error}; the effects stay"),
                );
                return;
            }
        };
        let mut before = std::mem::take(&mut self.files);
        for name in names {
            let old = before.iter().position(|entry| entry.name == name);
            let old = old.map(|at| before.swap_remove(at));
            self.files.push(read_entry(&folder, name, old));
        }
        for gone in before {
            if gone.good.is_some() {
                log::info("effects", format_args!("effect {} is gone", gone.name));
            }
        }
        self.builtins = BuiltinEffect::ALL.map(BuiltinEffect::definition);
        self.own.clear();
        for entry in &self.files {
            let Some(good) = &entry.good else {
                continue;
            };
            match BuiltinEffect::named(&entry.name) {
                Some(builtin) => self.builtins[builtin as usize] = good.clone(),
                None => self.own.push((entry.name.clone(), good.clone())),
            }
        }
    }
}

/// The names, without `.json`, of the first `MAX_FILES` effect files in `folder`.
fn file_names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let file = entry?.file_name();
        let file = Path::new(&file);
        if file.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let name = file.file_stem().and_then(|stem| stem.to_str());
        match name {
            Some(name) if is_name(name) => {
                names.push(name.to_string());
            }
            _ => log::warning(
                "effects",
                format_args!(
                    "{}: left out; a name has up to {MAX_NAME} of a-z, 0-9, - and _",
                    file.display()
                ),
            ),
        }
    }
    names.sort_unstable();
    if names.len() > MAX_FILES {
        log::error(
            "effects",
            format_args!(
                "{} effect files; only the first {MAX_FILES} by name are read",
                names.len()
            ),
        );
        names.truncate(MAX_FILES);
    }
    Ok(names)
}

/// Whether an effect can be called `name`.
pub(super) fn is_name(name: &str) -> bool {
    let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c);
    !name.is_empty() && name.len() <= MAX_NAME && name.chars().all(valid)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("larger than {MAX_BYTES} bytes"));
    }
    Ok(bytes)
}

fn read_entry(folder: &Path, name: String, old: Option<Entry>) -> Entry {
    let file = format!("{EFFECTS_DIR}/{name}.json");
    let (old_text, good) = old.map_or((None, None), |old| (Some(old.text), old.good));
    let kept = if good.is_some() {
        "the last good one stays"
    } else {
        "the file is ignored"
    };
    let text = match read_bytes(&folder.join(format!("{name}.json"))) {
        Ok(text) => text,
        Err(error) => {
            log::error("effects", format_args!("{file}: {error}; {kept}"));
            return Entry {
                name,
                text: Vec::new(),
                good,
            };
        }
    };
    if old_text.as_ref() == Some(&text) {
        return Entry { name, text, good };
    }
    let good = match parse(&name, &text) {
        Ok((definition, unknown)) => {
            for key in unknown {
                log::warning("effects", format_args!("{file}: unknown key `{key}`"));
            }
            if definition.trigger.is_none() {
                log::info(
                    "effects",
                    format_args!("{file}: loaded; without a `trigger` nothing emits it"),
                );
            } else {
                log::info("effects", format_args!("{file}: loaded"));
            }
            Some(definition)
        }
        Err(error) => {
            log::error("effects", format_args!("{file}: {error}; {kept}"));
            good
        }
    };
    Entry { name, text, good }
}

/// The effect called `name` as `text` has it, and the keys that mean nothing. What the file
/// leaves out is as in the built-in effect of that name, else of its shape.
pub(super) fn parse(name: &str, text: &[u8]) -> Result<(Definition, Vec<String>), String> {
    let json: Json = serde_json::from_slice(text).map_err(|error| error.to_string())?;
    let Json::Object(fields) = &json else {
        return Err("not a JSON object".to_string());
    };
    let mut unknown: Vec<String> = unknown_keys(fields, &FIELDS).collect();
    let shape = match fields.get("shape") {
        None => None,
        Some(value) => Some(match value.as_str() {
            Some("spark") => ParticleShape::Spark,
            Some("dust") => ParticleShape::Dust,
            Some("shard") => ParticleShape::Shard,
            _ => return Err("`shape` must be \"spark\", \"dust\" or \"shard\"".to_string()),
        }),
    };
    let builtin = BuiltinEffect::named(name);
    let base = match (builtin, shape) {
        (Some(builtin), _) => builtin,
        (None, Some(ParticleShape::Spark)) => BuiltinEffect::Sparks,
        (None, Some(ParticleShape::Dust)) => BuiltinEffect::Dust,
        (None, Some(ParticleShape::Shard)) => BuiltinEffect::Shards,
        (None, None) => return Err("`shape` is missing".to_string()),
    };
    let base = base.definition();
    let mut effect = base.effect;
    effect.shape = shape.unwrap_or(effect.shape);
    if let Some(value) = fields.get("count") {
        effect.count = number(value, "count", 0.0, MAX_COUNT)?.round() as u32;
    }
    if let Some(value) = fields.get("speed") {
        effect.speed = range(value, "speed", 0.0, 50.0)?;
    }
    if let Some(value) = fields.get("spread_degrees") {
        effect.spread = number(value, "spread_degrees", 0.0, 180.0)?.to_radians();
    }
    if let Some(value) = fields.get("lifetime") {
        effect.lifetime = range(value, "lifetime", 0.02, 20.0)?;
    }
    if let Some(value) = fields.get("size") {
        effect.size = range(value, "size", 0.005, 2.0)?;
    }
    if let Some(value) = fields.get("colour") {
        effect.colour = colours(value)?;
    }
    if let Some(value) = fields.get("gravity") {
        effect.gravity = number(value, "gravity", -2.0, 4.0)?;
    }
    if let Some(value) = fields.get("drag") {
        effect.drag = number(value, "drag", 0.0, 20.0)?;
    }
    if let Some(value) = fields.get("bounce") {
        effect.bounce = number(value, "bounce", 0.0, 1.0)?;
    }
    // A built-in effect keeps its trigger; a new one has one only if the file says so.
    let mut trigger = builtin.and(base.trigger);
    if let Some(value) = fields.get("trigger") {
        let Json::Object(given) = value else {
            return Err("`trigger` must be an object".to_string());
        };
        unknown.extend(unknown_keys(given, &TRIGGER_FIELDS).map(|key| format!("trigger.{key}")));
        let mut wanted = trigger.unwrap_or(Trigger {
            min_speed: MIN_SPEED,
            model: None,
            replaces: [false; 3],
        });
        if let Some(value) = given.get("min_speed") {
            wanted.min_speed = number(value, "trigger.min_speed", MIN_SPEED.into(), 100.0)?;
        }
        if let Some(value) = given.get("model") {
            let path = value.as_str().filter(|path| !path.is_empty());
            let path = path.ok_or("`trigger.model` must be the path of a model in `assets`")?;
            wanted.model = Some(path.to_string());
        }
        if let Some(value) = given.get("replaces") {
            if builtin.is_some() {
                return Err("`trigger.replaces` is for new effects only".to_string());
            }
            let wrong = "`trigger.replaces` must list \"sparks\", \"dust\" or \"shards\"";
            for item in value.as_array().ok_or(wrong)? {
                let replaced = item.as_str().and_then(BuiltinEffect::named).ok_or(wrong)?;
                wanted.replaces[replaced as usize] = true;
            }
        }
        trigger = Some(wanted);
    }
    Ok((Definition { effect, trigger }, unknown))
}

fn unknown_keys<'a>(
    fields: &'a Map<String, Json>,
    known: &'a [&str],
) -> impl Iterator<Item = String> + 'a {
    let unknown = fields.keys().filter(|key| !known.contains(&key.as_str()));
    // A key is shown in one line and not at any length.
    unknown.map(|key| key.escape_debug().take(MAX_NAME).collect())
}

fn number(value: &Json, field: &str, least: f64, most: f64) -> Result<f32, String> {
    value
        .as_f64()
        .filter(|number| (least..=most).contains(number))
        .map(|number| number as f32)
        .ok_or_else(|| format!("`{field}` must be a number from {least} to {most}"))
}

/// `[least, most]`, in this order.
fn range(value: &Json, field: &str, least: f64, most: f64) -> Result<[f32; 2], String> {
    let wrong = || format!("`{field}` must be [low, high] from {least} to {most}");
    let Some([low, high]) = value.as_array().map(Vec::as_slice) else {
        return Err(wrong());
    };
    let low = number(low, field, least, most).map_err(|_| wrong())?;
    let high = number(high, field, least, most).map_err(|_| wrong())?;
    if low > high {
        return Err(wrong());
    }
    Ok([low, high])
}

/// Red, green, blue and opacity at the start and at the end.
fn colours(value: &Json) -> Result<[[f32; 4]; 2], String> {
    let wrong = || "`colour` must be [[r, g, b, a], [r, g, b, a]] from 0 to 1".to_string();
    let Some([start, end]) = value.as_array().map(Vec::as_slice) else {
        return Err(wrong());
    };
    let colour = |value: &Json| -> Result<[f32; 4], String> {
        let parts = value.as_array().filter(|parts| parts.len() == 4);
        let mut colour = [0.0; 4];
        for (to, part) in colour.iter_mut().zip(parts.ok_or_else(wrong)?) {
            *to = number(part, "colour", 0.0, 1.0).map_err(|_| wrong())?;
        }
        Ok(colour)
    };
    Ok([colour(start)?, colour(end)?])
}

#[cfg(test)]
mod tests;
