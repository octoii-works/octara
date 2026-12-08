//! Typed inputs and field-level change masks for registered native views.

use super::TypedNativeProps;
use crate::model::scene::{identity::NativeId, text::TextContentType};
use crate::model::surface::menu::Menu;
use crate::model::theme::Color;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::BitAnd};

/// Comparable data passed to a typed native view.
pub trait NativeProps: Clone + PartialEq + Send + Sync + 'static {
    type Mask: Copy + Eq + BitAnd<Output = Self::Mask> + 'static;

    fn diff_mask(&self, other: &Self) -> Self::Mask;
    fn all_mask() -> Self::Mask;
    fn is_empty_mask(mask: Self::Mask) -> bool;
}

/// A field-level snapshot of an initial application or a retained view update.
pub struct PropsDiff<'a, P: NativeProps> {
    old: Option<&'a P>,
    new: &'a P,
    mask: P::Mask,
}

impl<'a, P: NativeProps> PropsDiff<'a, P> {
    pub fn between(old: Option<&'a P>, new: &'a P) -> Self {
        let mask = old.map_or_else(P::all_mask, |old| old.diff_mask(new));
        Self { old, new, mask }
    }

    pub fn changed(&self, fields: P::Mask) -> bool {
        !P::is_empty_mask(self.mask & fields)
    }

    pub fn has_changes(&self) -> bool {
        !P::is_empty_mask(self.mask)
    }

    pub fn is_initial(&self) -> bool {
        self.old.is_none()
    }

    pub fn old(&self) -> Option<&'a P> {
        self.old
    }

    #[allow(clippy::new_ret_no_self, reason = "paired with old() to access the current props")]
    pub fn new(&self) -> &'a P {
        self.new
    }
}

/// Standard visual sizing used throughout native form controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeControlSize {
    Small,
    #[default]
    Regular,
    Large,
}

/// Accessibility metadata shared by authored native controls.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeAccessibility {
    pub label: Option<String>,
    pub description: Option<String>,
}

/// Shared presentation and interaction inputs for a native view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NativeControlCommon {
    pub accent: Option<Color>,
    pub control_size: NativeControlSize,
    pub disabled: bool,
    pub tooltip: Option<String>,
    pub context_menu: Option<Menu>,
    pub accessibility: NativeAccessibility,
    pub slots: NamedSlots,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NamedSlot {
    Leading,
    Trailing,
    Accessory,
    Header,
    Footer,
    Preview,
    Content,
}

/// Native child views keyed by the semantic roles of a structured container.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NamedSlots(BTreeMap<NamedSlot, NativeId>);

impl NamedSlots {
    pub fn insert(&mut self, slot: NamedSlot, view: NativeId) -> Option<NativeId> {
        self.0.insert(slot, view)
    }

    pub fn get(&self, slot: NamedSlot) -> Option<NativeId> {
        self.0.get(&slot).copied()
    }

    pub fn remove(&mut self, slot: NamedSlot) -> Option<NativeId> {
        self.0.remove(&slot)
    }
}

/// Optional behavior and presentation inputs to a native view.
#[derive(Clone, Debug, PartialEq)]
pub enum NativeModifier {
    TextContentType(TextContentType),
    Custom { kind: &'static str, payload: TypedNativeProps },
}
