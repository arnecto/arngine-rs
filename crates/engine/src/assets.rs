//! Asset directory resolution and glTF mesh loading (slice spec section 3.3).

use std::path::{Path, PathBuf};

/// Finds the `assets` directory.
///
/// Strategy: walk upward from the executable's directory (so `target/debug/slice.exe`
/// finds the workspace-level `assets/` no matter where the program was launched from),
/// then walk upward from the current directory (covers `cargo run` from the workspace
/// root or any sub-directory, and executables copied elsewhere but run inside the
/// repository). The first ancestor containing an `assets` directory wins.
///
/// If nothing is found, the search is repeated up to `SEARCH_RETRIES` more times after
/// a short pause: a directory check on a network-mounted folder has been seen to fail
/// once transiently and then succeed.
pub fn find_assets_dir() -> Option<PathBuf> {
    for attempt in 0..=SEARCH_RETRIES {
        if attempt > 0 {
            std::thread::sleep(SEARCH_RETRY_DELAY);
        }
        if let Some(dir) = find_assets_dir_once() {
            return Some(dir);
        }
    }
    None
}

const SEARCH_RETRIES: u32 = 2;
const SEARCH_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

fn find_assets_dir_once() -> Option<PathBuf> {
    let from_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().and_then(search_upward));
    from_exe.or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|cwd| search_upward(&cwd))
    })
}

fn search_upward(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join("assets"))
        .find(|candidate| candidate.is_dir())
}

/// CPU-side mesh data read from a glTF file.
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Linear RGBA base colour factor of the primitive's material.
    pub base_color: [f32; 4],
}

/// Loads the first triangle primitive of the first mesh in a glTF 2.0 file.
/// Never panics: every problem is returned as an error message.
pub fn load_gltf(path: &Path) -> Result<MeshData, String> {
    let (document, buffers, _images) =
        gltf::import(path).map_err(|e| format!("cannot load {}: {e}", path.display()))?;
    let mesh = document
        .meshes()
        .next()
        .ok_or("glTF file contains no mesh")?;
    let primitive = mesh
        .primitives()
        .next()
        .ok_or("glTF mesh contains no primitive")?;
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return Err("glTF primitive is not a triangle list".to_string());
    }
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .ok_or("glTF primitive has no positions")?
        .collect();
    let normals: Vec<[f32; 3]> = reader
        .read_normals()
        .ok_or("glTF primitive has no normals")?
        .collect();
    let indices: Vec<u32> = reader
        .read_indices()
        .ok_or("glTF primitive has no indices")?
        .into_u32()
        .collect();
    if normals.len() != positions.len() {
        return Err("glTF normal count differs from position count".to_string());
    }
    if indices.is_empty() || !indices.len().is_multiple_of(3) {
        return Err("glTF index count is not a positive multiple of 3".to_string());
    }
    if indices.iter().any(|&i| i as usize >= positions.len()) {
        return Err("glTF index out of range".to_string());
    }
    let base_color = primitive
        .material()
        .pbr_metallic_roughness()
        .base_color_factor();
    Ok(MeshData {
        positions,
        normals,
        indices,
        base_color,
    })
}
