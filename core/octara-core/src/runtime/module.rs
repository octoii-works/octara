//! Explicit application modules, in-process calls and platform view factories.

mod dispatch;
mod effects;
mod hooks;
mod typed_views;
mod views;
mod work;
mod worker;

pub use crate::model::surface::effect::*;
pub use crate::model::surface::host::capabilities::HostSurfaceKind;
pub use crate::model::surface::module::{
    CallTicket, CloneHostEffectOutput, HostEffectCall, HostEffectExecution, HostLifecycleEvent, ModuleCall, ModuleError, ModuleId,
    PermissionStatus, RemotePushRegistration, SubscriptionId,
};
pub use crate::model::surface::resource::ResourceRef;
pub use crate::runtime::task::WorkerQos;
pub use dispatch::ModuleDispatcher;
pub(crate) use effects::SurfaceActionCall;
pub use hooks::{HostLifecycleHook, HostLifecyclePriority};
pub use typed_views::*;
pub use views::*;
pub(crate) use work::{ModuleWork, PendingUrl};

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use crate::model::scene::identity::SurfaceId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::runtime::{BuildCx, WriteCx};

impl ModuleCall for crate::model::theme::HapticToken {
    const MODULE: ModuleId = ModuleId("octara.haptics");
    const METHOD: &'static str = "play-token";
    type Output = ();
}

/// A typed event broadcast to subscriptions in live scopes.
pub trait ModuleEvent: Clone + 'static {
    const MODULE: ModuleId;
    const EVENT: &'static str;
    const SENSITIVE: bool = false;

    fn inspect_payload(&self) -> Option<Value> {
        None
    }
}

/// Module and lifecycle callbacks run on the application thread. Standalone
/// blocking handlers can be registered with [`ModuleInstallCx::register_worker`].
pub trait OctaraModule: 'static {
    fn id(&self) -> ModuleId;

    fn install(&mut self, _cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        Ok(())
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>);

    fn cancel(&mut self, _ticket: CallTicket) {}

    fn on_lifecycle(&mut self, _event: &HostLifecycleEvent, _cx: &mut ModuleLifecycleCx<'_>) {}

    fn lifecycle_hooks(&mut self) -> Vec<Box<dyn HostLifecycleHook>> {
        Vec::new()
    }

    fn shutdown(&mut self) {}
}

type ValidateOutput = Box<dyn Fn(&dyn Any) -> bool>;

type ErasedResult = Result<Box<dyn Any>, ModuleError>;
type Stub = Box<dyn FnMut(Box<dyn Any>) -> ErasedResult>;
type Observe = Box<dyn FnMut(ModuleObservation)>;

/// Installed modules and factories, owned by one application's UI thread.
#[derive(Default)]
pub struct ModuleRegistry {
    modules: BTreeMap<ModuleId, Box<dyn OctaraModule>>,
    stubs: HashMap<TypeId, Stub>,
    workers: HashMap<TypeId, worker::WorkerHandler>,
    cached_outputs: HashMap<TypeId, Box<dyn Any>>,
    pub(crate) views: NativeViewRegistry,
    observer: Option<Observe>,
    host: Option<HostSurfaceKind>,
    native_surfaces: BTreeMap<SurfaceId, RawNativeSurface>,
    pending: BTreeMap<CallTicket, work::PendingCall>,
    lifecycle_hooks: hooks::HostLifecycleHooks,
    staged_effects: Vec<HostEffect>,
    published_effects: Vec<HostEffect>,
}

impl ModuleRegistry {
    fn host_kind(&self) -> HostSurfaceKind {
        self.host.unwrap_or(HostSurfaceKind::Headless)
    }
}

pub struct ModuleInstallCx<'a> {
    build: BuildCx<'a>,
    module: ModuleId,
    workers: &'a mut HashMap<TypeId, worker::WorkerHandler>,
    native_views: &'a mut NativeViewRegistry,
    host: HostSurfaceKind,
    dispatcher: ModuleDispatcher,
}

impl<'a> ModuleInstallCx<'a> {
    pub fn build(&mut self) -> &mut BuildCx<'a> {
        &mut self.build
    }

    pub fn native_views(&mut self) -> &mut NativeViewRegistry {
        self.native_views
    }

    pub fn host_kind(&self) -> HostSurfaceKind {
        self.host
    }

    pub fn dispatcher(&self) -> ModuleDispatcher {
        self.dispatcher.clone()
    }
}

pub struct ModuleCallCx<'a> {
    call: CallMetadata,
    anchor: Option<SurfaceAnchor>,
    host_effects: &'a mut Vec<HostEffect>,
    host_effect: &'a mut Option<SurfaceAnchor>,
    validate: &'a mut Option<ValidateOutput>,
    reply: &'a mut Option<ErasedResult>,
    dispatcher: ModuleDispatcher,
    host: HostSurfaceKind,
    window: Option<SurfaceId>,
    native_surface: Option<RawNativeSurface>,
    ticket: CallTicket,
    scope: crate::runtime::ScopeId,
    caller: Option<std::sync::Weak<()>>,
    tasks: &'a crate::runtime::task::TaskSpawner,
    task: &'a mut Option<crate::runtime::task::TaskId>,
}

impl ModuleCallCx<'_> {
    pub fn anchor(&self) -> Option<SurfaceAnchor> {
        self.anchor
    }

    pub fn downcast<C: ModuleCall>(&self, request: Box<dyn Any>) -> Result<C, ModuleError> {
        request.downcast::<C>().map(|request| *request).map_err(|_| type_mismatch())
    }

    /// Reply synchronously on the UI thread, including with non-Send output.
    pub fn reply<C: ModuleCall>(&mut self, result: Result<C::Output, ModuleError>) -> Result<(), ModuleError> {
        if self.call.id != TypeId::of::<C>() {
            return Err(type_mismatch());
        }
        self.reply_erased(result.map(|value| Box::new(value) as Box<dyn Any>))
    }

    /// Reply with an error for an unrecognized call or return a dynamically typed output.
    pub fn reply_erased(&mut self, result: Result<Box<dyn Any>, ModuleError>) -> Result<(), ModuleError> {
        if self.reply.is_some() || self.task.is_some() {
            return Err(ModuleError::Busy);
        }
        *self.reply = Some(result);
        Ok(())
    }

    pub fn dispatcher(&self) -> ModuleDispatcher {
        self.dispatcher.clone()
    }

    pub fn host_kind(&self) -> HostSurfaceKind {
        self.host
    }

    pub fn window(&self) -> Option<SurfaceId> {
        self.window
    }

    /// The host surface associated with the scope that initiated the request.
    pub fn surface(&self) -> Option<HostSurface<'_>> {
        let surface = HostSurface::new(self.host, Some(self.window?));
        // SAFETY: The host registered the handles for the live window. The
        // returned surface borrows the call context on the UI thread.
        Some(self.native_surface.map_or(surface, |raw| unsafe { surface.with_raw_native(raw) }))
    }

    pub fn method(&self) -> &'static str {
        self.call.name
    }

    /// The app's elapsed time, including the virtual clock used by headless tests.
    pub fn now(&self) -> Duration {
        self.tasks.now()
    }
}

pub struct ModuleLifecycleCx<'a> {
    write: WriteCx<'a>,
    dispatcher: ModuleDispatcher,
    host: HostSurfaceKind,
}

impl<'a> ModuleLifecycleCx<'a> {
    pub fn write(&mut self) -> &mut WriteCx<'a> {
        &mut self.write
    }

    pub fn dispatcher(&self) -> ModuleDispatcher {
        self.dispatcher.clone()
    }

    pub fn host_kind(&self) -> HostSurfaceKind {
        self.host
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleObservationKind {
    Call,
    Reply,
    Event,
    NativeCommand,
    NativeEvent,
}

/// An optional, privacy-filtered summary. This is observation data, not a wire
/// representation of an in-process call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleObservation {
    pub at: Duration,
    pub kind: ModuleObservationKind,
    pub module: String,
    pub name: String,
    pub ticket: Option<CallTicket>,
    pub payload: Option<Value>,
}

type Inspect = fn(&dyn Any) -> Option<Value>;
type CloneOutput = fn(&dyn Any) -> Box<dyn Any>;

#[derive(Clone, Copy)]
struct CallMetadata {
    id: TypeId,
    output: TypeId,
    module: ModuleId,
    name: &'static str,
    sensitive: bool,
    execution: HostEffectExecution,
    clone_output: Option<CloneOutput>,
    args: Inspect,
    inspect_output: Inspect,
}

impl CallMetadata {
    fn of<C: ModuleCall>() -> Self {
        Self {
            id: TypeId::of::<C>(),
            output: TypeId::of::<C::Output>(),
            module: C::MODULE,
            name: C::METHOD,
            sensitive: C::SENSITIVE,
            execution: C::EXECUTION,
            clone_output: C::CACHE_OUTPUT.is_some().then_some(|value| {
                let clone = C::CACHE_OUTPUT.expect("cache output copier");
                let value = value.downcast_ref::<C::Output>().expect("validated cache output type");
                Box::new(clone(value))
            }),
            args: |value| value.downcast_ref::<C>().and_then(C::inspect_args),
            inspect_output: |value| value.downcast_ref::<C::Output>().and_then(C::inspect_output),
        }
    }
}

#[derive(Clone, Copy)]
struct EventMetadata {
    id: TypeId,
    module: ModuleId,
    name: &'static str,
    sensitive: bool,
    inspect: Inspect,
}

impl EventMetadata {
    fn of<E: ModuleEvent>() -> Self {
        Self {
            id: TypeId::of::<E>(),
            module: E::MODULE,
            name: E::EVENT,
            sensitive: E::SENSITIVE,
            inspect: |value| value.downcast_ref::<E>().and_then(E::inspect_payload),
        }
    }
}

fn type_mismatch() -> ModuleError {
    ModuleError::InvalidArgs("module call type does not match its ticket".into())
}
