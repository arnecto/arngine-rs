//! Asset directory resolution and glTF mesh loading (slice spec section 3.3).

use std::path::{Path, PathBuf};

use crate::texture::{ImageRgba8, PixelFormat, to_rgba8};

/// Name of the scene files' directory, next to `assets`.
pub(crate) const SCENES_DIR_NAME: &str = "scenes";

/// Where a program keeps its files. The program states them and hands them to the window
/// and to whatever else reads or writes files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    /// Meshes, shaders, sounds and data files; `None` if there is no such directory.
    pub assets: Option<PathBuf>,
    /// Saved scenes; the directory may not exist yet.
    pub scenes: Option<PathBuf>,
    /// The editor's settings file.
    pub editor_settings: Option<PathBuf>,
    /// Another `assets` folder for what a level is made of: models, effects and the files
    /// of the asset browser. Shaders and the program's other files stay in `assets`. `None`
    /// takes `assets` for both.
    pub content: Option<PathBuf>,
}

impl Folders {
    /// The default: the `assets` directory that `find_assets_dir` finds, with `scenes` and
    /// the editor's settings file next to it.
    pub fn find() -> Self {
        find_assets_dir().map_or_else(Self::default, Self::beside)
    }

    /// Where the models, effects and sounds of levels are.
    pub fn content_assets(&self) -> Option<&PathBuf> {
        self.content.as_ref().or(self.assets.as_ref())
    }

    /// The default layout around `assets`.
    pub fn beside(assets: PathBuf) -> Self {
        let root = assets.parent();
        #[cfg(feature = "editor")]
        let editor_settings = root.map(|root| root.join(crate::editor_settings::FILE_NAME));
        #[cfg(not(feature = "editor"))]
        let editor_settings = None;
        Self {
            scenes: root.map(|root| root.join(SCENES_DIR_NAME)),
            editor_settings,
            assets: Some(assets),
            content: None,
        }
    }
}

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
    find_dir(Path::new("assets"))
}

/// The directory at `relative`, searched for as `find_assets_dir` searches for `assets`.
pub(crate) fn find_dir(relative: &Path) -> Option<PathBuf> {
    for attempt in 0..=SEARCH_RETRIES {
        if attempt > 0 {
            std::thread::sleep(SEARCH_RETRY_DELAY);
        }
        if let Some(dir) = find_dir_once(relative) {
            return Some(dir);
        }
    }
    None
}

const SEARCH_RETRIES: u32 = 2;
const SEARCH_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

fn find_dir_once(relative: &Path) -> Option<PathBuf> {
    let from_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().and_then(|dir| search_upward(dir, relative)));
    from_exe.or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|cwd| search_upward(&cwd, relative))
    })
}

fn search_upward(start: &Path, relative: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join(relative))
        .find(|candidate| candidate.is_dir())
}

/// CPU-side mesh data read from a glTF file.
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// `TEXCOORD_0`, one per position; all zero when the primitive has none.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Linear RGBA base colour factor of the primitive's material.
    pub base_color: [f32; 4],
    /// The material's base-colour texture, converted to RGBA8.
    pub base_color_texture: TextureLoad,
}

/// Outcome of loading a base-colour texture. A missing or broken texture never
/// makes the mesh fail to load.
#[derive(Debug, PartialEq)]
pub enum TextureLoad {
    /// The material has no base-colour texture.
    None,
    Loaded(ImageRgba8),
    /// The material names a texture, but it could not be read or decoded.
    Failed(String),
}

/// Loads the first triangle primitive of the first mesh in a glTF 2.0 file, with its
/// base-colour texture. Never panics: every problem with the geometry is returned as
/// an error message; a problem with the texture is reported in `base_color_texture`.
pub fn load_gltf(path: &Path) -> Result<MeshData, String> {
    let (document, buffers, base) = open_gltf(path)?;
    let primitive = first_primitive(&document)?;
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .ok_or("glTF primitive has no positions")?
        .collect();
    let normals: Vec<[f32; 3]> = reader
        .read_normals()
        .ok_or("glTF primitive has no normals")?
        .collect();
    let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
        Some(coords) => coords.into_f32().collect(),
        None => vec![[0.0; 2]; positions.len()],
    };
    let indices: Vec<u32> = reader
        .read_indices()
        .ok_or("glTF primitive has no indices")?
        .into_u32()
        .collect();
    if normals.len() != positions.len() {
        return Err("glTF normal count differs from position count".to_string());
    }
    if uvs.len() != positions.len() {
        return Err("glTF texture coordinate count differs from position count".to_string());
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
    let base_color_texture = match base_color_image(&primitive, &base, &buffers) {
        Ok(Some(image)) => TextureLoad::Loaded(image),
        Ok(None) => TextureLoad::None,
        Err(err) => TextureLoad::Failed(err),
    };
    Ok(MeshData {
        positions,
        normals,
        uvs,
        indices,
        base_color,
        base_color_texture,
    })
}

/// Loads only the base-colour texture of the mesh that `load_gltf` would load
/// (texture hot reload). `Ok(None)` when the material has no texture.
pub fn load_base_color_texture(path: &Path) -> Result<Option<ImageRgba8>, String> {
    let (document, buffers, base) = open_gltf(path)?;
    let primitive = first_primitive(&document)?;
    base_color_image(&primitive, &base, &buffers)
}

/// Reads the glTF document and its buffers, but not its images: a broken image must
/// not stop the geometry from loading (`gltf::import` would fail as a whole).
fn open_gltf(path: &Path) -> Result<(gltf::Document, Vec<gltf::buffer::Data>, PathBuf), String> {
    let cannot_load = |e: gltf::Error| format!("cannot load {}: {e}", path.display());
    let gltf::Gltf { document, blob } = gltf::Gltf::open(path).map_err(cannot_load)?;
    let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let buffers = gltf::import_buffers(&document, Some(&base), blob).map_err(cannot_load)?;
    Ok((document, buffers, base))
}

fn first_primitive(document: &gltf::Document) -> Result<gltf::Primitive<'_>, String> {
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
    Ok(primitive)
}

/// Decodes the image of the primitive material's base-colour texture (through the
/// `image` support built into `gltf`) and converts it to RGBA8.
fn base_color_image(
    primitive: &gltf::Primitive<'_>,
    base: &Path,
    buffers: &[gltf::buffer::Data],
) -> Result<Option<ImageRgba8>, String> {
    let Some(info) = primitive
        .material()
        .pbr_metallic_roughness()
        .base_color_texture()
    else {
        return Ok(None);
    };
    if info.tex_coord() != 0 {
        return Err(format!(
            "base-colour texture uses TEXCOORD_{}, only TEXCOORD_0 is supported",
            info.tex_coord()
        ));
    }
    let image = info.texture().source();
    let name = match image.source() {
        gltf::image::Source::Uri { uri, .. } => uri.to_string(),
        gltf::image::Source::View { .. } => format!("embedded image {}", image.index()),
    };
    let data = gltf::image::Data::from_source(image.source(), Some(base), buffers)
        .map_err(|e| format!("cannot decode base-colour texture {name}: {e}"))?;
    rgba8_from_gltf(&data)
        .map(Some)
        .map_err(|e| format!("base-colour texture {name}: {e}"))
}

/// A picture that `gltf` decoded, as RGBA8.
pub(crate) fn rgba8_from_gltf(data: &gltf::image::Data) -> Result<ImageRgba8, String> {
    let format = match data.format {
        gltf::image::Format::R8 => PixelFormat::R8,
        gltf::image::Format::R8G8 => PixelFormat::R8G8,
        gltf::image::Format::R8G8B8 => PixelFormat::R8G8B8,
        gltf::image::Format::R8G8B8A8 => PixelFormat::R8G8B8A8,
        gltf::image::Format::R16 => PixelFormat::R16,
        gltf::image::Format::R16G16 => PixelFormat::R16G16,
        gltf::image::Format::R16G16B16 => PixelFormat::R16G16B16,
        gltf::image::Format::R16G16B16A16 => PixelFormat::R16G16B16A16,
        gltf::image::Format::R32G32B32FLOAT => PixelFormat::R32G32B32Float,
        gltf::image::Format::R32G32B32A32FLOAT => PixelFormat::R32G32B32A32Float,
    };
    to_rgba8(format, data.width, data.height, &data.pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped(file: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/meshes")
            .join(file)
    }

    #[test]
    fn a_folder_is_found_above_where_the_search_starts() {
        let root = std::env::temp_dir().join(format!("arngine-find-{}", std::process::id()));
        let wanted = root.join("games").join("one").join("levels");
        let start = root.join("target").join("release");
        std::fs::create_dir_all(&wanted).expect("temp dir");
        std::fs::create_dir_all(&start).expect("temp dir");
        let relative = Path::new("games/one/levels");
        assert_eq!(search_upward(&start, relative), Some(root.join(relative)));
        assert_eq!(search_upward(&start, Path::new("games/two/levels")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_the_shipped_mesh_with_uvs_and_texture() {
        let mesh = load_gltf(&shipped("slice.gltf")).expect("shipped glTF loads");
        assert_eq!(mesh.positions.len(), 1617);
        assert_eq!(mesh.uvs.len(), 1617);
        assert_eq!(mesh.indices.len(), 8928);
        assert!(
            mesh.uvs
                .iter()
                .all(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]))
        );
        // The pole at +Y has v = 0, the seam duplicates u = 0 and u = 1.
        assert_eq!(mesh.uvs[0][1], 0.0);
        assert!(mesh.uvs.iter().any(|uv| uv[0] == 0.0));
        assert!(mesh.uvs.iter().any(|uv| uv[0] == 1.0));
        assert_eq!(mesh.base_color, [0.85, 0.45, 0.2, 1.0]);
        match &mesh.base_color_texture {
            TextureLoad::Loaded(image) => {
                assert_eq!((image.width, image.height), (512, 512));
                assert_eq!(image.pixels.len(), 512 * 512 * 4);
                // Centre texel: the dark marker circle.
                let i = (256 * 512 + 256) * 4;
                assert!(image.pixels[i..i + 3].iter().all(|&c| c < 40));
            }
            other => panic!("texture not loaded: {other:?}"),
        }
        let texture = load_base_color_texture(&shipped("slice.gltf")).expect("loads");
        assert_eq!(texture.map(|t| t.width), Some(512));
    }

    #[test]
    fn broken_or_missing_texture_keeps_the_mesh() {
        let dir = std::env::temp_dir().join(format!("arngine-assets-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        for file in ["slice.gltf", "slice.bin"] {
            std::fs::copy(shipped(file), dir.join(file)).expect("copy");
        }
        // Missing image file.
        let mesh = load_gltf(&dir.join("slice.gltf")).expect("mesh still loads");
        assert!(matches!(mesh.base_color_texture, TextureLoad::Failed(_)));
        // Broken image file.
        std::fs::write(dir.join("slice_basecolor.png"), b"not a png").expect("write");
        let mesh = load_gltf(&dir.join("slice.gltf")).expect("mesh still loads");
        assert!(matches!(mesh.base_color_texture, TextureLoad::Failed(_)));
        assert!(load_base_color_texture(&dir.join("slice.gltf")).is_err());
        // No base-colour texture and no TEXCOORD_0 (the UVs moved to set 1).
        let gltf = std::fs::read_to_string(dir.join("slice.gltf")).expect("read");
        let stripped = gltf
            .replace("\"TEXCOORD_0\": 3", "\"TEXCOORD_1\": 3")
            .replace("\"baseColorTexture\"", "\"_unusedTexture\"");
        assert_ne!(stripped, gltf);
        std::fs::write(dir.join("plain.gltf"), stripped).expect("write");
        let mesh = load_gltf(&dir.join("plain.gltf")).expect("plain mesh loads");
        assert_eq!(mesh.base_color_texture, TextureLoad::None);
        assert!(mesh.uvs.iter().all(|uv| *uv == [0.0, 0.0]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
