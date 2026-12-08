//! Platform print jobs and outcomes.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Plain-text content and the job name shown in the platform print dialog.
/// Debug formatting omits both fields.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintDocument {
    pub title: String,
    pub text: String,
}

impl PrintDocument {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self { title: title.into(), text: text.into() }
    }
}

impl fmt::Debug for PrintDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PrintDocument").field(&"<redacted>").finish()
    }
}

/// What the platform could report about a request to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintOutcome {
    Submitted,
    Dismissed,
    /// The dialog was requested by a browser that cannot report its result.
    DialogOpened,
}
