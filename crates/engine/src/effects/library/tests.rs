use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::effects::Effect;

/// That two effects are the same in all they are.
#[track_caller]
fn same(a: Effect, b: Effect) {
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

/// An `assets` folder of its own, removed at the end.
struct Assets(PathBuf);

impl Assets {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("arngine-effects-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(path.join(EFFECTS_DIR)).expect("a folder for a test");
        Self(path)
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(EFFECTS_DIR).join(file), text).expect("written");
    }

    fn remove(&self, file: &str) {
        fs::remove_file(self.0.join(EFFECTS_DIR).join(file)).expect("removed");
    }

    fn load(&self, library: &mut Library) {
        library.load(Some(&self.0));
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(name: &str, text: &str) -> Result<(Definition, Vec<String>), String> {
    parse(name, text.as_bytes())
}

#[test]
fn what_a_file_leaves_out_is_as_in_the_built_in_effect() {
    let (sparks, unknown) = read("sparks", r#"{"count": 3}"#).expect("good");
    assert!(unknown.is_empty());
    same(
        sparks.effect,
        Effect {
            count: 3,
            ..Effect::SPARKS
        },
    );
    assert_eq!(sparks.trigger.expect("kept").min_speed, SPARK_SPEED);

    let (own, _) = read("smoke", r#"{"shape": "dust"}"#).expect("good");
    same(own.effect, Effect::DUST);
    assert_eq!(own.trigger, None);

    let text = r#"{"shape": "shard", "count": 9, "speed": [1, 2], "spread_degrees": 90,
        "lifetime": [1, 3], "size": [0.1, 0.2], "colour": [[1, 0, 0, 1], [0, 0, 1, 0]],
        "gravity": 0.5, "drag": 1, "bounce": 0.9,
        "trigger": {"min_speed": 6, "model": "models/a.glb", "replaces": ["dust", "sparks"]}}"#;
    let (own, unknown) = read("own", text).expect("good");
    assert!(unknown.is_empty());
    same(
        own.effect,
        Effect {
            count: 9,
            speed: [1.0, 2.0],
            spread: std::f32::consts::FRAC_PI_2,
            lifetime: [1.0, 3.0],
            size: [0.1, 0.2],
            colour: [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]],
            gravity: 0.5,
            drag: 1.0,
            bounce: 0.9,
            shape: ParticleShape::Shard,
            behaviour: None,
        },
    );
    assert_eq!(
        own.trigger,
        Some(Trigger {
            min_speed: 6.0,
            model: Some("models/a.glb".to_string()),
            replaces: [true, true, false],
        })
    );
}

#[test]
fn wrong_values_name_their_field_and_unknown_keys_are_told() {
    for (text, field) in [
        ("{", "EOF"),
        ("[]", "object"),
        ("{}", "shape"),
        (r#"{"shape": "cloud"}"#, "shape"),
        (r#"{"shape": "dust", "count": 501}"#, "count"),
        (r#"{"shape": "dust", "count": -1}"#, "count"),
        (r#"{"shape": "dust", "count": "7"}"#, "count"),
        (r#"{"shape": "dust", "count": 1e999}"#, "out of range"),
        (r#"{"shape": "dust", "speed": [2, 1]}"#, "speed"),
        (r#"{"shape": "dust", "speed": 3}"#, "speed"),
        (
            r#"{"shape": "dust", "spread_degrees": 181}"#,
            "spread_degrees",
        ),
        (r#"{"shape": "dust", "lifetime": [0, 1]}"#, "lifetime"),
        (r#"{"shape": "dust", "size": [0.1, 50]}"#, "size"),
        (r#"{"shape": "dust", "colour": [[1, 1, 1, 1]]}"#, "colour"),
        (
            r#"{"shape": "dust", "colour": [[2, 1, 1, 1], [1, 1, 1, 1]]}"#,
            "colour",
        ),
        (r#"{"shape": "dust", "gravity": 1e30}"#, "gravity"),
        (r#"{"shape": "dust", "drag": -1}"#, "drag"),
        (r#"{"shape": "dust", "bounce": 2}"#, "bounce"),
        (r#"{"shape": "dust", "trigger": 3}"#, "trigger"),
        (
            r#"{"shape": "dust", "trigger": {"min_speed": 1}}"#,
            "trigger.min_speed",
        ),
        (
            r#"{"shape": "dust", "trigger": {"model": 1}}"#,
            "trigger.model",
        ),
        (
            r#"{"shape": "dust", "trigger": {"replaces": ["smoke"]}}"#,
            "trigger.replaces",
        ),
    ] {
        let error = read("own", text).expect_err(text);
        assert!(error.contains(field), "{text}: {error}");
    }
    let replaces = r#"{"trigger": {"replaces": ["dust"]}}"#;
    assert!(read("sparks", replaces).is_err());

    let text = r#"{"shape": "dust", "colr": 1, "trigger": {"speed": 3}}"#;
    let (_, unknown) = read("own", text).expect("good");
    assert_eq!(unknown, ["colr", "trigger.speed"]);
}

#[test]
fn files_change_built_in_effects_add_own_ones_and_are_read_again() {
    let assets = Assets::new();
    let mut library = Library::default();
    assets.write("shards.json", r#"{"count": 5}"#);
    assets.write("zap.json", r#"{"shape": "spark", "trigger": {}}"#);
    assets.write("broken.json", "no");
    assets.write("Upper.json", r#"{"shape": "dust"}"#);
    assets.write("note.txt", "not an effect");
    assets.load(&mut library);
    let [sparks, dust, shards] = &library.builtins;
    same(sparks.effect, Effect::SPARKS);
    same(dust.effect, Effect::DUST);
    same(
        shards.effect,
        Effect {
            count: 5,
            ..Effect::SHARDS
        },
    );
    let own = |library: &Library| -> Vec<(String, u32)> {
        let own = library.own.iter();
        own.map(|(name, d)| (name.clone(), d.effect.count))
            .collect()
    };
    assert_eq!(own(&library), [("zap".to_string(), Effect::SPARKS.count)]);

    // A good change is taken; a broken, out-of-range or huge one is not.
    assets.write("zap.json", r#"{"shape": "spark", "count": 7}"#);
    assets.load(&mut library);
    assert_eq!(own(&library), [("zap".to_string(), 7)]);
    for bad in [
        "{".to_string(),
        r#"{"shape": "spark", "count": 100000}"#.to_string(),
        format!(r#"{{"shape": "spark"{}}}"#, " ".repeat(MAX_BYTES as usize)),
    ] {
        assets.write("zap.json", &bad);
        assets.load(&mut library);
        assert_eq!(own(&library), [("zap".to_string(), 7)]);
    }
    assets.write("shards.json", "{");
    assets.load(&mut library);
    assert_eq!(library.builtins[2].effect.count, 5);

    // A file that is gone counts no more.
    assets.remove("shards.json");
    assets.remove("zap.json");
    assets.load(&mut library);
    same(library.builtins[2].effect, Effect::SHARDS);
    assert!(library.own.is_empty());

    // And so does a folder that is gone.
    assets.write("dust.json", r#"{"count": 1}"#);
    assets.load(&mut library);
    assert_eq!(library.builtins[1].effect.count, 1);
    fs::remove_dir_all(assets.0.join(EFFECTS_DIR)).expect("removed");
    assets.load(&mut library);
    same(library.builtins[1].effect, Effect::DUST);
}

/// Neither a folder where a file should be nor many files are more than a report.
#[test]
fn an_unreadable_file_is_ignored_and_the_number_of_files_is_bounded() {
    let assets = Assets::new();
    fs::create_dir(assets.0.join(EFFECTS_DIR).join("a.json")).expect("made");
    for i in 0..MAX_FILES + 5 {
        assets.write(&format!("e{i:02}.json"), r#"{"shape": "dust"}"#);
    }
    let mut library = Library::default();
    assets.load(&mut library);
    assert_eq!(library.own.len(), MAX_FILES - 1);
}

/// Any effect file that comes with the project is good. The engine ships none, so the folder
/// may be absent.
#[test]
fn the_shipped_effect_files_are_good() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let folder = assets.join(EFFECTS_DIR);
    let names = if folder.is_dir() {
        file_names(&folder).expect("a readable folder")
    } else {
        Vec::new()
    };
    for name in names {
        let text = fs::read(folder.join(format!("{name}.json"))).expect("read");
        let (_, unknown) = parse(&name, &text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(unknown.is_empty(), "{name}: {unknown:?}");
    }
}
