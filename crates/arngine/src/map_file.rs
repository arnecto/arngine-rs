//! The file of a map that was chosen on the computer: checked, and copied into the assets of
//! the project, from where levels take their models.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path};

use engine::module::scene::check_map_file;

/// The folder of the assets that a map is copied to.
const MODELS: &str = "models";

/// The path below `assets` of the map in `file`, which is copied to `models` if it is not
/// among the assets yet. If another file of that name is there, `replace` is asked with the
/// name whether it may go; `None` if not. Nothing is copied of a file that is no map.
pub(crate) fn bring(
    file: &Path,
    assets: &Path,
    replace: impl FnOnce(&str) -> bool,
) -> Result<Option<String>, String> {
    let name = file.file_name().and_then(|name| name.to_str());
    let name = name.ok_or("the file has no name that can be read")?;
    let failed = |why: &str| format!("cannot import the map {name}: {why}");
    let is_glb = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    if !is_glb {
        return Err(failed(
            "it is no .glb file (in Blender: File > Export > glTF 2.0, format glTF Binary)",
        ));
    }
    let mut start = [0; 4];
    let read = File::open(file).and_then(|mut file| file.read_exact(&mut start));
    // A file too short to say what it is, is none.
    if read.is_ok() && start != *b"glTF" || matches!(fs::metadata(file), Ok(m) if m.len() < 4) {
        return Err(failed(
            "what is in it is no glTF Binary, or it is damaged: export it from Blender again",
        ));
    }
    check_map_file(file).map_err(|why| failed(&why))?;
    if let Some(path) = below(file, assets) {
        return Ok(Some(path));
    }

    let folder = assets.join(MODELS);
    let to = folder.join(name);
    let path = format!("{MODELS}/{name}");
    if to.exists() {
        if same(file, &to) {
            return Ok(Some(path));
        }
        if !replace(name) {
            return Ok(None);
        }
    }
    // Under another name first, so that a copy that fails leaves the old file.
    let temporary = folder.join(format!("{name}.tmp"));
    let copied = fs::create_dir_all(&folder)
        .and_then(|()| fs::copy(file, &temporary))
        .and_then(|_| fs::rename(&temporary, &to));
    if let Err(error) = copied {
        // Best effort: it may not even exist.
        let _ = fs::remove_file(&temporary);
        return Err(failed(&format!(
            "cannot copy it to {}: {error}",
            to.display()
        )));
    }
    Ok(Some(path))
}

/// The path of `file` below `assets`, with `/`; `None` if it is not there.
fn below(file: &Path, assets: &Path) -> Option<String> {
    let (file, assets) = (fs::canonicalize(file).ok()?, fs::canonicalize(assets).ok()?);
    let parts = file.strip_prefix(assets).ok()?.components();
    let parts: Option<Vec<&str>> = parts
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect();
    Some(parts?.join("/"))
}

fn same(a: &Path, b: &Path) -> bool {
    let size = |path| fs::metadata(path).map(|metadata| metadata.len()).ok();
    size(a) == size(b) && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A new folder with `assets` and `elsewhere`.
    fn folders(test: &str) -> (PathBuf, PathBuf) {
        let name = format!("arngine-map-file-{test}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        let (assets, elsewhere) = (dir.join("assets"), dir.join("elsewhere"));
        for folder in [&assets, &elsewhere] {
            fs::create_dir_all(folder).expect("made");
        }
        (assets, elsewhere)
    }

    fn shipped(name: &str) -> PathBuf {
        let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
        models.join(name)
    }

    #[test]
    fn a_chosen_map_is_copied_once_and_replaces_another_only_when_allowed() {
        let (assets, elsewhere) = folders("copy");
        let file = elsewhere.join("arena.glb");
        fs::copy(shipped("test_map.glb"), &file).expect("copied");
        let never = |_: &str| -> bool { panic!("nothing is in the way") };
        let path = bring(&file, &assets, never).expect("a map");
        assert_eq!(path.as_deref(), Some("models/arena.glb"));
        let copy = assets.join("models").join("arena.glb");
        assert!(same(&file, &copy));
        // The same file again, and the copy itself.
        assert_eq!(bring(&file, &assets, never), Ok(path.clone()));
        assert_eq!(bring(&copy, &assets, never), Ok(path.clone()));

        fs::copy(shipped("crate.glb"), &file).expect("copied");
        assert_eq!(bring(&file, &assets, |_| false), Ok(None));
        assert!(!same(&file, &copy));
        assert_eq!(bring(&file, &assets, |name| name == "arena.glb"), Ok(path));
        assert!(same(&file, &copy));
        let left = fs::read_dir(assets.join("models")).expect("there").count();
        assert_eq!(left, 1);
        let _ = fs::remove_dir_all(assets.parent().expect("the folder of the test"));
    }

    #[test]
    fn a_file_that_is_no_map_is_refused_and_not_copied() {
        let (assets, elsewhere) = folders("refused");
        for (name, part) in [
            ("map.blend", "glTF Binary"),
            ("map.gltf", "glTF Binary"),
            ("map.glb", "export it from Blender again"),
            ("short.glb", "broken model"),
        ] {
            let file = elsewhere.join(name);
            let text: &[u8] = if name == "short.glb" {
                b"glTF"
            } else {
                b"no map"
            };
            fs::write(&file, text).expect("written");
            let error = bring(&file, &assets, |_| true).expect_err(name);
            assert!(error.contains(name) && error.contains(part), "{error}");
        }
        let empty = elsewhere.join("empty.glb");
        fs::write(&empty, b"").expect("written");
        assert!(bring(&empty, &assets, |_| true).is_err());
        assert!(bring(&elsewhere.join("none.glb"), &assets, |_| true).is_err());
        assert!(!assets.join("models").exists());
        let _ = fs::remove_dir_all(assets.parent().expect("the folder of the test"));
    }
}
