//! Data transferred through the system clipboard.

use serde::{Deserialize, Serialize};
use std::{fmt, path::PathBuf};

/// Data read from or written to the system clipboard. Debug formatting omits private contents.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardItem {
    Text(String),
    Image { media_type: String, bytes: Vec<u8> },
    Files(Vec<PathBuf>),
}

impl fmt::Debug for ClipboardItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Self::Text(_) => "Text",
            Self::Image { .. } => "Image",
            Self::Files(_) => "Files",
        };
        f.debug_tuple(kind).field(&"<redacted>").finish()
    }
}

bitflags::bitflags! {
    /// Clipboard formats a caller accepts.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct ClipboardKinds: u8 {
        const TEXT = 1 << 0;
        const IMAGE = 1 << 1;
        const FILES = 1 << 2;
    }
}
