//! The Project menu. The folder dialog runs on a thread of its own: it has a message loop
//! of its own, which must not run inside the window's event loop. The project that was
//! chosen opens in a new window.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use engine::module::scene::{AfterUpdate, SceneApp};

use crate::project::Project;

#[derive(Clone, Copy, Debug)]
enum Choice {
    New,
    Open,
}

/// The dialog that is open: what for, and where its folder arrives; `None` for Cancel.
type Waiting = Option<(Choice, Receiver<Option<PathBuf>>)>;

pub(crate) fn add_menu(app: &mut SceneApp) {
    let waiting = Rc::new(RefCell::new(Waiting::None));
    let asked = waiting.clone();
    app.add_menu(
        "Project",
        &["New project...", "Open project..."],
        move |entry| {
            let mut waiting = asked.borrow_mut();
            if waiting.is_some() {
                return Err("the folder dialog is already open".to_string());
            }
            let (choice, title) = match entry {
                0 => (Choice::New, "New project: choose an empty folder"),
                _ => (Choice::Open, "Open project: choose its folder"),
            };
            let (sender, receiver) = mpsc::channel();
            thread::Builder::new()
                .name("folder dialog".to_string())
                .spawn(move || {
                    let folder = rfd::FileDialog::new().set_title(title).pick_folder();
                    // Fails only when the program is closing.
                    let _ = sender.send(folder);
                })
                .map_err(|error| format!("cannot open the folder dialog: {error}"))?;
            *waiting = Some((choice, receiver));
            Ok(())
        },
    );
    app.on_update(move || {
        let mut waiting = waiting.borrow_mut();
        let Some((choice, receiver)) = waiting.as_ref() else {
            return Ok(AfterUpdate::Stay);
        };
        let choice = *choice;
        let answer = match receiver.try_recv() {
            Err(TryRecvError::Empty) => return Ok(AfterUpdate::Stay),
            answer => answer,
        };
        *waiting = None;
        match answer {
            Ok(Some(folder)) => {
                take_over(choice, &folder)?;
                Ok(AfterUpdate::Replaced)
            }
            Ok(None) => Ok(AfterUpdate::Stay),
            Err(_) => Err("the folder dialog failed".to_string()),
        }
    });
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
