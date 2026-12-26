//! The standalone engine program: the engine's window, opened in the editor, on an empty
//! level or on a project, whose game the Play button plays. With `--play` it is that game alone:
//! the first level of the project with the rules of its script (`crates/script`).

mod examples;
mod map_file;
mod play;
mod project;
mod project_menu;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use engine::module::app::App;
use engine::module::assets::Folders;
use engine::module::gpu::RenderOptions;
use engine::module::scene::SceneApp;
use engine::module::shadow::DEFAULT_SHADOW_MAP_SIZE;
use engine::module::window::{self, WindowConfig};

use crate::project::Project;

/// The folder of this program's levels, beside `assets`.
const LEVELS_DIR: &str = "levels";

const USAGE: &str = "\
usage: arngine [options]
  --project <dir>  open the project in this folder; Play runs its scripts/main.luau
  --play <dir>     play the project in this folder: its level and scripts/main.luau
  --frames <n>     draw n frames and exit (smoke test)
  --help           print this message

Opens the editor on an empty level. Without a project, levels are saved in the `levels`
folder beside `assets`.";

#[derive(Debug, Default, PartialEq)]
struct Args {
    frames: Option<u32>,
    project: Option<PathBuf>,
    play: Option<PathBuf>,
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
            "--project" => {
                let value = iter.next().ok_or("--project needs a folder")?;
                parsed.project = Some(value.into());
            }
            "--play" => {
                let value = iter.next().ok_or("--play needs the folder of a project")?;
                parsed.play = Some(value.into());
            }
            "--help" | "-h" => parsed.help = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if parsed.play.is_some() && parsed.project.is_some() {
        return Err("--play and --project cannot be used together".to_string());
    }
    Ok(parsed)
}

fn open_project(dir: &Path) -> Result<Project, String> {
    let dir = std::path::absolute(dir)
        .map_err(|error| format!("cannot open {}: {error}", dir.display()))?;
    Project::open(&dir).map_err(|error| error.to_string())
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
    let mut folders = folders(Folders::find())?;
    if let Some(dir) = &args.play {
        return play::run(&open_project(dir)?, folders.assets, args.frames);
    }
    let project = args.project.as_deref().map(open_project).transpose()?;
    let mut title = "arngine".to_string();
    if let Some(project) = &project {
        title = format!("arngine - {}", project.name);
        folders = project.folders(folders);
    }
    let mut app = SceneApp::new(&folders);
    let project_dir = project.as_ref().map(|project| project.dir.clone());
    if let Some(project) = project {
        if let Some(level) = project.start_file() {
            app.open_level(&level);
        }
        app.on_level_saved(move |name| {
            project::set_start_level_if_none(&project.dir, name).map_err(|error| error.to_string())
        });
    }
    // After the level, which begins outside edit mode.
    app.start_editing();
    project_menu::add_menu(&mut app, folders.content_assets().cloned());
    examples::add_menu(&mut app);
    let app: Box<dyn App> = match project_dir {
        Some(dir) => play::editor(app, dir, folders.assets.clone()),
        None => Box::new(app),
    };
    let config = WindowConfig {
        title,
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
    window::run(config, app).map(drop)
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
        let project = parse(&["--project", "MyGame"]).expect("valid").project;
        assert_eq!(project, Some(PathBuf::from("MyGame")));
        assert!(parse(&["--project"]).is_err());
        let play = parse(&["--play", "MyGame"]).expect("valid").play;
        assert_eq!(play, Some(PathBuf::from("MyGame")));
        assert!(parse(&["--play"]).is_err());
        assert!(parse(&["--play", "a", "--project", "b"]).is_err());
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
