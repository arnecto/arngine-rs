//! The files of a model: the model file itself, its buffers and what its URIs may name.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use gltf::json;

use super::{
    MAX_BUFFER_BYTES, MAX_FILE_BYTES, MAX_JSON_VALUES, ModelError, broken, entry, too_large,
};

/// The parsed JSON and the loaded buffers.
pub(super) struct Source {
    pub(super) root: json::Root,
    pub(super) buffers: Vec<Vec<u8>>,
    /// The folder of the model file.
    folder: PathBuf,
}

pub(super) fn open(path: &Path) -> Result<Source, ModelError> {
    let bytes = read_file(path)?;
    let (json, mut blob) = split(&bytes)?;
    check_json_size(&json)?;
    let root = json::Root::from_slice(&json).map_err(|e| broken(format!("bad JSON: {e}")))?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut source = Source {
        root,
        buffers: Vec::new(),
        folder,
    };
    let mut total = 0;
    for (index, buffer) in source.root.buffers.iter().enumerate() {
        let data = match &buffer.uri {
            Some(uri) => source.read_uri(uri, MAX_BUFFER_BYTES - total)?,
            // Only the first buffer may be the binary part of a GLB.
            None => (index == 0)
                .then(|| blob.take())
                .flatten()
                .ok_or_else(|| broken(format!("buffer {index} has no data")))?,
        };
        if (data.len() as u64) < buffer.byte_length.0 {
            return Err(broken(format!(
                "buffer {index} is cut off: {} bytes of {}",
                data.len(),
                buffer.byte_length.0
            )));
        }
        total += data.len();
        if total > MAX_BUFFER_BYTES {
            return Err(too_large("bytes of buffers", MAX_BUFFER_BYTES as u64));
        }
        source.buffers.push(data);
    }
    Ok(source)
}

/// The JSON and the binary part of a GLB, or the whole file as JSON.
fn split(bytes: &[u8]) -> Result<(Vec<u8>, Option<Vec<u8>>), ModelError> {
    if !bytes.starts_with(b"glTF") {
        return Ok((bytes.to_vec(), None));
    }
    // `gltf` subtracts the header size from the stated length without a check.
    let length = bytes
        .get(8..12)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes);
    if length.is_none_or(|length| length < 12) {
        return Err(broken("bad GLB header"));
    }
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|e| broken(format!("bad GLB: {e}")))?;
    Ok((glb.json.into_owned(), glb.bin.map(|bin| bin.into_owned())))
}

/// Counts the objects, lists and commas outside strings.
fn check_json_size(json: &[u8]) -> Result<(), ModelError> {
    let (mut values, mut in_string, mut escaped) = (0_usize, false, false);
    for &byte in json {
        if in_string {
            in_string = escaped || byte != b'"';
            escaped = !escaped && byte == b'\\';
        } else if byte == b'"' {
            in_string = true;
        } else if matches!(byte, b'{' | b'[' | b',') {
            values += 1;
        }
    }
    if values > MAX_JSON_VALUES {
        return Err(too_large("values in the JSON", MAX_JSON_VALUES as u64));
    }
    Ok(())
}

/// A regular file of at most `MAX_FILE_BYTES`.
fn read_file(path: &Path) -> Result<Vec<u8>, ModelError> {
    let cannot = |reason: String| ModelError::Read {
        file: path.display().to_string(),
        reason,
    };
    let metadata = std::fs::metadata(path).map_err(|e| cannot(e.to_string()))?;
    // A pipe or a device could be read for ever.
    if !metadata.is_file() {
        return Err(cannot("not a file".to_string()));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(too_large("bytes in one file", MAX_FILE_BYTES));
    }
    let file = std::fs::File::open(path).map_err(|e| cannot(e.to_string()))?;
    let mut bytes = Vec::new();
    // The file may have grown since its size was read.
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| cannot(e.to_string()))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large("bytes in one file", MAX_FILE_BYTES));
    }
    Ok(bytes)
}

impl Source {
    /// The bytes of a data URI (at most `limit`) or of a file inside the model's folder.
    pub(super) fn read_uri(&self, uri: &str, limit: usize) -> Result<Vec<u8>, ModelError> {
        if uri.starts_with("data:") {
            // Base64 is four characters for three bytes.
            if uri.len() / 4 * 3 > limit.saturating_add(1024) {
                return Err(too_large("bytes of buffers or images", limit as u64));
            }
            // Without a folder `gltf` reads data URIs only. It pads to four bytes.
            return gltf::buffer::Data::from_source(gltf::buffer::Source::Uri(uri), None)
                .map(|data| data.0)
                .map_err(|e| broken(format!("bad data URI: {e}")));
        }
        read_file(&self.resolve(uri)?)
    }

    /// The file that a relative URI names, if it is inside the model's folder.
    fn resolve(&self, uri: &str) -> Result<PathBuf, ModelError> {
        let outside = || ModelError::OutsideFolder(uri.chars().take(200).collect());
        let name = percent_decode(uri).ok_or_else(|| broken("a URI is not UTF-8"))?;
        // A colon is a scheme, a drive or a stream; a backslash separates on Windows only.
        if name.is_empty() || name.contains([':', '\\', '\0']) {
            return Err(outside());
        }
        let relative = Path::new(&name);
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err(outside());
        }
        let cannot = |e: std::io::Error| ModelError::Read {
            file: name.clone(),
            reason: e.to_string(),
        };
        // A link inside the folder may lead out of it.
        let folder = self.folder.canonicalize().map_err(cannot)?;
        let file = self.folder.join(relative).canonicalize().map_err(cannot)?;
        if !file.starts_with(&folder) {
            return Err(outside());
        }
        Ok(file)
    }

    /// The bytes of buffer view `index`, checked against its buffer.
    pub(super) fn view(&self, index: usize) -> Result<&[u8], ModelError> {
        let view = entry(&self.root.buffer_views, index, "buffer view")?;
        let buffer = entry(&self.buffers, view.buffer.value(), "buffer")?;
        let start = view.byte_offset.map_or(0, |offset| offset.0);
        let range = usize::try_from(start).ok().and_then(|start| {
            let length = usize::try_from(view.byte_length.0).ok()?;
            Some(start..start.checked_add(length)?)
        });
        range
            .and_then(|range| buffer.get(range))
            .ok_or_else(|| broken(format!("buffer view {index} reaches past its buffer")))
    }
}

/// `%41` to `A`; a `%` without two hex digits stays.
fn percent_decode(uri: &str) -> Option<String> {
    let digit = |b: Option<&u8>| b.and_then(|&b| char::from(b).to_digit(16));
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], digit(bytes.get(i + 1)), digit(bytes.get(i + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}
