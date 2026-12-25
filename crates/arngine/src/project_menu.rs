//! The Project menu. The dialogs run on a thread of their own: each has a message loop
//! of its own, which must not run inside the window's event loop. The project that was
//! chosen opens in a new window; a map that was chosen goes into the level.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use engine::module::scene::{AfterUpdate, SceneApp};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

use crate::map_file;
use crate::project::Project;

#[derive(Clone, Copy, Debug)]
enum Choice {
    New,
    Open,
}

/// What came of a dialog.
enum Answer {
    Project(Choice, PathBuf),
    /// A map, by its path below the assets.
    Map(String),
    Cancelled,
    Failed(String),
}

/// `assets`: where the models of the levels are.
pub(crate) fn add_menu(app: &mut SceneApp, assets: Option<PathBuf>) {
    // Where the answer of the dialog that is open arrives.
    let waiting: Rc<RefCell<Option<Receiver<Answer>>>> = Rc::default();
    let asked = waiting.clone();
    app.add_menu(
        "Project",
        &["New project...", "Open project...", "Import map (.glb)..."],
        move |entry| {
            let mut waiting = asked.borrow_mut();
            if waiting.is_some() {
                return Err("a dialog is already open".to_string());
            }
            let assets = assets.clone();
            let ask = move || match entry {
                0 => ask_folder(Choice::New, "New project: choose an empty folder"),
                1 => ask_folder(Choice::Open, "Open project: choose its folder"),
                _ => ask_map(assets.as_deref()),
            };
            let (sender, receiver) = mpsc::channel();
            thread::Builder::new()
                .name("dialog".to_string())
                .spawn(move || {
                    // Fails only when the program is closing.
                    let _ = sender.send(ask());
                })
                .map_err(|error| format!("cannot open the dialog: {error}"))?;
            *waiting = Some(receiver);
            Ok(())
        },
    );
    app.on_update(move || {
        let mut waiting = waiting.borrow_mut();
        let Some(receiver) = waiting.as_ref() else {
            return Ok(AfterUpdate::Stay);
        };
        let answer = match receiver.try_recv() {
            Err(TryRecvError::Empty) => return Ok(AfterUpdate::Stay),
            answer => answer,
        };
        *waiting = None;
        match answer {
            Ok(Answer::Project(choice, folder)) => {
                take_over(choice, &folder)?;
                Ok(AfterUpdate::Replaced)
            }
            Ok(Answer::Map(path)) => Ok(AfterUpdate::ImportMap(path)),
            Ok(Answer::Cancelled) => Ok(AfterUpdate::Stay),
            Ok(Answer::Failed(why)) => Err(why),
            Err(_) => Err("the dialog failed".to_string()),
        }
    });
}

fn ask_folder(choice: Choice, title: &str) -> Answer {
    match FileDialog::new().set_title(title).pick_folder() {
        Some(folder) => Answer::Project(choice, folder),
        None => Answer::Cancelled,
    }
}

/// Asks for the file of a map and brings it into `assets`.
fn ask_map(assets: Option<&Path>) -> Answer {
    let Some(assets) = assets else {
        return Answer::Failed("there is no `assets` folder to keep a map in".to_string());
    };
    let dialog = FileDialog::new()
        .set_title("Import map: choose the .glb file exported from Blender")
        .add_filter("Map from Blender (*.glb)", &["glb"]);
    let Some(file) = dialog.pick_file() else {
        return Answer::Cancelled;
    };
    let replace = |name: &str| {
        let answer = MessageDialog::new()
            .set_level(MessageLevel::Warning)
            .set_title("Import map")
            .set_description(format!(
                "There already is another {name} among the models. Replace it with the chosen \
                 file?"
            ))
            .set_buttons(MessageButtons::YesNo)
            .show();
        answer == MessageDialogResult::Yes
    };
    match map_file::bring(&file, assets, replace) {
        Ok(Some(path)) => Answer::Map(path),
        Ok(None) => Answer::Cancelled,
        Err(why) => Answer::Failed(why),
    }
}

/// Makes or checks the project in `folder` and opens it in a new window.
fn take_over(choice: Choice, folder: &Path) -> Result<(), String> {
    let project = match choice {
        Choice::New => Project::create(folder),
        Choice::Open => Project::open(folder),
    }
    .map_err(|error| error.to_string())?;
    let program =
        std::env::current_exe().map_err(|error| format!("cannot find this program: {error}"))?;
    Command::new(program)
        .arg("--project")
        .arg(&project.dir)
        .spawn()
        .map(drop)
        .map_err(|error| format!("cannot open the project: {error}"))
}
