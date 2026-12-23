//! The source of a shader, from one WGSL file or from several joined in order: WGSL has no
//! imports, so a module's shader is its own file after the engine's (`render`). An error is
//! reported with the file it is in and the line there. No GPU dependency.

use std::path::{Path, PathBuf};

use wgpu::naga;

pub struct ShaderSource {
    text: String,
    /// The files in the order in which they are joined, each with the line of `text` (from
    /// 1) at which it begins.
    files: Vec<(PathBuf, u32)>,
}

impl ShaderSource {
    pub fn read(files: &[PathBuf]) -> Result<Self, String> {
        let mut read = Vec::with_capacity(files.len());
        for file in files {
            let text = std::fs::read_to_string(file)
                .map_err(|e| format!("cannot read shader {}: {e}", file.display()))?;
            read.push((file.clone(), text));
        }
        Ok(Self::join(read))
    }

    /// Joins files given as path and content.
    pub fn join(files: impl IntoIterator<Item = (PathBuf, String)>) -> Self {
        let mut joined = Self {
            text: String::new(),
            files: Vec::new(),
        };
        let mut line = 1;
        for (path, content) in files {
            // Some editors begin a file with a byte order mark, which WGSL does not know.
            let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
            joined.files.push((path, line));
            joined.text.push_str(content);
            if !content.ends_with('\n') {
                joined.text.push('\n');
            }
            line = 1 + joined.text.matches('\n').count() as u32;
        }
        joined
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The file that holds the line `line` of the text, and the line there.
    fn locate(&self, line: u32) -> Option<(&Path, u32)> {
        let (path, first) = self.files.iter().rfind(|(_, first)| *first <= line)?;
        Some((path, line - first + 1))
    }

    /// The message about an error: `what` is wrong at `place`, a line and a column of the
    /// text, if that is known (an entry point that is missing has no place).
    pub fn error(&self, place: Option<(u32, u32)>, what: &str) -> String {
        if let Some((line, column)) = place
            && let Some((path, line)) = self.locate(line)
        {
            let path = path.display();
            return format!("shader {path} is invalid: line {line}, column {column}: {what}");
        }
        let names: Vec<_> = self
            .files
            .iter()
            .map(|(path, _)| path.display().to_string())
            .collect();
        format!("shader {} is invalid: {what}", names.join(" + "))
    }

    /// Checks the shader without a GPU: what is wrong here would fail it in the window too.
    /// For the tests of a module that has a shader.
    pub fn check(&self) -> Result<CheckedShader, String> {
        let module = naga::front::wgsl::parse_str(&self.text)
            .map_err(|err| err.emit_to_string(&self.text))?;
        let flags = naga::valid::ValidationFlags::all();
        naga::valid::Validator::new(flags, naga::valid::Capabilities::default())
            .validate(&module)
            .map_err(|err| err.emit_to_string(&self.text))?;
        Ok(CheckedShader(module))
    }
}

/// See `ShaderSource::check`.
pub struct CheckedShader(naga::Module);

impl CheckedShader {
    pub fn has_entry_point(&self, name: &str) -> bool {
        self.0.entry_points.iter().any(|e| e.name == name)
    }

    /// The size in bytes of the structure `name`; `None` if the shader has none.
    pub fn struct_size(&self, name: &str) -> Option<usize> {
        self.0.types.iter().find_map(|(_, ty)| match ty.inner {
            naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some(name) => {
                Some(span as usize)
            }
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga::front::wgsl::parse_str;

    fn join(files: &[(&str, &str)]) -> ShaderSource {
        ShaderSource::join(
            files
                .iter()
                .map(|&(path, text)| (PathBuf::from(path), text.to_string())),
        )
    }

    /// The message about the parse error of `source`, as `gpu::check_shader` makes it.
    fn parse_error(source: &ShaderSource) -> String {
        let err = parse_str(source.text()).expect_err("the shader is broken");
        let place = err.location(source.text());
        source.error(
            place.map(|at| (at.line_number, at.line_position)),
            err.message(),
        )
    }

    #[test]
    fn files_are_joined_in_order_and_lines_are_found_again() {
        // The first file does not end its last line; the second has a byte order mark.
        let source = join(&[("a", "one\ntwo"), ("b", "\u{feff}three\nfour\n"), ("c", "")]);
        assert_eq!(source.text(), "one\ntwo\nthree\nfour\n\n");
        let found = |line| {
            let (path, line) = source.locate(line).expect("a line of the text");
            (path.to_str().expect("plain"), line)
        };
        assert_eq!([1, 2].map(found), [("a", 1), ("a", 2)]);
        assert_eq!([3, 4].map(found), [("b", 1), ("b", 2)]);
        // An error at the very end is in the last file.
        assert_eq!([5, 6].map(found), [("c", 1), ("c", 2)]);
        assert!(source.locate(0).is_none());
    }

    #[test]
    fn an_error_names_the_file_it_is_in_and_the_line_there() {
        let good = "fn half(x: f32) -> f32 {\n    return x * 0.5;\n}\n";
        let uses = "// The second file.\nfn quarter(x: f32) -> f32 {\n    return half(half(x));\n}";
        assert!(parse_str(join(&[("a.wgsl", good), ("b.wgsl", uses)]).text()).is_ok());

        let broken = "fn half(x: f32) -> f32 {\n    return x *;\n}\n";
        let message = parse_error(&join(&[("a.wgsl", broken), ("b.wgsl", uses)]));
        assert!(
            message.starts_with("shader a.wgsl is invalid: line 2, column 15: "),
            "{message}"
        );
        let broken = "// The second file.\nfn quarter(x: f32) -> f32 {\n    return halve(x);\n}";
        let message = parse_error(&join(&[("a.wgsl", good), ("b.wgsl", broken)]));
        assert!(
            message.starts_with("shader b.wgsl is invalid: line 3, column 12: "),
            "{message}"
        );
        // A name of the first file taken again is an error of the second.
        let message = parse_error(&join(&[("a.wgsl", good), ("b.wgsl", good)]));
        assert!(
            message.starts_with("shader b.wgsl is invalid: line 1, "),
            "{message}"
        );
        // Without its end, the second file is broken at its end, not past it.
        let cut = uses.trim_end_matches('}');
        let message = parse_error(&join(&[("a.wgsl", good), ("b.wgsl", cut)]));
        assert!(
            message.starts_with("shader b.wgsl is invalid: line 4, "),
            "{message}"
        );
    }

    #[test]
    fn an_error_without_a_place_names_all_files() {
        assert_eq!(
            join(&[("a.wgsl", ""), ("b.wgsl", "")]).error(None, "no entry point"),
            "shader a.wgsl + b.wgsl is invalid: no entry point"
        );
        assert_eq!(
            join(&[("a.wgsl", "")]).error(None, "no entry point"),
            "shader a.wgsl is invalid: no entry point"
        );
    }

    #[test]
    fn a_missing_file_is_an_error_that_names_it() {
        let missing = PathBuf::from("no/such.wgsl");
        let err = ShaderSource::read(&[missing]).err().expect("no such file");
        assert!(err.starts_with("cannot read shader "), "{err}");
        assert!(err.contains("such.wgsl"), "{err}");
    }
}
