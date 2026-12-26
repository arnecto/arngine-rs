use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use glam::{Mat4, Vec3};

use super::*;

/// A folder of its own for one test, removed at the end.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "arngine-model-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    pub(super) fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, data).expect("write");
        path
    }

    /// Writes `gltf` and the triangle's buffer and loads them.
    fn load(&self, gltf: &str) -> Result<Model, ModelError> {
        self.write("data.bin", &data());
        load(&self.write("model.gltf", gltf.as_bytes()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Three positions (36 bytes), indices 0 1 2 as u16 (6 bytes) and two bytes of padding.
fn data() -> Vec<u8> {
    let mut data = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0_u16, 1, 2] {
        data.extend_from_slice(&i.to_le_bytes());
    }
    data.extend_from_slice(&[0, 0]);
    data
}

/// One node with one triangle.
const TRIANGLE: &str = r#"{
"asset": {"version": "2.0"},
"scene": 0,
"scenes": [{"nodes": [0]}],
"nodes": [{"name": "root", "mesh": 0}],
"meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
"buffers": [{"uri": "data.bin", "byteLength": 44}],
"bufferViews": [{"buffer": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
"accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
              {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}]
}"#;

fn changed(from: &str, to: &str) -> String {
    assert!(TRIANGLE.contains(from), "{from}");
    TRIANGLE.replacen(from, to, 1)
}

/// The error of the triangle with `from` replaced.
fn error(from: &str, to: &str) -> String {
    let result = Folder::new().load(&changed(from, to));
    result.expect_err(to).to_string()
}

fn assert_error(from: &str, to: &str, part: &str) {
    let message = error(from, to);
    assert!(message.contains(part), "{to}: {message}");
}

pub(super) fn shipped(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(path)
}

#[test]
fn loads_a_triangle_with_made_normals_and_zero_uvs() {
    let model = Folder::new().load(TRIANGLE).expect("loads");
    assert_eq!(model.nodes.len(), 1);
    assert_eq!(model.nodes[0].name.as_deref(), Some("root"));
    assert_eq!(model.nodes[0].parent, None);
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!(primitive.indices, [0, 1, 2]);
    assert_eq!(primitive.normals, [[0.0, 1.0, 0.0]; 3]);
    assert_eq!(primitive.uvs, [[0.0; 2]; 3]);
    assert_eq!(primitive.material, None);
    let bounds = model.bounds.expect("has a triangle");
    assert_eq!(bounds.min, Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(bounds.max, Vec3::new(1.0, 0.0, 0.0));
    assert!(model.warnings.is_empty());
}

#[test]
fn loads_the_shipped_mesh_the_same_each_time() {
    let model = load(&shipped("meshes/slice.gltf")).expect("loads");
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!((model.nodes.len(), model.meshes.len()), (1, 1));
    assert_eq!(primitive.positions.len(), 1617);
    assert_eq!(primitive.indices.len(), 8928);
    assert_eq!(model.materials.len(), 1);
    assert_eq!(model.materials[0].base_color, [0.85, 0.45, 0.2, 1.0]);
    assert_eq!(model.materials[0].base_color_texture, Some(0));
    assert_eq!((model.images[0].width, model.images[0].height), (512, 512));
    assert!(model.bounds.is_some());
    assert!(model.warnings.is_empty());
    assert_eq!(load(&shipped("meshes/slice.gltf")).expect("loads"), model);
}

#[test]
fn loads_every_shipped_binary_model() {
    let mut loaded = 0;
    for entry in std::fs::read_dir(shipped("models")).expect("a folder") {
        let path = entry.expect("readable").path();
        if path.extension().is_some_and(|e| e == "glb") {
            let model = load(&path).expect("loads");
            assert!(model.bounds.is_some());
            assert!(model.warnings.is_empty(), "{:?}", model.warnings);
            loaded += 1;
        }
    }
    assert!(loaded > 0);
}

#[test]
fn places_children_and_reads_glb() {
    let json = changed(
        r#""nodes": [{"name": "root", "mesh": 0}]"#,
        r#""nodes": [{"translation": [0, 2, 0], "children": [1, 2]},
                     {"mesh": 0, "scale": [2, 2, 2]},
                     {"matrix": [1,0,0,0, 0,1,0,0, 0,0,1,0, 10,0,0,1], "mesh": 0}]"#,
    )
    .replace(r#""uri": "data.bin", "#, "");
    let mut json = json.into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let bin = data();
    let mut glb = b"glTF".to_vec();
    let total = 12 + 8 + json.len() + 8 + bin.len();
    for word in [2, total as u32, json.len() as u32] {
        glb.extend_from_slice(&word.to_le_bytes());
    }
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    let folder = Folder::new();
    let model = load(&folder.write("model.glb", &glb)).expect("loads");
    let parents: Vec<_> = model.nodes.iter().map(|n| n.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(0)]);
    assert_eq!(model.meshes.len(), 1);
    assert_eq!(
        model.nodes[0].transform,
        Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0))
    );
    let bounds = model.bounds.expect("has triangles");
    assert_eq!(bounds.min, Vec3::new(0.0, 2.0, -2.0));
    assert_eq!(bounds.max, Vec3::new(11.0, 2.0, 0.0));

    // Cut off, and a length below the header's own.
    let cut = folder.write("cut.glb", &glb[..glb.len() - 8]);
    assert!(matches!(load(&cut), Err(ModelError::Broken(_))));
    for bytes in [&b"glTF"[..], b"glTF\x02\0\0\0\x04\0\0\0"] {
        let bad = folder.write("bad.glb", bytes);
        assert!(matches!(load(&bad), Err(ModelError::Broken(_))));
    }
}

#[test]
fn converts_strips_and_fans_and_skips_points_and_lines() {
    for mode in [5, 6] {
        let gltf = changed(
            r#""indices": 1"#,
            &format!(r#""indices": 1, "mode": {mode}"#),
        );
        let model = Folder::new().load(&gltf).expect("loads");
        assert_eq!(model.meshes[0].primitives[0].indices.len(), 3);
    }
    for mode in [0, 1, 2, 3] {
        let gltf = changed(
            r#""indices": 1"#,
            &format!(r#""indices": 1, "mode": {mode}"#),
        );
        let model = Folder::new().load(&gltf).expect("loads");
        assert!(model.meshes[0].primitives.is_empty());
        assert_eq!(model.bounds, None);
        assert_eq!(model.warnings.len(), 1);
    }
    // Without indices the vertices are taken in order.
    let model = Folder::new()
        .load(&changed(r#", "indices": 1"#, ""))
        .expect("loads");
    assert_eq!(model.meshes[0].primitives[0].indices, [0, 1, 2]);
}

#[test]
fn takes_data_uris() {
    // Three zero positions.
    let uri = format!("data:application/octet-stream;base64,{}", "A".repeat(60));
    let gltf = changed("data.bin", &uri)
        .replace(r#", "indices": 1"#, "")
        .replace(r#""byteLength": 44"#, r#""byteLength": 45"#);
    let model = Folder::new().load(&gltf).expect("loads");
    assert_eq!(model.meshes[0].primitives[0].positions, [[0.0; 3]; 3]);
    assert_error("data.bin", "data:;base64,!!!", "bad data URI");
}

#[test]
fn keeps_to_the_folder_of_the_model() {
    for uri in [
        "../data.bin",
        "a/../../data.bin",
        "%2e%2e/data.bin",
        "/data.bin",
        "C:/data.bin",
        "C%3A/data.bin",
        "..%5Cdata.bin",
        "file:///data.bin",
        "https://example.com/data.bin",
        "",
    ] {
        assert_error("data.bin", uri, "not a file inside its folder");
    }
    assert_error("data.bin", "%FF", "not UTF-8");
    assert_error("data.bin", "missing.bin", "cannot read");
    assert!(
        Folder::new()
            .load(&changed("data.bin", "./data%2Ebin"))
            .is_ok()
    );
}

#[test]
fn reports_broken_files() {
    let folder = Folder::new();
    assert!(matches!(
        load(&folder.0.join("none.gltf")),
        Err(ModelError::Read { .. })
    ));
    assert!(matches!(load(&folder.0), Err(ModelError::Read { .. })));
    assert!(matches!(
        load(&folder.write("text.gltf", b"not a model")),
        Err(ModelError::Broken(_))
    ));
    assert_error(r#""version": "2.0""#, r#""version": "1.0""#, "version");
    assert_error(
        r#""scene": 0,"#,
        r#""scene": 0, "extensionsRequired": ["KHR_draco_mesh_compression"],"#,
        "KHR_draco_mesh_compression",
    );
    // Truncated buffers and ranges past the data.
    assert_error(r#""byteLength": 44"#, r#""byteLength": 100"#, "cut off");
    assert_error(r#""byteLength": 36}"#, r#""byteLength": 360}"#, "past its");
    assert_error(
        r#""byteLength": 36}"#,
        r#""byteOffset": 18446744073709551615, "byteLength": 36}"#,
        "past its",
    );
    assert_error(
        r#""count": 3, "type": "VEC3""#,
        r#""count": 4, "type": "VEC3""#,
        "past its",
    );
    assert_error(
        r#""count": 3, "type": "VEC3""#,
        r#""count": 0, "type": "VEC3""#,
        "empty",
    );
    assert_error(
        r#""count": 3, "type": "VEC3""#,
        r#""byteOffset": 18446744073709551615, "count": 3, "type": "VEC3""#,
        "past its",
    );
    assert_error(
        r#""byteLength": 36}"#,
        r#""byteLength": 36, "byteStride": 4}"#,
        "past its",
    );
    // Numbers that name nothing.
    assert_error(r#""POSITION": 0"#, r#""POSITION": 9"#, "no accessor 9");
    assert_error(r#""indices": 1"#, r#""indices": 9"#, "no accessor 9");
    assert_error(r#""mesh": 0"#, r#""mesh": 9"#, "no mesh 9");
    assert_error(r#""nodes": [0]"#, r#""nodes": [9]"#, "no node 9");
    assert_error(r#""scene": 0"#, r#""scene": 9"#, "no scene 9");
    assert_error(
        r#""bufferView": 0"#,
        r#""bufferView": 9"#,
        "no buffer view 9",
    );
    assert_error(
        r#""indices": 1"#,
        r#""indices": 1, "material": 9"#,
        "no material 9",
    );
    assert_error(r#""buffer": 0"#, r#""buffer": 9"#, "no buffer 9");
    // Types.
    assert_error("5126", "5125", "component type");
    assert_error("5123", "5122", "component type");
    assert_error("5126", "1234", "unknown accessor type");
    assert_error(r#""SCALAR""#, r#""VEC2""#, "wrong type");
    assert_error(
        r#""indices": 1"#,
        r#""indices": 1, "mode": 99"#,
        "draw mode",
    );
    assert_error(
        r#""bufferView": 0,"#,
        r#""bufferView": 0, "sparse": {"count": 1,
            "indices": {"bufferView": 1, "componentType": 5123},
            "values": {"bufferView": 0}},"#,
        "sparse",
    );
}

#[test]
fn reports_bad_indices_and_values_that_are_not_finite() {
    let folder = Folder::new();
    let mut bytes = data();
    bytes[36] = 3;
    folder.write("data.bin", &bytes);
    let path = folder.write("model.gltf", TRIANGLE.as_bytes());
    assert!(
        load(&path)
            .expect_err("index")
            .to_string()
            .contains("range")
    );
    for value in [f32::NAN, f32::INFINITY] {
        let mut bytes = data();
        bytes[..4].copy_from_slice(&value.to_le_bytes());
        folder.write("data.bin", &bytes);
        assert!(
            load(&path)
                .expect_err("value")
                .to_string()
                .contains("finite")
        );
    }
    for transform in [
        r#""rotation": [0, 0, 0, 0]"#,
        r#""rotation": [3e38, 3e38, 0, 0]"#,
    ] {
        assert_error(r#""mesh": 0"#, transform, "transform");
    }
    // The JSON reader already refuses what does not fit an `f32`.
    assert_error(r#""mesh": 0"#, r#""scale": [1e39, 1, 1]"#, "out of range");
    // Each factor is finite, their product is not.
    assert_error(
        r#"{"name": "root", "mesh": 0}"#,
        r#"{"scale": [1e30, 1, 1], "children": [1]}, {"scale": [1e30, 1, 1]}"#,
        "out of range",
    );
}

#[test]
fn reports_cycles_and_takes_deep_trees_up_to_the_node_limit() {
    let node = r#"{"name": "root", "mesh": 0}"#;
    assert_error(node, r#"{"children": [0]}"#, "twice");
    assert_error(node, r#"{"children": [1]}, {"children": [0]}"#, "twice");
    assert_error(node, r#"{"children": [1, 1]}, {}"#, "twice");
    // A cycle that no root leads to, in a file without scenes.
    let gltf = changed(node, r#"{}, {"children": [2]}, {"children": [1]}"#)
        .replace(r#""scene": 0,"#, "")
        .replace(r#""scenes": [{"nodes": [0]}],"#, "");
    let message = Folder::new().load(&gltf).expect_err("cycle").to_string();
    assert!(message.contains("cycle"), "{message}");

    let chain = |length: usize| {
        let mut nodes: Vec<String> = (1..length)
            .map(|child| format!(r#"{{"children": [{child}]}}"#))
            .collect();
        nodes.push(r#"{"mesh": 0}"#.to_string());
        changed(node, &nodes.join(","))
    };
    let model = Folder::new().load(&chain(MAX_NODES)).expect("deep tree");
    assert_eq!(model.nodes.len(), MAX_NODES);
    assert_eq!(model.nodes[MAX_NODES - 1].parent, Some(MAX_NODES - 2));
    let error = Folder::new()
        .load(&chain(MAX_NODES + 1))
        .expect_err("nodes");
    assert!(matches!(error, ModelError::TooLarge { what: "nodes", .. }));
}

#[test]
fn keeps_the_limits() {
    let too_large = |result: Result<Model, ModelError>| match result {
        Err(ModelError::TooLarge { what, .. }) => what,
        other => panic!("{other:?}"),
    };
    let positions = r#""count": 3, "type": "VEC3""#;
    let indices = r#""count": 3, "type": "SCALAR""#;
    let folder = Folder::new();
    for count in [MAX_VERTICES as u64 + 1, u64::MAX] {
        let gltf = changed(positions, &format!(r#""count": {count}, "type": "VEC3""#));
        assert_eq!(too_large(folder.load(&gltf)), "vertices");
    }
    let count = 3 * (MAX_TRIANGLES + 1);
    let gltf = changed(indices, &format!(r#""count": {count}, "type": "SCALAR""#));
    assert_eq!(too_large(folder.load(&gltf)), "triangles");

    // A small mesh placed so often that the whole is too large.
    let vertices = 3000;
    let mut bytes = vec![0; vertices * 12];
    bytes[..36].copy_from_slice(&data()[..36]);
    folder.write("big.bin", &bytes);
    let children: Vec<String> = (1..2000).map(|i| i.to_string()).collect();
    let nodes = format!(
        r#"{{"children": [{}]}}{}"#,
        children.join(","),
        r#",{"mesh": 0}"#.repeat(1999)
    );
    let length = bytes.len();
    let gltf = changed(r#"{"name": "root", "mesh": 0}"#, &nodes)
        .replace(r#", "indices": 1"#, "")
        .replace(
            r#""uri": "data.bin", "byteLength": 44"#,
            &format!(r#""uri": "big.bin", "byteLength": {length}"#),
        )
        .replace(
            r#""byteLength": 36}"#,
            &format!(r#""byteLength": {length}}}"#),
        )
        .replace(
            positions,
            &format!(r#""count": {vertices}, "type": "VEC3""#),
        );
    assert_eq!(
        too_large(folder.load(&gltf)),
        "vertices as placed by the nodes"
    );

    let many = "0,".repeat(MAX_JSON_VALUES);
    let gltf = changed(
        r#""scene": 0,"#,
        &format!(r#""extras": [{many}0], "scene": 0,"#),
    );
    assert_eq!(too_large(folder.load(&gltf)), "values in the JSON");

    // Commas inside a string are not values.
    let text = ",".repeat(MAX_JSON_VALUES + 1);
    let gltf = changed("root", &text);
    assert!(folder.load(&gltf).is_ok());

    // A file of zeros is enough: its size is checked before it is read.
    let file = std::fs::File::create(folder.0.join("huge.bin")).expect("create");
    file.set_len(MAX_FILE_BYTES + 1).expect("size");
    drop(file);
    let gltf = changed("data.bin", "huge.bin");
    assert_eq!(too_large(folder.load(&gltf)), "bytes in one file");
    assert_eq!(
        too_large(load(&folder.0.join("huge.bin"))),
        "bytes in one file"
    );

    // Several buffers that name one file count each.
    let file = std::fs::File::create(folder.0.join("half.bin")).expect("create");
    file.set_len(MAX_BUFFER_BYTES as u64 / 2).expect("size");
    drop(file);
    let buffer = r#"{"uri": "half.bin", "byteLength": 4}"#;
    let gltf = changed(
        r#"{"uri": "data.bin", "byteLength": 44}"#,
        &[buffer; 3].join(","),
    );
    assert_eq!(too_large(folder.load(&gltf)), "bytes of buffers");
}

/// The triangle with a material of one texture, its image given by `image`.
fn textured(image: &str) -> String {
    changed(
        r#""indices": 1}]}],"#,
        &format!(
            r#""indices": 1, "material": 0}}]}}],
            "materials": [{{"name": "paint",
                "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{image}],"#
        ),
    )
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (0..3).fold(0_u32, |n, i| {
            n << 8 | u32::from(chunk.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(DIGITS[(n >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

/// The model loads without a texture and says why.
fn assert_no_texture(folder: &Folder, gltf: &str, part: &str) {
    let model = folder.load(gltf).expect("the geometry still loads");
    assert_eq!(model.materials[0].base_color_texture, None);
    assert!(model.images.is_empty());
    let warnings = model.warnings.join("\n");
    assert!(warnings.contains(part), "{warnings}");
}

#[test]
fn a_bad_texture_is_a_warning() {
    let folder = Folder::new();
    let png = std::fs::read(shipped("meshes/slice_basecolor.png")).expect("read");
    folder.write("good.png", &png);
    folder.write("text.png", b"not a picture");
    folder.write("cut.png", &png[..100]);
    let mut wide = png.clone();
    wide[16..20].copy_from_slice(&(MAX_TEXTURE_SIDE + 1).to_be_bytes());
    folder.write("wide.png", &wide);

    let model = folder
        .load(&textured(r#"{"uri": "good.png"}"#))
        .expect("loads");
    assert_eq!(model.materials[0].name.as_deref(), Some("paint"));
    assert_eq!(model.materials[0].base_color_texture, Some(0));
    assert_eq!(model.images[0].width, 512);
    assert_eq!(model.meshes[0].primitives[0].material, Some(0));

    let uri = format!("data:image/png;base64,{}", base64(&png));
    let model = folder
        .load(&textured(&format!(r#"{{"uri": "{uri}"}}"#)))
        .expect("loads");
    assert_eq!(model.images.len(), 1);

    for (image, part) in [
        (r#"{"uri": "missing.png"}"#, "cannot read"),
        (r#"{"uri": "../good.png"}"#, "inside its folder"),
        (r#"{"uri": "%FF"}"#, "UTF-8"),
        (r#"{"uri": "text.png"}"#, "neither"),
        (r#"{"uri": "cut.png"}"#, "cannot decode"),
        (r#"{"uri": "wide.png"}"#, "at most"),
        (r#"{}"#, "no data"),
        (r#"{"bufferView": 9}"#, "no buffer view"),
        (r#"{"bufferView": 0}"#, "neither"),
    ] {
        assert_no_texture(&folder, &textured(image), part);
    }
    let good = textured(r#"{"uri": "good.png"}"#);
    for (from, to, part) in [
        (r#""index": 0"#, r#""index": 9"#, "no such texture"),
        (r#""source": 0"#, r#""source": 9"#, "no such image"),
        (
            r#""index": 0"#,
            r#""index": 0, "texCoord": 1"#,
            "TEXCOORD_1",
        ),
    ] {
        assert_no_texture(&folder, &good.replace(from, to), part);
    }
}

#[test]
fn reads_picture_headers_and_limits_texels() {
    let jpeg = [
        0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC2, 0, 11, 8, 0, 20, 1, 0,
    ];
    assert_eq!(images::header(&jpeg), Some(("image/jpeg", 256, 20)));
    for length in 0..jpeg.len() {
        assert_eq!(images::header(&jpeg[..length]), None);
    }
    assert!(images::check_size(MAX_TEXTURE_SIDE, MAX_TEXTURE_SIDE, 0).is_ok());
    assert!(images::check_size(1, MAX_TEXTURE_SIDE + 1, 0).is_err());
    assert!(images::check_size(1, 1, MAX_TEXELS).is_err());
}

#[test]
fn survives_any_changed_byte() {
    let folder = Folder::new();
    folder.write("data.bin", &data());
    // Each byte of the JSON replaced by a digit and by a brace: whatever the outcome, it
    // is a result and not a panic.
    for at in 0..TRIANGLE.len() {
        for byte in *b"9}" {
            let mut gltf = TRIANGLE.as_bytes().to_vec();
            gltf[at] = byte;
            let _ = load(&folder.write("model.gltf", &gltf));
        }
    }
}
