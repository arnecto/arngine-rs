//! What became of a file, for whoever shows it.

/// A line for the panels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// What became of the data files of a scene's modules, for the inspector and the status bar.
#[derive(Clone, Copy, Debug, Default)]
pub struct DataReport<'a> {
    pub title: &'static str,
    /// One of each file; without any, nothing is shown.
    pub lines: &'a [Message],
}
