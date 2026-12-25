//! The standalone engine program: the engine's window, opened in the editor on an empty level.
//! Game logic is Rust; there is no scripting.

mod examples;

use std::path::Path;
use std::process::ExitCode;

use engine::module::assets::Folders;
use engine::module::gpu::RenderOptions;
use engine::module::scene::SceneApp;
use engine::module::shadow::DEFAULT_SHADOW_MAP_SIZE;
use engine::module::window::{self, WindowConfig};

/// The folder of this program's levels, beside `assets`.
const LEVELS_DIR: &str = "levels";

const USAGE: &str = "\
usage: arngine [options]
  --frames <n>    draw n frames and exit (smoke test)
  --help          print this message

Opens the editor on an empty level. Levels are saved in the `levels` folder beside `assets`.";

#[derive(Debug, Default, PartialEq)]
struct Args {
    frames: Option<u32>,
    help: bool,
}

/// Parses arguments (without the program name). Errors are short messages.
fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--frames" => {
                let value = iter.next().ok_or("--frames needs a value")?;
                let frames = value.parse().ok().filter(|&frames: &u32| frames > 0);
                parsed.frames =
                    Some(frames.ok_or_else(|| format!("invalid value for --frames: {value}"))?);
            }
            "--help" | "-h" => parsed.help = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(parsed)
}

/// The default folders, with the levels in `levels` instead of `scenes`.
fn folders(found: Folders) -> Result<Folders, String> {
    let Some(assets) = found.assets.as_deref() else {
        return Err(
            "no `assets` folder found above the program or the current directory".to_string(),
        );
    };
    let levels = assets.parent().map(|root: &Path| root.join(LEVELS_DIR));
    Ok(Folders {
        scenes: levels,
        ..found
    })
}

fn run(args: &Args) -> Result<(), String> {
    let folders = folders(Folders::find())?;
    let mut app = SceneApp::new(&folders);
    app.start_editing();
    examples::add_menu(&mut app);
    let config = WindowConfig {
        title: "arngine".to_string(),
        width: 1280,
        height: 720,
        render: RenderOptions {
            no_vsync: false,
            no_shadows: false,
            shadow_size: DEFAULT_SHADOW_MAP_SIZE,
            no_textures: false,
        },
        folders,
        frame_limit: args.frames,
        measure: false,
        screenshot: None,
    };
    window::run(config, Box::new(app)).map(drop)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("error: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments() {
        assert_eq!(parse(&[]), Ok(Args::default()));
        assert_eq!(
            parse(&["--frames", "5"]).map(|args| args.frames),
            Ok(Some(5))
        );
        assert!(parse(&["--help"]).expect("valid").help);
        assert!(parse(&["--frames"]).is_err());
        assert!(parse(&["--frames", "0"]).is_err());
        assert!(parse(&["--frames", "x"]).is_err());
        assert!(parse(&["--car"]).is_err());
    }

    #[test]
    fn levels_are_beside_the_assets() {
        let found = Folders::beside(PathBuf::from("root").join("assets"));
        let folders = folders(found).expect("has assets");
        assert_eq!(folders.scenes, Some(PathBuf::from("root").join("levels")));
    }

    #[test]
    fn no_assets_is_an_error() {
        assert!(folders(Folders::default()).is_err());
    }
}
