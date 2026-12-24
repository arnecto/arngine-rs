//! Materials and their base colour textures. Nothing that is wrong with a texture makes the
//! model fail.

use std::collections::BTreeMap;

use gltf::json;

use super::source::Source;
use super::{
    MAX_IMAGE_BYTES, MAX_IMAGES, MAX_TEXELS, MAX_TEXTURE_SIDE, Material, ModelError, Warnings,
    broken,
};
use crate::texture::ImageRgba8;

/// The images of a model as they are read.
#[derive(Default)]
struct Images {
    images: Vec<ImageRgba8>,
    /// The image of the file to its place in `images`, `None` if it cannot be used.
    places: BTreeMap<usize, Option<usize>>,
    encoded_bytes: usize,
    texels: u64,
}

pub(super) fn read_materials(
    source: &Source,
    warnings: &mut Warnings,
) -> Result<(Vec<Material>, Vec<ImageRgba8>), ModelError> {
    let mut images = Images::default();
    let mut materials = Vec::with_capacity(source.root.materials.len());
    for (index, material) in source.root.materials.iter().enumerate() {
        let pbr = &material.pbr_metallic_roughness;
        let base_color = pbr.base_color_factor.0;
        if !base_color.iter().all(|v| v.is_finite()) {
            return Err(broken(format!("material {index} has a broken colour")));
        }
        let base_color_texture = pbr.base_color_texture.as_ref().and_then(|info| {
            images
                .of_texture(source, info, warnings)
                .unwrap_or_else(|why| {
                    warnings.add(format!("material {index} has no texture: {why}"));
                    None
                })
        });
        materials.push(Material {
            name: material.name.clone(),
            base_color,
            base_color_texture,
        });
    }
    Ok((materials, images.images))
}

impl Images {
    /// The place of the texture's image; `Ok(None)` for one that already failed.
    fn of_texture(
        &mut self,
        source: &Source,
        info: &json::texture::Info,
        warnings: &mut Warnings,
    ) -> Result<Option<usize>, String> {
        if info.tex_coord != 0 {
            return Err(format!(
                "it uses TEXCOORD_{}, only TEXCOORD_0 is supported",
                info.tex_coord
            ));
        }
        let texture = source
            .root
            .textures
            .get(info.index.value())
            .ok_or("there is no such texture")?;
        let number = texture.source.value();
        if let Some(&place) = self.places.get(&number) {
            return Ok(place);
        }
        if self.places.len() >= MAX_IMAGES {
            return Err(format!("the model has more than {MAX_IMAGES} textures"));
        }
        let place = match self.decode(source, number) {
            Ok(image) => {
                self.images.push(image);
                Some(self.images.len() - 1)
            }
            Err(why) => {
                warnings.add(format!("image {number} cannot be used: {why}"));
                None
            }
        };
        self.places.insert(number, place);
        Ok(place)
    }

    fn decode(&mut self, source: &Source, number: usize) -> Result<ImageRgba8, String> {
        let image = source
            .root
            .images
            .get(number)
            .ok_or("there is no such image")?;
        let too_much = "the images of the model are too large together";
        let left = MAX_IMAGE_BYTES - self.encoded_bytes;
        if left == 0 {
            return Err(too_much.to_string());
        }
        // The first image that does not fit uses up the rest, so that no later one is read.
        self.encoded_bytes = MAX_IMAGE_BYTES;
        let bytes = match (image.buffer_view, &image.uri) {
            (Some(view), _) => {
                let bytes = source.view(view.value()).map_err(|e| e.to_string());
                bytes.and_then(|b| (b.len() <= left).then(|| b.to_vec()).ok_or(too_much.into()))
            }
            (None, Some(uri)) => source.read_uri(uri, left).map_err(|e| e.to_string()),
            (None, None) => Err("it has no data".to_string()),
        };
        let used = bytes.as_ref().map_or(0, Vec::len);
        if used > left {
            return Err(too_much.to_string());
        }
        self.encoded_bytes = MAX_IMAGE_BYTES - left + used;
        let bytes = bytes?;
        // The size is checked before the decoder makes room for the picture.
        let (mime, width, height) =
            header(&bytes).ok_or("it is neither a PNG nor a JPEG picture")?;
        check_size(width, height, self.texels)?;
        let image = decode(mime, bytes)?;
        check_size(image.width, image.height, self.texels)?;
        self.texels += u64::from(image.width) * u64::from(image.height);
        Ok(image)
    }
}

#[cfg(feature = "editor")]
pub(super) fn picture(bytes: Vec<u8>, most: u64) -> Result<ImageRgba8, String> {
    // The size is checked before the decoder makes room for the picture.
    let (mime, width, height) = header(&bytes).ok_or("it is neither a PNG nor a JPEG picture")?;
    check_size(width, height, 0)?;
    if u64::from(width) * u64::from(height) > most {
        return Err(format!("it is {width} x {height}, too large for a picture"));
    }
    decode(mime, bytes)
}

pub(super) fn check_size(width: u32, height: u32, texels: u64) -> Result<(), String> {
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        return Err(format!(
            "it is {width} x {height}, a side may be at most {MAX_TEXTURE_SIDE}"
        ));
    }
    if texels + u64::from(width) * u64::from(height) > MAX_TEXELS {
        return Err("the textures of the model are too large together".to_string());
    }
    Ok(())
}

/// The kind of picture and the size that its header states.
pub(super) fn header(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    let be = |at: usize, length: usize| -> Option<u32> {
        let part = bytes.get(at..at.checked_add(length)?)?;
        Some(part.iter().fold(0, |n, &b| n << 8 | u32::from(b)))
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (bytes.get(12..16)? == b"IHDR")
            .then(|| Some(("image/png", be(16, 4)?, be(20, 4)?)))?;
    }
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    // JPEG: skip the segments up to the start of frame.
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        match *bytes.get(at + 1)? {
            // A fill byte, or a marker without a length.
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            0xC0..=0xCF if !matches!(bytes[at + 1], 0xC4 | 0xC8 | 0xCC) => {
                return Some(("image/jpeg", be(at + 7, 2)?, be(at + 5, 2)?));
            }
            0xD9 | 0xDA => return None,
            _ => at += 2 + be(at + 2, 2)? as usize,
        }
    }
}

/// Decodes with the `image` support of `gltf`, which takes a buffer view: a document of one
/// view over `bytes` is made for it.
fn decode(mime_type: &'static str, bytes: Vec<u8>) -> Result<ImageRgba8, String> {
    let length = bytes.len();
    let wrapper = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{length}}}],
        "bufferViews":[{{"buffer":0,"byteLength":{length}}}]}}"#
    );
    let wrapper =
        gltf::Gltf::from_slice_without_validation(wrapper.as_bytes()).map_err(|e| e.to_string())?;
    let view = wrapper.views().next().ok_or("no buffer view")?;
    let data = gltf::image::Data::from_source(
        gltf::image::Source::View { view, mime_type },
        None,
        &[gltf::buffer::Data(bytes)],
    )
    .map_err(|e| format!("cannot decode it: {e}"))?;
    crate::assets::rgba8_from_gltf(&data)
}
