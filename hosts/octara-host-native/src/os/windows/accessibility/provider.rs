//! The fragment interfaces have nullable COM outputs. The generated server traits
//! return non-null Rust interface values, so these three vtables write their ABI
//! outputs directly, including successful null navigation and pattern lookups.

use super::{Element, Node, Shared, disabled, patterns, unavailable, unsupported};
use octara::{HostReply, prelude::Checked};
use std::{
    ffi::c_void,
    mem::{ManuallyDrop, offset_of},
    ptr,
    sync::Arc,
};
use windows::{
    Win32::UI::Accessibility as uia,
    Win32::{
        Foundation::{E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HWND, S_OK},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayAccessData, SafeArrayCreateVector, SafeArrayDestroy, SafeArrayUnaccessData},
            Variant::{VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_I4, VT_R8},
        },
        UI::Accessibility::*,
    },
    core::{Error, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Result},
};

#[repr(C)]
pub(super) struct Provider {
    simple: &'static IRawElementProviderSimple_Vtbl,
    fragment: &'static IRawElementProviderFragment_Vtbl,
    root: &'static IRawElementProviderFragmentRoot_Vtbl,
    pub shared: Arc<Shared>,
    pub id: Element,
}

const SIMPLE: usize = offset_of!(Provider, simple);
const FRAGMENT: usize = offset_of!(Provider, fragment);
const ROOT: usize = offset_of!(Provider, root);

impl Provider {
    pub(super) fn new(shared: Arc<Shared>, id: Element) -> Self {
        Self { simple: &SIMPLE_VTABLE, fragment: &FRAGMENT_VTABLE, root: &ROOT_VTABLE, shared, id }
    }

    pub(super) fn simple(self: &Arc<Self>) -> IRawElementProviderSimple {
        // SAFETY: SIMPLE points to the COM vtable slot in this retained allocation.
        unsafe { IRawElementProviderSimple::from_raw(self.interface(SIMPLE)) }
    }

    fn interface(self: &Arc<Self>, offset: usize) -> *mut c_void {
        Arc::into_raw(self.clone()).cast::<u8>().wrapping_add(offset).cast_mut().cast()
    }

    fn retained(&self) -> Arc<Self> {
        // SAFETY: All providers are allocated by Arc and kept alive by the caller's COM reference.
        unsafe {
            Arc::increment_strong_count(self);
            Arc::from_raw(self)
        }
    }

    pub(super) fn node(&self) -> Result<Arc<Node>> {
        self.shared.node(self.id)
    }
}

const SIMPLE_VTABLE: IRawElementProviderSimple_Vtbl = IRawElementProviderSimple_Vtbl {
    base__: unknown::<SIMPLE>(),
    ProviderOptions: options,
    GetPatternProvider: pattern,
    GetPropertyValue: property,
    HostRawElementProvider: host_provider,
};

const FRAGMENT_VTABLE: IRawElementProviderFragment_Vtbl = IRawElementProviderFragment_Vtbl {
    base__: unknown::<FRAGMENT>(),
    Navigate: navigate,
    GetRuntimeId: runtime_id,
    BoundingRectangle: bounds,
    GetEmbeddedFragmentRoots: embedded,
    SetFocus: set_focus,
    FragmentRoot: fragment_root,
};

const ROOT_VTABLE: IRawElementProviderFragmentRoot_Vtbl =
    IRawElementProviderFragmentRoot_Vtbl { base__: unknown::<ROOT>(), ElementProviderFromPoint: from_point, GetFocus: get_focus };

const fn unknown<const OFFSET: usize>() -> IUnknown_Vtbl {
    IUnknown_Vtbl { QueryInterface: query::<OFFSET>, AddRef: add_ref::<OFFSET>, Release: release::<OFFSET> }
}

// A COM pointer points at its Provider's vtable slot. The caller's COM reference
// keeps the allocation alive through each ABI method.
unsafe fn provider<'a, const OFFSET: usize>(this: *mut c_void) -> &'a Provider {
    unsafe { &*this.cast::<u8>().sub(OFFSET).cast::<Provider>() }
}

unsafe extern "system" fn query<const OFFSET: usize>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: Both pointers are part of the COM QueryInterface contract.
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    let this = unsafe { provider::<OFFSET>(this) };
    let iid = unsafe { *iid };
    let offset = match iid {
        IUnknown::IID | IRawElementProviderSimple::IID => SIMPLE,
        IRawElementProviderFragment::IID => FRAGMENT,
        IRawElementProviderFragmentRoot::IID if this.id == Element::Root => ROOT,
        _ => return E_NOINTERFACE,
    };
    unsafe { out.write(this.retained().interface(offset)) };
    S_OK
}

unsafe extern "system" fn add_ref<const OFFSET: usize>(this: *mut c_void) -> u32 {
    let arc = unsafe { provider::<OFFSET>(this) }.retained();
    let count = Arc::strong_count(&arc) as u32;
    let _ = Arc::into_raw(arc);
    count
}

unsafe extern "system" fn release<const OFFSET: usize>(this: *mut c_void) -> u32 {
    // SAFETY: This Release consumes exactly the caller's reference to this allocation.
    let arc = unsafe { Arc::from_raw(this.cast::<u8>().sub(OFFSET).cast::<Provider>()) };
    let count = Arc::strong_count(&arc).saturating_sub(1) as u32;
    drop(arc);
    count
}

/// Every ABI result initializes the output, including unavailable elements.
unsafe fn output<T: Default>(out: *mut T, result: Result<T>) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    match result {
        Ok(value) => {
            unsafe { out.write(value) };
            S_OK
        }
        Err(error) => {
            unsafe { out.write(T::default()) };
            error.code()
        }
    }
}

unsafe extern "system" fn options(this: *mut c_void, out: *mut ProviderOptions) -> HRESULT {
    let this = unsafe { provider::<SIMPLE>(this) };
    unsafe { output(out, this.node().map(|_| ProviderOptions_ServerSideProvider)) }
}

unsafe extern "system" fn pattern(this: *mut c_void, id: UIA_PATTERN_ID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<SIMPLE>(this) };
    let result = patterns::get(this.retained(), id).map(|item| item.map_or(ptr::null_mut(), Interface::into_raw));
    unsafe { output(out, result) }
}

unsafe extern "system" fn property(this: *mut c_void, id: UIA_PROPERTY_ID, out: *mut VARIANT) -> HRESULT {
    let this = unsafe { provider::<SIMPLE>(this) };
    unsafe { output(out, property_value(this, id)) }
}

fn property_value(this: &Provider, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
    let state = this.shared.live()?;
    let node = state.node(this.id)?;
    let value = match id {
        uia::UIA_ControlTypePropertyId => node.control.0.into(),
        uia::UIA_NamePropertyId => node.name.as_str().into(),
        uia::UIA_AutomationIdPropertyId => node.automation_id.as_deref().map_or_else(VARIANT::default, Into::into),
        uia::UIA_HelpTextPropertyId => node.help.as_deref().map_or_else(VARIANT::default, Into::into),
        uia::UIA_FrameworkIdPropertyId => "Octara".into(),
        uia::UIA_IsEnabledPropertyId => (state.enabled && node.enabled).into(),
        uia::UIA_IsKeyboardFocusablePropertyId => (state.enabled && node.focusable).into(),
        uia::UIA_HasKeyboardFocusPropertyId => (state.focus() == Some(this.id)).into(),
        uia::UIA_IsPasswordPropertyId => node.password.into(),
        uia::UIA_IsControlElementPropertyId | uia::UIA_IsContentElementPropertyId => true.into(),
        uia::UIA_IsOffscreenPropertyId => {
            let rect = state.bounds(this.id)?;
            (rect.width <= 0.0 || rect.height <= 0.0).into()
        }
        uia::UIA_BoundingRectanglePropertyId => {
            let rect = state.bounds(this.id)?;
            return rectangle_variant(rect);
        }
        uia::UIA_NativeWindowHandlePropertyId if this.id == Element::Root => (state.hwnd.unwrap_or(0) as i32).into(),
        uia::UIA_ValueValuePropertyId if !node.password => node.value.as_deref().map_or_else(VARIANT::default, Into::into),
        uia::UIA_ValueIsReadOnlyPropertyId if !node.password && node.value.is_some() => (!node.editable).into(),
        uia::UIA_RangeValueValuePropertyId => node.range.and_then(|r| r.value).map_or_else(VARIANT::default, Into::into),
        uia::UIA_RangeValueMinimumPropertyId => node.range.map_or_else(VARIANT::default, |r| r.min.into()),
        uia::UIA_RangeValueMaximumPropertyId => node.range.map_or_else(VARIANT::default, |r| r.max.into()),
        uia::UIA_RangeValueIsReadOnlyPropertyId => (!node.set_range).into(),
        uia::UIA_ExpandCollapseExpandCollapseStatePropertyId => node.expanded.map_or_else(VARIANT::default, |expanded| {
            if expanded { ExpandCollapseState_Expanded.0.into() } else { ExpandCollapseState_Collapsed.0.into() }
        }),
        uia::UIA_ToggleToggleStatePropertyId => node.checked.map_or_else(VARIANT::default, |value| checked(value).0.into()),
        uia::UIA_SelectionItemIsSelectedPropertyId => node.selected.map_or_else(VARIANT::default, Into::into),
        uia::UIA_IsInvokePatternAvailablePropertyId => patterns::supports(node, UIA_InvokePatternId).into(),
        uia::UIA_IsValuePatternAvailablePropertyId => patterns::supports(node, UIA_ValuePatternId).into(),
        uia::UIA_IsRangeValuePatternAvailablePropertyId => patterns::supports(node, UIA_RangeValuePatternId).into(),
        uia::UIA_IsTogglePatternAvailablePropertyId => patterns::supports(node, UIA_TogglePatternId).into(),
        uia::UIA_IsExpandCollapsePatternAvailablePropertyId => patterns::supports(node, UIA_ExpandCollapsePatternId).into(),
        uia::UIA_IsSelectionItemPatternAvailablePropertyId => patterns::supports(node, UIA_SelectionItemPatternId).into(),
        uia::UIA_IsSelectionPatternAvailablePropertyId => patterns::supports(node, UIA_SelectionPatternId).into(),
        uia::UIA_IsScrollItemPatternAvailablePropertyId => patterns::supports(node, UIA_ScrollItemPatternId).into(),
        _ => VARIANT::default(),
    };
    Ok(value)
}

unsafe extern "system" fn host_provider(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<SIMPLE>(this) };
    let result = (|| {
        let hwnd = this.shared.live()?.hwnd.ok_or_else(unavailable)?;
        if this.id != Element::Root {
            this.node()?;
            return Ok(ptr::null_mut());
        }
        // SAFETY: Only the root references the real HWND. Recheck after calling into UIA.
        let host = unsafe { UiaHostProviderFromHwnd(HWND(hwnd as *mut c_void)) }?;
        if this.shared.live()?.hwnd != Some(hwnd) {
            return Err(unavailable());
        }
        Ok(host.into_raw())
    })();
    unsafe { output(out, result) }
}

unsafe extern "system" fn navigate(this: *mut c_void, direction: NavigateDirection, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<FRAGMENT>(this) };
    let result = (|| {
        let target = {
            let state = this.shared.live()?;
            let node = state.node(this.id)?;
            match direction {
                uia::NavigateDirection_Parent => node.parent,
                uia::NavigateDirection_FirstChild => node.children.first().copied(),
                uia::NavigateDirection_LastChild => node.children.last().copied(),
                uia::NavigateDirection_NextSibling | uia::NavigateDirection_PreviousSibling => node.parent.and_then(|parent| {
                    let siblings = &state.snapshot.nodes.get(&parent)?.children;
                    let index = siblings.iter().position(|&id| id == this.id)?;
                    let sibling = if direction == NavigateDirection_NextSibling { index.checked_add(1)? } else { index.checked_sub(1)? };
                    siblings.get(sibling).copied()
                }),
                _ => None,
            }
        };
        fragment(this, target)
    })();
    unsafe { output(out, result) }
}

unsafe extern "system" fn runtime_id(this: *mut c_void, out: *mut *mut SAFEARRAY) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<FRAGMENT>(this) };
    let result = (|| {
        this.node()?;
        let Element::Node(guard) = this.id else { return Ok(ptr::null_mut()) };
        let Some(node) = guard.node() else { return Err(unavailable()) };
        let tree = guard.tree;
        let id = [tree.namespace[0], tree.namespace[1], tree.window, tree.generation];
        let id: Vec<_> = std::iter::once(UiaAppendRuntimeId as i32)
            .chain(id.into_iter().flat_map(|wide| [wide as i32, (wide >> 32) as i32]))
            .chain(std::iter::once(node.bits() as i32))
            .collect();
        array(VT_I4, &id)
    })();
    unsafe { output(out, result) }
}

unsafe extern "system" fn bounds(this: *mut c_void, out: *mut UiaRect) -> HRESULT {
    let this = unsafe { provider::<FRAGMENT>(this) };
    unsafe { output(out, this.shared.live().and_then(|state| state.bounds(this.id))) }
}

unsafe extern "system" fn embedded(this: *mut c_void, out: *mut *mut SAFEARRAY) -> HRESULT {
    let this = unsafe { provider::<FRAGMENT>(this) };
    unsafe { output(out, this.node().map(|_| ptr::null_mut())) }
}

unsafe extern "system" fn set_focus(this: *mut c_void) -> HRESULT {
    let this = unsafe { provider::<FRAGMENT>(this) };
    let result = (|| {
        let node = this.node()?;
        if let Element::Node(target) = this.id {
            if !node.enabled || !this.shared.live()?.enabled {
                return Err(disabled());
            }
            if !node.focusable {
                return Err(unsupported());
            }
            this.shared.send(HostReply::FocusChanged { target: Some(target), visible: true });
        }
        Ok(())
    })();
    result.into()
}

unsafe extern "system" fn fragment_root(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<FRAGMENT>(this) };
    let result = this.node().and_then(|_| this.shared.provider(Element::Root)).map(|root| root.interface(ROOT));
    unsafe { output(out, result) }
}

unsafe extern "system" fn from_point(this: *mut c_void, x: f64, y: f64, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<ROOT>(this) };
    let result = (|| {
        let target = {
            let state = this.shared.live()?;
            state.placement.and_then(|placement| placement.point(x, y)).map(|point| state.snapshot.hit(point))
        };
        fragment(this, target)
    })();
    unsafe { output(out, result) }
}

unsafe extern "system" fn get_focus(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let this = unsafe { provider::<ROOT>(this) };
    let result = (|| {
        let target = this.shared.live()?.focus();
        fragment(this, target)
    })();
    unsafe { output(out, result) }
}

fn fragment(provider: &Provider, id: Option<Element>) -> Result<*mut c_void> {
    id.map_or(Ok(ptr::null_mut()), |id| provider.shared.provider(id).map(|child| child.interface(FRAGMENT)))
}

pub(super) fn checked(value: Checked) -> ToggleState {
    match value {
        Checked::Unchecked => ToggleState_Off,
        Checked::Checked => ToggleState_On,
        Checked::Mixed => ToggleState_Indeterminate,
    }
}

fn rectangle_variant(rect: UiaRect) -> Result<VARIANT> {
    let values = [rect.left, rect.top, rect.width, rect.height];
    let array = array(VT_R8, &values)?;
    Ok(VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VARENUM(VT_ARRAY.0 | VT_R8.0),
                Anonymous: VARIANT_0_0_0 { parray: array },
                ..Default::default()
            }),
        },
    })
}

// T is the plain scalar matching vt, and ownership of the array is returned to UIA.
fn array<T: Copy>(vt: VARENUM, values: &[T]) -> Result<*mut SAFEARRAY> {
    let array = unsafe { SafeArrayCreateVector(vt, 0, values.len() as u32) };
    if array.is_null() {
        return Err(Error::from_hresult(E_OUTOFMEMORY));
    }
    let mut data = ptr::null_mut();
    // SAFETY: This is a new one-dimensional array of matching scalar elements.
    unsafe {
        if let Err(error) = SafeArrayAccessData(array, &mut data) {
            let _ = SafeArrayDestroy(array);
            return Err(error);
        }
        ptr::copy_nonoverlapping(values.as_ptr(), data.cast(), values.len());
        if let Err(error) = SafeArrayUnaccessData(array) {
            let _ = SafeArrayDestroy(array);
            return Err(error);
        }
    }
    Ok(array)
}
