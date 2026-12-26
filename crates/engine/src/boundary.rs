//! The engine knows no car (`docs/PLAN_ENGINE_SPLIT.md`). The compiler keeps it from using
//! `crates/cars`, which depends on it; these tests keep out what the compiler does not see:
//! names, files and data of cars, and a dependency for tests only, which Cargo would allow.
//!
//! The rule is simple: no identifier or string of the code has one of `CAR_WORDS` as one of
//! its words. Comments may name the cars as an example.
//!
//! The second boundary is the game API at the root of the crate: what it declares names no
//! type that only modules and programs may see.

use std::path::Path;

const CAR_WORDS: [&str; 8] = [
    "car",
    "cars",
    "chassis",
    "crossover",
    "sedan",
    "tyre",
    "vehicle",
    "vehicles",
];

/// The car words of `source`. What follows `//` in a line is not read.
fn car_words(source: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default();
        let mut previous = ' ';
        for c in code.chars().chain([' ']) {
            // `CarSim`, `MAX_CARS` and `"cars.car"` have the word, `cargo` has not.
            if !c.is_alphanumeric() || (c.is_uppercase() && previous.is_lowercase()) {
                words.push(String::new());
            }
            if c.is_alphanumeric() {
                words
                    .last_mut()
                    .expect("never empty")
                    .extend(c.to_lowercase());
            }
            previous = c;
        }
    }
    words.retain(|word| CAR_WORDS.contains(&word.as_str()));
    words
}

fn check_folder(folder: &Path, checked: &mut usize) {
    for entry in std::fs::read_dir(folder).expect("a folder of the engine") {
        let path = entry.expect("readable").path();
        if path.is_dir() {
            check_folder(&path, checked);
        } else if path.file_name().is_some_and(|name| name != "boundary.rs") {
            let source = std::fs::read_to_string(&path).expect("a text file");
            let name = path.display();
            assert_eq!(car_words(&source), Vec::<String>::new(), "{name}");
            *checked += 1;
        }
    }
}

#[test]
fn the_engine_names_no_car() {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut checked = 0;
    check_folder(&engine.join("src"), &mut checked);
    assert!(checked > 40, "only {checked} files");
    let manifest = std::fs::read_to_string(engine.join("Cargo.toml")).expect("it is there");
    assert_eq!(car_words(&manifest), Vec::<String>::new(), "Cargo.toml");
}

/// The scene shader is joined before that of any module and serves a scene without cars.
#[test]
fn the_scene_shader_does_not_name_cars() {
    let shader = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/shaders")
        .join(crate::render::SHADER_FILE);
    let source = std::fs::read_to_string(&shader).expect("the scene shader is in the assets");
    let mut words = source.split(|c: char| !c.is_alphanumeric());
    let found = words.find(|word| ["car", "cars"].contains(&word.to_lowercase().as_str()));
    assert_eq!(found, None);
}

/// What the game API must not show: the libraries below the engine and the engine's own
/// types that carry theirs.
const NOT_FOR_GAMES: [&str; 18] = [
    "egui",
    "Scene",
    "SceneApp",
    "SceneModule",
    "SceneObject",
    "wgpu",
    "winit",
    "rapier3d",
    "KeyCode",
    "MouseButton",
    "Input",
    "Window",
    "WindowConfig",
    "Gpu",
    "World",
    "App",
    "Stage",
    "Folders",
];

/// Items of those files that `module::game` shows and the root of the crate does not.
const FOR_MODULES: [&str; 2] = ["raw_ui", "into_app"];

/// The public declarations of `source`, each up to its body or end.
fn declarations(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Option<String> = None;
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default().trim();
        if open.is_none() && code.starts_with("pub ") && !code.starts_with("pub use ") {
            open = Some(String::new());
        }
        if let Some(text) = &mut open {
            text.push_str(code);
            text.push(' ');
            if code.ends_with(['{', ';', ',']) && !code.ends_with("(,") {
                // The arguments of a function may be on lines of their own.
                let count = |c| text.matches(c).count();
                if count('(') == count(')') {
                    found.extend(open.take());
                }
            }
        }
    }
    found
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
}

#[test]
fn the_game_api_shows_no_type_of_a_library() {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/game");
    let mut checked = 0;
    for file in [
        "actions",
        "animation",
        "calls",
        "camera",
        "context",
        "event",
        "headless",
        "objects",
        "program",
        "save",
        "ui",
        "../game",
        "../effects/api",
    ] {
        let path = game.join(format!("{file}.rs"));
        let source = std::fs::read_to_string(&path).expect("a file of the game API");
        for declared in declarations(&source) {
            let mut names = words(&declared);
            if names.any(|word| FOR_MODULES.contains(&word)) {
                continue;
            }
            let shown = words(&declared).find(|word| NOT_FOR_GAMES.contains(word));
            assert_eq!(shown, None, "{file}: {declared}");
            checked += 1;
        }
    }
    assert!(checked > 40, "only {checked} declarations");
}

#[test]
fn declarations_are_read_whole() {
    let source = "pub fn a(&self) -> u32 { 1 }\n    pub fn b(\n        &mut self,\n        \
                  ui: egui::Ui,\n    ) {\npub(super) fn c() {\npub x: f32,\npub struct D {";
    let found = declarations(source);
    // One on a single line goes on to the end of the next.
    assert!(
        found
            .iter()
            .any(|text| words(text).any(|word| word == "egui"))
    );
    assert!(found.iter().any(|text| text.trim() == "pub struct D {"));
    assert!(!found.iter().any(|text| text.contains("c()")), "{found:?}");
}

#[test]
fn the_rule_finds_car_references() {
    let source = "use cars::car_type;\nlet a = MAX_CARS; // a car\nload(\"car.wgsl\");\n\
                  struct SmallCar;\nlet cargo = scar + card;";
    assert_eq!(car_words(source), ["cars", "car", "cars", "car", "car"]);
}
