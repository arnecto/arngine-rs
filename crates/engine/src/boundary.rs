//! Guards the split of engine and car game (`docs/PLAN_ENGINE_SPLIT.md`) until a crate
//! boundary does: the files listed here may name only each other.
//!
//! The rule is textual and simple. Line comments are ignored (also what follows `//` in a
//! string). Every `crate::<name>` has to name a listed module; `crate::{...}` is not
//! allowed (one `use` a module), and nor is the car shader's file name. A path that
//! reaches another module in another way is not seen.

/// The modules that know nothing about cars, each a file `src/<name>.rs`.
const ENGINE_SIDE: [&str; 53] = [
    "app",
    "assets",
    "audio",
    "base",
    "bmp",
    "editor",
    "editor/gizmo",
    "editor/keys",
    "editor/toy",
    "editor_settings",
    "editor_ui/floating",
    "editor_ui/gizmo",
    "editor_ui/icons",
    "editor_ui/inspector",
    "editor_ui/mod",
    "editor_ui/outliner",
    "editor_ui/play",
    "editor_ui/settings",
    "editor_ui/status",
    "editor_ui/theme",
    "editor_ui/toolbar",
    "editor_ui/widgets",
    "fly_camera",
    "follow_camera",
    "gpu",
    "hash",
    "hot_reload",
    "input",
    "level",
    "level/files",
    "module",
    "object",
    "obstacle",
    "orbit_camera",
    "placement",
    "profile",
    "random",
    "render",
    "render/mesh",
    "render/pipeline",
    "render/props",
    "render/shade",
    "shader",
    "shadow",
    "stats",
    "sun",
    "texture",
    "time",
    "ui_layer",
    "window",
    "world",
    "world/ground",
    "zone",
];

/// What `source` names that an engine-side file must not.
fn forbidden(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default();
        if code.contains("car.wgsl") {
            found.push("car.wgsl".to_string());
        }
        for after in code.split("crate::").skip(1) {
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let listed = |file: &&str| file.strip_suffix("/mod").unwrap_or(file) == name;
            if !ENGINE_SIDE.iter().any(listed) {
                found.push(format!("crate::{name}"));
            }
        }
    }
    found
}

#[test]
fn engine_side_files_name_no_other_module() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for module in ENGINE_SIDE {
        let path = src.join(format!("{module}.rs"));
        let source = std::fs::read_to_string(&path).expect("the listed module is a file");
        assert_eq!(forbidden(&source), Vec::<String>::new(), "{module}.rs");
    }
}

/// The scene shader is joined before that of any module and serves a scene without cars.
#[test]
fn the_scene_shader_does_not_name_cars() {
    let shader = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/shaders")
        .join(crate::render::SHADER_FILE);
    let source = std::fs::read_to_string(&shader).expect("the scene shader is in the assets");
    let mut words = source.split(|c: char| !c.is_alphanumeric());
    let found = words.find(|word| ["car", "cars"].contains(&word.to_lowercase().as_str()));
    assert_eq!(found, None);
}

#[test]
fn the_rule_finds_car_references() {
    let source = "use crate::car::Pose;\nuse crate::{car_type, gpu};\n\
                  let a = crate::gpu::X; // crate::car\nload(\"car.wgsl\");";
    assert_eq!(forbidden(source), ["crate::car", "crate::", "car.wgsl"]);
}
