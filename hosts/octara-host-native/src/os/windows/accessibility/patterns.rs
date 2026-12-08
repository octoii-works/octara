//! UIA patterns translated into existing guarded shell actions.

use super::{Element, disabled, provider::Provider, snapshot::Node, unsupported};
use octara::HostReply;
use octara_core::model::interaction::semantic::SemanticAction;
use std::sync::Arc;
use windows::{
    Win32::UI::Accessibility as uia,
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement},
            Variant::VT_UNKNOWN,
        },
        UI::Accessibility::*,
    },
    core::{BOOL, BSTR, Error, IUnknown, Interface, PCWSTR, Result, implement},
};

pub(super) fn supports(node: &Node, pattern: UIA_PATTERN_ID) -> bool {
    match pattern {
        uia::UIA_InvokePatternId => node.invoke && node.checked.is_none() && node.expanded.is_none() && node.selection.is_none(),
        uia::UIA_TogglePatternId => node.invoke && node.checked.is_some(),
        uia::UIA_ValuePatternId => node.value.is_some() && !node.password && node.control == UIA_EditControlTypeId,
        uia::UIA_RangeValuePatternId => node.range.is_some(),
        uia::UIA_ExpandCollapsePatternId => node.invoke && node.expanded.is_some(),
        uia::UIA_SelectionPatternId => node.selection_group,
        uia::UIA_SelectionItemPatternId => node.invoke && node.selection.is_some(),
        uia::UIA_ScrollItemPatternId => node.scroll_to.is_some(),
        _ => false,
    }
}

pub(super) fn get(provider: Arc<Provider>, pattern: UIA_PATTERN_ID) -> Result<Option<IUnknown>> {
    if !supports(provider.node()?.as_ref(), pattern) {
        return Ok(None);
    }
    let implementation = Patterns { provider };
    let interface = match pattern {
        uia::UIA_InvokePatternId => IInvokeProvider::from(implementation).into(),
        uia::UIA_TogglePatternId => IToggleProvider::from(implementation).into(),
        uia::UIA_ValuePatternId => IValueProvider::from(implementation).into(),
        uia::UIA_RangeValuePatternId => IRangeValueProvider::from(implementation).into(),
        uia::UIA_ExpandCollapsePatternId => IExpandCollapseProvider::from(implementation).into(),
        uia::UIA_SelectionPatternId => ISelectionProvider::from(implementation).into(),
        uia::UIA_SelectionItemPatternId => ISelectionItemProvider::from(implementation).into(),
        uia::UIA_ScrollItemPatternId => IScrollItemProvider::from(implementation).into(),
        _ => return Ok(None),
    };
    Ok(Some(interface))
}

#[implement(
    IInvokeProvider,
    IToggleProvider,
    IValueProvider,
    IRangeValueProvider,
    IExpandCollapseProvider,
    ISelectionProvider,
    ISelectionItemProvider,
    IScrollItemProvider
)]
struct Patterns {
    provider: Arc<Provider>,
}

impl Patterns {
    fn checked(&self, pattern: UIA_PATTERN_ID) -> Result<Arc<Node>> {
        let node = self.provider.node()?;
        if !supports(&node, pattern) {
            return Err(unsupported());
        }
        Ok(node)
    }

    fn perform(&self, action: SemanticAction) -> Result<()> {
        self.provider.shared.action(self.provider.id, action)
    }

    fn set_expanded(&self, expanded: bool) -> Result<()> {
        let node = self.checked(UIA_ExpandCollapsePatternId)?;
        if !node.enabled {
            return Err(disabled());
        }
        if node.expanded != Some(expanded) {
            self.perform(SemanticAction::Activate)?;
        }
        Ok(())
    }

    fn selection_members(&self, selected_only: bool) -> Result<Vec<Element>> {
        let state = self.provider.shared.live()?;
        let mut found = state.snapshot.members(self.provider.id);
        if selected_only {
            found.retain(|id| state.snapshot.nodes[id].selected == Some(true));
        }
        Ok(found)
    }

    fn select_item(&self, wanted: bool, exclusive: bool) -> Result<()> {
        let node = self.checked(UIA_SelectionItemPatternId)?;
        let container = node.selection.ok_or_else(unsupported)?;
        let group = self.provider.shared.node(container)?;
        if !node.enabled {
            return Err(disabled());
        }
        if exclusive && group.multiple {
            let others = {
                let state = self.provider.shared.live()?;
                state
                    .snapshot
                    .members(container)
                    .into_iter()
                    .filter(|id| *id != self.provider.id && state.snapshot.nodes[id].selected == Some(true))
                    .collect::<Vec<_>>()
            };
            if others.iter().any(|id| self.provider.shared.node(*id).is_ok_and(|node| !node.enabled || !node.invoke)) {
                return Err(unsupported());
            }
            for other in others {
                self.provider.shared.action(other, SemanticAction::Activate)?;
            }
        }
        if node.selected != Some(wanted) {
            if !wanted && !group.multiple {
                return Err(unsupported());
            }
            self.perform(SemanticAction::Activate)?;
        }
        Ok(())
    }
}

impl IInvokeProvider_Impl for Patterns_Impl {
    fn Invoke(&self) -> Result<()> {
        self.checked(UIA_InvokePatternId)?;
        self.perform(SemanticAction::Activate)
    }
}

impl IToggleProvider_Impl for Patterns_Impl {
    fn Toggle(&self) -> Result<()> {
        self.checked(UIA_TogglePatternId)?;
        self.perform(SemanticAction::Activate)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.checked(UIA_TogglePatternId)?.checked.map(super::provider::checked).ok_or_else(unsupported)
    }
}

impl IValueProvider_Impl for Patterns_Impl {
    fn SetValue(&self, value: &PCWSTR) -> Result<()> {
        if !self.checked(UIA_ValuePatternId)?.editable {
            return Err(unsupported());
        }
        if value.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: UIA supplies a valid nul-terminated string for the duration of this call.
        let value = unsafe { value.to_string()? };
        self.perform(SemanticAction::SetText(value))
    }

    fn Value(&self) -> Result<BSTR> {
        let node = self.checked(UIA_ValuePatternId)?;
        Ok(BSTR::from(node.value.as_deref().unwrap_or_default()))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.checked(UIA_ValuePatternId)?.editable).into())
    }
}

impl IRangeValueProvider_Impl for Patterns_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        let node = self.checked(UIA_RangeValuePatternId)?;
        let range = node.range.ok_or_else(unsupported)?;
        if !node.set_range {
            return Err(unsupported());
        }
        if !value.is_finite() || !(range.min..=range.max).contains(&value) {
            return Err(E_INVALIDARG.into());
        }
        self.perform(SemanticAction::Invoke { command: "set_value".into(), args: Some(value.into()) })
    }

    fn Value(&self) -> Result<f64> {
        self.checked(UIA_RangeValuePatternId)?.range.and_then(|range| range.value).ok_or_else(unsupported)
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.checked(UIA_RangeValuePatternId)?.set_range).into())
    }

    fn Maximum(&self) -> Result<f64> {
        self.checked(UIA_RangeValuePatternId)?.range.map(|range| range.max).ok_or_else(unsupported)
    }

    fn Minimum(&self) -> Result<f64> {
        self.checked(UIA_RangeValuePatternId)?.range.map(|range| range.min).ok_or_else(unsupported)
    }

    fn LargeChange(&self) -> Result<f64> {
        self.SmallChange().map(|delta| delta * 10.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(self.checked(UIA_RangeValuePatternId)?.range.and_then(|range| range.step).unwrap_or(f64::NAN))
    }
}

impl IExpandCollapseProvider_Impl for Patterns_Impl {
    fn Expand(&self) -> Result<()> {
        self.set_expanded(true)
    }

    fn Collapse(&self) -> Result<()> {
        self.set_expanded(false)
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        let expanded = self.checked(UIA_ExpandCollapsePatternId)?.expanded.ok_or_else(unsupported)?;
        Ok(if expanded { ExpandCollapseState_Expanded } else { ExpandCollapseState_Collapsed })
    }
}

impl ISelectionProvider_Impl for Patterns_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        self.checked(UIA_SelectionPatternId)?;
        let items: Vec<_> = self
            .selection_members(true)?
            .into_iter()
            .map(|id| self.provider.shared.provider(id).map(|provider| provider.simple()))
            .collect::<Result<_>>()?;
        // SAFETY: UIA takes ownership of this array; SafeArrayPutElement retains interface pointers.
        let array = unsafe { SafeArrayCreateVector(VT_UNKNOWN, 0, items.len() as u32) };
        if array.is_null() {
            return Err(Error::from_hresult(E_OUTOFMEMORY));
        }
        for (index, item) in items.iter().enumerate() {
            if let Err(error) = unsafe { SafeArrayPutElement(array, &(index as i32), item.as_raw()) } {
                let _ = unsafe { SafeArrayDestroy(array) };
                return Err(error);
            }
        }
        Ok(array)
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(self.checked(UIA_SelectionPatternId)?.multiple.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok((!self.checked(UIA_SelectionPatternId)?.multiple).into())
    }
}

impl ISelectionItemProvider_Impl for Patterns_Impl {
    fn Select(&self) -> Result<()> {
        self.select_item(true, true)
    }

    fn AddToSelection(&self) -> Result<()> {
        self.select_item(true, false)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        self.select_item(false, false)
    }

    fn IsSelected(&self) -> Result<BOOL> {
        Ok(self.checked(UIA_SelectionItemPatternId)?.selected.unwrap_or(false).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let parent = self.checked(UIA_SelectionItemPatternId)?.selection.ok_or_else(unsupported)?;
        self.provider.shared.provider(parent).map(|provider| provider.simple())
    }
}

impl IScrollItemProvider_Impl for Patterns_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        let (target, offset) = self.checked(UIA_ScrollItemPatternId)?.scroll_to.ok_or_else(unsupported)?;
        self.provider.shared.send(HostReply::SemanticAction { target, action: SemanticAction::ScrollTo(offset) });
        Ok(())
    }
}
