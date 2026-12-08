//! Window-scoped requests for platform operations.

use crate::model::surface::clipboard::{ClipboardItem, ClipboardKinds};
use crate::model::surface::print::{PrintDocument, PrintOutcome};
use serde::{Deserialize, Serialize};
use std::fmt;

/// An operation requested from the host. A clipboard write offers one batch of items.
/// Recorders must omit private transfer data.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformService {
    ReadClipboard { accept: ClipboardKinds },
    WriteClipboard { items: Vec<ClipboardItem> },
    Print { document: PrintDocument },
}

impl fmt::Debug for PlatformService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadClipboard { accept } => f.debug_struct("ReadClipboard").field("accept", accept).finish(),
            Self::WriteClipboard { .. } => f.debug_struct("WriteClipboard").field("items", &"<redacted>").finish(),
            Self::Print { document } => f.debug_struct("Print").field("document", document).finish(),
        }
    }
}

/// Terminal result of a host request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostOutcome {
    Clipboard(Vec<ClipboardItem>),
    ClipboardWritten,
    ClipboardSentOsc52,
    Print(PrintOutcome),
    Error(HostError),
}

impl HostOutcome {
    /// The first text representation returned by a clipboard read.
    pub fn clipboard_text(&self) -> Option<&str> {
        let Self::Clipboard(items) = self else { return None };
        items.iter().find_map(|item| match item {
            ClipboardItem::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostError {
    Unavailable,
    ActivationRequired,
    Denied,
    Busy,
    Cancelled,
    Failed,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("Unavailable in this host"),
            Self::ActivationRequired => f.write_str("A user gesture is required"),
            Self::Denied => f.write_str("Permission denied"),
            Self::Busy => f.write_str("The host is already serving a request"),
            Self::Cancelled => f.write_str("Request cancelled"),
            Self::Failed => f.write_str("The host could not complete the request"),
        }
    }
}

impl std::error::Error for HostError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_write_serializes_the_union_and_redacts_debug() {
        let request = PlatformService::WriteClipboard {
            items: vec![
                ClipboardItem::Text("private text".into()),
                ClipboardItem::Image { media_type: "image/png".into(), bytes: vec![17, 23, 42] },
                ClipboardItem::Files(vec!["/private/file".into()]),
            ],
        };
        let wire = serde_json::to_value(&request).unwrap();
        assert_eq!(wire["write_clipboard"]["items"].as_array().unwrap().len(), 3);
        assert_eq!(serde_json::from_value::<PlatformService>(wire).unwrap(), request);
        assert_eq!(format!("{request:?}"), "WriteClipboard { items: \"<redacted>\" }");
    }

    #[test]
    fn clipboard_text_preserves_payload_types() {
        let images = vec![ClipboardItem::Image { media_type: "image/jpeg".into(), bytes: vec![1, 2, 3] }];
        assert_eq!(HostOutcome::Clipboard(images.clone()).clipboard_text(), None);
        let contents = HostOutcome::Clipboard([images, vec![ClipboardItem::Text("text".into())]].concat());
        assert_eq!(contents.clipboard_text(), Some("text"));
    }
}
