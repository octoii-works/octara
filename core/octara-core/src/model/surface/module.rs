//! Platform-independent values for Octara modules and host lifecycle events.

pub use super::effect::SurfaceAnchor;
use crate::model::scene::identity::SurfaceId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt, path::PathBuf};

/// An identifier declared by a module, such as `octara.webview`.
///
/// Deserialization borrows from static input. For dynamic input, decode a
/// string and resolve it against the application's registered module IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ModuleId(pub &'static str);

/// Where the runtime starts an effect's handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostEffectExecution {
    /// Dispatch through the module's regular application-thread handler.
    #[default]
    Main,
    /// Dispatch through a registered worker handler using the app's task pool.
    WorkerPool,
}

/// Copies a typed response into or out of the host effect cache.
pub type CloneHostEffectOutput<T> = fn(&T) -> T;

/// A typed call implemented by a module. Delivery remains in-process. Inspection
/// summaries are optional and are evaluated only when tracing is enabled.
pub trait ModuleCall: 'static {
    const MODULE: ModuleId;
    const METHOD: &'static str;
    const SENSITIVE: bool = false;
    const EXECUTION: HostEffectExecution = HostEffectExecution::Main;
    type Output: 'static;

    /// Supplies an owned copy of the first successful result accepted for a live
    /// caller. The runtime retains it by request type until shutdown. Use only
    /// for values independent of arguments, caller scope, and surface. Concurrent
    /// misses can run independently.
    const CACHE_OUTPUT: Option<CloneHostEffectOutput<Self::Output>> = None;

    fn anchor(&self) -> Option<SurfaceAnchor> {
        None
    }

    fn inspect_args(&self) -> Option<Value> {
        None
    }

    fn inspect_output(_value: &Self::Output) -> Option<Value> {
        None
    }
}

/// A module call declared as a host effect with explicit execution metadata.
pub trait HostEffectCall: ModuleCall {}

/// Identifies a pending module call within an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CallTicket(pub u64);

/// Identifies a module event subscription within an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SubscriptionId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    Restricted,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleError {
    Unavailable,
    PermissionDenied,
    ActivationRequired,
    Busy,
    Cancelled,
    InvalidArgs(String),
    Failed(String),
}

impl fmt::Display for ModuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("module is unavailable"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::ActivationRequired => f.write_str("a user gesture is required"),
            Self::Busy => f.write_str("module is busy"),
            Self::Cancelled => f.write_str("module call cancelled"),
            Self::InvalidArgs(message) => write!(f, "invalid module arguments: {message}"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ModuleError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostLifecycleEvent {
    WillLaunch,
    #[serde(skip)]
    OpenUrl(crate::model::surface::system::UrlPayload),
    ContinueUserActivity {
        activity_type: String,
    },
    SceneWillConnect,
    SceneDidDisconnect,
    /// The OS reported that the user took a screenshot.
    ScreenshotTaken,
    MemoryPressure(crate::model::inspect::memory::MemoryPressure),
    AppLaunched {
        files: Vec<PathBuf>,
    },
    AppForeground,
    AppBackground,
    OpenFiles(Vec<PathBuf>),
    DockReopen {
        has_visible_windows: bool,
    },
    WindowAttached {
        window: SurfaceId,
    },
    /// The first frame accepted by the native surface has finished GPU work.
    FirstFramePresented {
        window: SurfaceId,
    },
    WindowDetached {
        window: SurfaceId,
    },
    /// In-process platform callback carrying a private registration credential.
    #[serde(skip)]
    PushTokenReceived(RemotePushRegistration),
    WillTerminate,
}

#[derive(Clone, PartialEq, Eq)]
pub enum RemotePushRegistration {
    Token(Vec<u8>),
    Failed,
}

impl fmt::Debug for RemotePushRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(_) => f.write_str("Token(<redacted>)"),
            Self::Failed => f.write_str("Failed"),
        }
    }
}
