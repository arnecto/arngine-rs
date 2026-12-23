//! What became of a file, for whoever shows it.

/// A line for the panels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}
