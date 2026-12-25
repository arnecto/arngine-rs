//! The Examples menu: each entry starts a program that lies beside this one.

use std::env::consts::EXE_SUFFIX;
use std::path::Path;
use std::process::Command;

use engine::module::scene::SceneApp;

struct Example {
    label: &'static str,
    /// The file name of the program, without the platform's suffix.
    program: &'static str,
    args: &'static [&'static str],
}

const EXAMPLES: [Example; 2] = [
    Example {
        label: "Car game",
        program: "slice",
        args: &["--car"],
    },
    Example {
        label: "Wreck minute",
        program: "wreck-minute",
        args: &[],
    },
];

pub(crate) fn add_menu(app: &mut SceneApp) {
    let labels = EXAMPLES.map(|example| example.label);
    app.add_menu("Examples", &labels, |entry| {
        let own = std::env::current_exe()
            .map_err(|error| format!("cannot find the folder of this program: {error}"))?;
        let folder = own.parent().ok_or("this program is in no folder")?;
        let example = EXAMPLES.get(entry).ok_or("there is no such example")?;
        start(folder, example)
    });
}

/// Starts the example from `folder` and leaves it running on its own.
fn start(folder: &Path, example: &Example) -> Result<(), String> {
    let file = folder.join(format!("{}{EXE_SUFFIX}", example.program));
    if !file.is_file() {
        return Err(format!(
            "cannot start {}: {} is not there; build it with `cargo build --release`",
            example.label,
            file.display()
        ));
    }
    // The child is not waited for; each example finds its own files.
    Command::new(&file)
        .args(example.args)
        .spawn()
        .map(drop)
        .map_err(|error| format!("cannot start {}: {error}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_says_how_to_build_it() {
        let folder = std::env::temp_dir().join("arngine-no-examples-here");
        for example in &EXAMPLES {
            let error = start(&folder, example).expect_err("nothing is there");
            assert!(error.contains(example.program), "{error}");
            assert!(error.contains("cargo build --release"), "{error}");
        }
    }
}
