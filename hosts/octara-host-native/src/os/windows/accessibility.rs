//! Server-side UI Automation for the retained window tree.

mod patterns;
mod provider;
mod snapshot;

use crate::os::{PlatformEvent, PlatformSender};
use octara::{HostReply, SurfaceId, runtime::AppRuntime};
use octara_core::model::{
    interaction::semantic::SemanticAction,
    scene::geometry::{Point, Rect},
    scene::identity::{FrameStamp, TreeId},
};
use octara_pipeline::SceneProjector;
use snapshot::{Element, Node, Snapshot};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, Weak},
};
use windows::{
    Win32::{
        Foundation::{HWND as UiaHwnd, LPARAM as UiaLparam, WPARAM as UiaWparam},
        UI::Accessibility::{
            IRawElementProviderSimple, StructureChangeType_ChildrenInvalidated, UIA_AutomationFocusChangedEventId,
            UIA_E_ELEMENTNOTAVAILABLE, UIA_E_ELEMENTNOTENABLED, UIA_E_INVALIDOPERATION, UIA_ExpandCollapseExpandCollapseStatePropertyId,
            UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_RangeValueValuePropertyId, UIA_SelectionItemIsSelectedPropertyId,
            UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId, UiaClientsAreListening, UiaDisconnectProvider,
            UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent, UiaRaiseStructureChangedEvent, UiaRect,
            UiaReturnRawElementProvider, UiaRootObjectId,
        },
    },
    core::{Error, HRESULT, Result},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::WindowsAndMessaging::{GetClientRect, ISMEX_SEND, InSendMessageEx, IsIconic, IsWindowVisible},
};

thread_local! {
    static DISCONNECT: RefCell<Vec<Arc<provider::Provider>>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct Accessibility {
    shared: Arc<Shared>,
    root: Arc<provider::Provider>,
    exposed: Cell<bool>,
}

impl Accessibility {
    pub(super) fn new(window: SurfaceId, sender: PlatformSender, title: &str) -> Self {
        let shared = Arc::new(Shared {
            window,
            sender,
            state: Mutex::new(State {
                hwnd: None,
                placement: None,
                active: false,
                enabled: true,
                reported_focus: None,
                revision: None,
                snapshot: Snapshot::empty(title.into()),
                providers: HashMap::new(),
            }),
        });
        let root = Arc::new(provider::Provider::new(shared.clone(), Element::Root));
        if let Ok(mut state) = shared.state.lock() {
            state.providers.insert(Element::Root, Arc::downgrade(&root));
        }
        Self { shared, root, exposed: Cell::new(false) }
    }

    pub(super) fn attach(&self, hwnd: HWND) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.hwnd = Some(hwnd as usize);
        }
    }

    pub(super) fn place(&self, hwnd: HWND, scale: f32) {
        let placement = Placement::read(hwnd, scale);
        if let Ok(mut state) = self.shared.live()
            && state.hwnd == Some(hwnd as usize)
        {
            state.placement = placement;
        }
    }

    pub(super) fn enabled(&self, enabled: bool) {
        if let Ok(mut state) = self.shared.live() {
            state.enabled = enabled;
        }
    }

    pub(super) fn focused(&self, active: bool) {
        if let Ok(mut state) = self.shared.live() {
            state.active = active;
        }
    }

    pub(super) fn get_object(&self, hwnd: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if l as i32 != UiaRootObjectId {
            return None;
        }
        if self.shared.live().is_err() {
            return Some(0);
        }
        self.exposed.set(true);
        // SAFETY: This is the root provider for this HWND, retained through the synchronous call.
        let result = unsafe { UiaReturnRawElementProvider(UiaHwnd(hwnd), UiaWparam(w), UiaLparam(l), &self.root.simple()) };
        self.shared.sender.send_event(PlatformEvent::UserWake);
        Some(result.0)
    }

    pub(super) fn publish(&self, runtime: &mut AppRuntime) {
        let Some(window) = runtime.surface(self.shared.window) else { return };
        let frame = window.host_engine::<SceneProjector>().and_then(SceneProjector::submitted).map(|(stamp, _)| stamp);
        let revision = (window.tree().id(), window.observation_revision(), frame);
        {
            let Ok(mut state) = self.shared.live() else { return };
            if state.revision == Some(revision) {
                let focus = state.take_focus_change();
                drop(state);
                self.announce_focus(focus);
                return;
            }
        }
        let Some(snapshot) = runtime.semantic_snapshot(self.shared.window) else { return };
        let Some(window) = runtime.surface(self.shared.window) else { return };
        let next = snapshot::project(window, snapshot, window.presentation().title.to_string());
        let Ok(mut state) = self.shared.live() else { return };
        state.revision = Some(revision);
        let old = std::mem::replace(&mut state.snapshot, next);
        let shape_changed = !state.snapshot.same_structure(&old);
        let mut removed = Vec::new();
        let State { providers, snapshot, .. } = &mut *state;
        providers.retain(|id, weak| {
            if !snapshot.nodes.contains_key(id) {
                removed.extend(weak.upgrade());
                false
            } else {
                weak.strong_count() != 0
            }
        });
        let focus = state.take_focus_change();
        drop(state);
        defer_disconnect(removed);

        // SAFETY: Query only whether UIA has subscribers. Provider calls below hold no tree locks.
        if self.exposed.get() && unsafe { UiaClientsAreListening() }.as_bool() {
            if shape_changed {
                // SAFETY: The fragment root is live, and invalidation needs no child runtime ID.
                let _ = unsafe {
                    UiaRaiseStructureChangedEvent(&self.root.simple(), StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0)
                };
            }
            self.announce_focused_provider(focus);
            self.changed_properties(&old);
        }
    }

    fn announce_focus(&self, focus: Option<Element>) {
        if self.exposed.get() && focus.is_some() && unsafe { UiaClientsAreListening() }.as_bool() {
            self.announce_focused_provider(focus);
        }
    }

    fn announce_focused_provider(&self, focus: Option<Element>) {
        if let Some(focus) = focus.and_then(|focus| self.shared.provider(focus).ok()) {
            // SAFETY: We retain the focused provider through event delivery.
            let _ = unsafe { UiaRaiseAutomationEvent(&focus.simple(), UIA_AutomationFocusChangedEventId) };
        }
    }

    fn changed_properties(&self, old: &Snapshot) {
        let Ok(state) = self.shared.live() else { return };
        let updates: Vec<_> = state
            .providers
            .iter()
            .filter_map(|(id, weak)| {
                let old = old.nodes.get(id)?;
                let new = state.snapshot.nodes.get(id)?;
                Some((weak.upgrade()?, old.clone(), new.clone()))
            })
            .collect();
        drop(state);
        for (provider, old, new) in updates {
            let simple = provider.simple();
            let announce = |id, old, new| {
                // SAFETY: The provider and both VARIANT values remain live for the synchronous raise.
                let _ = unsafe { UiaRaiseAutomationPropertyChangedEvent(&simple, id, &old, &new) };
            };
            if old.enabled != new.enabled {
                announce(UIA_IsEnabledPropertyId, old.enabled.into(), new.enabled.into());
            }
            if old.name != new.name {
                announce(UIA_NamePropertyId, old.name.as_str().into(), new.name.as_str().into());
            }
            if !new.password
                && let (Some(old), Some(new)) = (&old.value, &new.value)
                && old != new
            {
                announce(UIA_ValueValuePropertyId, old.as_str().into(), new.as_str().into());
            }
            if let (Some(old), Some(new)) = (old.checked, new.checked)
                && old != new
            {
                announce(UIA_ToggleToggleStatePropertyId, provider::checked(old).0.into(), provider::checked(new).0.into());
            }
            if let (Some(old), Some(new)) = (old.range.and_then(|r| r.value), new.range.and_then(|r| r.value))
                && old != new
            {
                announce(UIA_RangeValueValuePropertyId, old.into(), new.into());
            }

            if let (Some(old), Some(new)) = (old.selected, new.selected)
                && old != new
            {
                announce(UIA_SelectionItemIsSelectedPropertyId, old.into(), new.into());
            }
            if let (Some(old), Some(new)) = (old.expanded, new.expanded)
                && old != new
            {
                announce(UIA_ExpandCollapseExpandCollapseStatePropertyId, i32::from(old).into(), i32::from(new).into());
            }
        }
    }

    pub(super) fn retire(&self) {
        if let Ok(mut state) = self.shared.state.lock()
            && state.hwnd.take().is_some()
        {
            state.placement = None;
            state.active = false;
            state.snapshot = Snapshot::empty(String::new());
            let removed: Vec<_> = state.providers.drain().filter_map(|(_, provider)| provider.upgrade()).collect();
            drop(state);
            defer_disconnect(removed);
        }
    }

    pub(super) fn destroyed(&self, hwnd: HWND) {
        self.retire();
        if self.exposed.replace(false) {
            // SAFETY: The documented zero/null signal drops UIA's raised-event map for this HWND.
            unsafe { UiaReturnRawElementProvider(UiaHwnd(hwnd), UiaWparam(0), UiaLparam(0), None::<&IRawElementProviderSimple>) };
        }
    }
}

fn defer_disconnect(removed: Vec<Arc<provider::Provider>>) {
    if !removed.is_empty() {
        DISCONNECT.with_borrow_mut(|pending| pending.extend(removed));
    }
}

pub(super) fn flush_disconnects() {
    // SAFETY: A provider disconnect can call out through COM, which is forbidden during SendMessage.
    if unsafe { InSendMessageEx(std::ptr::null()) } & ISMEX_SEND != 0 {
        return;
    }
    for provider in DISCONNECT.take() {
        // SAFETY: The provider was removed from the tree first, so reentrant queries reject it.
        let _ = unsafe { UiaDisconnectProvider(&provider.simple()) };
    }
}

pub(super) struct Shared {
    window: SurfaceId,
    sender: PlatformSender,
    state: Mutex<State>,
}

impl Shared {
    fn live(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.state.lock().map_err(|_| unavailable())?;
        if state.hwnd.is_none() {
            return Err(unavailable());
        }
        Ok(state)
    }

    fn provider(self: &Arc<Self>, id: Element) -> Result<Arc<provider::Provider>> {
        let mut state = self.live()?;
        state.node(id)?;
        if let Some(provider) = state.providers.get(&id).and_then(Weak::upgrade) {
            return Ok(provider);
        }
        let provider = Arc::new(provider::Provider::new(self.clone(), id));
        state.providers.insert(id, Arc::downgrade(&provider));
        Ok(provider)
    }

    fn node(&self, id: Element) -> Result<Arc<Node>> {
        self.live()?.node(id).cloned()
    }

    fn action(&self, id: Element, action: SemanticAction) -> Result<()> {
        let state = self.live()?;
        if !state.enabled || !state.node(id)?.enabled {
            return Err(disabled());
        }
        drop(state);
        let Element::Node(target) = id else { return Err(unsupported()) };
        self.send(HostReply::SemanticAction { target, action });
        Ok(())
    }

    fn send(&self, reply: HostReply) {
        // TargetGuard and SurfaceId are revalidated by the shell on the UI thread.
        self.sender.send_event(PlatformEvent::HostReply { window: self.window, reply });
    }
}

struct State {
    hwnd: Option<usize>,
    placement: Option<Placement>,
    active: bool,
    enabled: bool,
    reported_focus: Option<Element>,
    revision: Option<(TreeId, u64, Option<FrameStamp>)>,
    snapshot: Snapshot,
    providers: HashMap<Element, Weak<provider::Provider>>,
}

impl State {
    fn node(&self, id: Element) -> Result<&Arc<Node>> {
        self.snapshot.nodes.get(&id).ok_or_else(unavailable)
    }

    fn focus(&self) -> Option<Element> {
        self.active.then(|| self.snapshot.focus.unwrap_or(Element::Root))
    }

    fn take_focus_change(&mut self) -> Option<Element> {
        let focus = self.focus();
        (focus != std::mem::replace(&mut self.reported_focus, focus)).then_some(focus).flatten()
    }

    fn bounds(&self, id: Element) -> Result<UiaRect> {
        let node = self.node(id)?;
        let bounds = self.placement.and_then(|placement| {
            if id == Element::Root { Some(placement.client) } else { node.bounds.map(|bounds| placement.project(bounds)) }
        });
        Ok(bounds.map_or_else(UiaRect::default, |rect| UiaRect {
            left: f64::from(rect.x),
            top: f64::from(rect.y),
            width: f64::from(rect.w),
            height: f64::from(rect.h),
        }))
    }
}

#[derive(Clone, Copy)]
struct Placement {
    client: Rect,
    scale: f32,
}

impl Placement {
    fn read(hwnd: HWND, scale: f32) -> Option<Self> {
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        // SAFETY: Both writable structures are filled by USER32 for this live HWND on its owning thread.
        let present = unsafe {
            IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && GetClientRect(hwnd, &mut rect) != 0
                && ClientToScreen(hwnd, &mut origin) != 0
        };
        (present && scale.is_finite() && scale > 0.0).then_some(Self {
            client: Rect::new(origin.x as f32, origin.y as f32, (rect.right - rect.left) as f32, (rect.bottom - rect.top) as f32),
            scale,
        })
    }

    fn project(self, rect: Rect) -> Rect {
        Rect::new(self.client.x + rect.x * self.scale, self.client.y + rect.y * self.scale, rect.w * self.scale, rect.h * self.scale)
            .intersect(&self.client)
    }

    fn point(self, x: f64, y: f64) -> Option<Point> {
        let point = Point::new(x as f32, y as f32);
        self.client.contains(point).then(|| Point::new((point.x - self.client.x) / self.scale, (point.y - self.client.y) / self.scale))
    }
}

fn unavailable() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn disabled() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32))
}

fn unsupported() -> Error {
    Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32))
}
