//! The engine knows no car (`docs/PLAN_ENGINE_SPLIT.md`). The compiler keeps it from using
//! `crates/cars`, which depends on it; these tests keep out what the compiler does not see:
//! names, files and data of cars, and a dependency for tests only, which Cargo would allow.
//!
//! The rule is simple: no identifier or string of the code has one of `CAR_WORDS` as one of
//! its words. Comments may name the cars as an example.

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

#[test]
fn the_rule_finds_car_references() {
    let source = "use cars::car_type;\nlet a = MAX_CARS; // a car\nload(\"car.wgsl\");\n\
                  struct SmallCar;\nlet cargo = scar + card;";
    assert_eq!(car_words(source), ["cars", "car", "cars", "car", "car"]);
}
