//! UIKit detents for a native sheet and its measured content.

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::{
    MainThreadMarker,
    rc::{Retained, Weak as ObjcWeak},
    runtime::ProtocolObject,
};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    UISheetPresentationController, UISheetPresentationControllerAutomaticDimension, UISheetPresentationControllerDetent,
    UISheetPresentationControllerDetentInactive, UISheetPresentationControllerDetentResolutionContext,
};
use octara_core::model::surface::surface::{BackgroundInteraction, DragIndicatorVisibility, SheetDetent, SheetSpec};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    rc::{Rc, Weak},
};

const DEFAULT_CONTENT_HEIGHT: f64 = 320.0;
const MIN_HEIGHT_CHANGE: f64 = 1.0;

/// Owns the detent state for one presented controller.
pub(super) struct SheetDetents {
    content_height: Rc<Cell<f64>>,
    configured: RefCell<Option<Rc<Configuration>>>,
}

impl Default for SheetDetents {
    fn default() -> Self {
        Self::new(DEFAULT_CONTENT_HEIGHT as f32)
    }
}

impl SheetDetents {
    /// Seeds FitContent in UIKit points before the first natural layout is available.
    pub(super) fn new(initial_content_height: f32) -> Self {
        Self {
            content_height: Rc::new(Cell::new(positive(f64::from(initial_content_height)).unwrap_or(DEFAULT_CONTENT_HEIGHT))),
            configured: RefCell::default(),
        }
    }

    pub(super) fn configure(&self, sheet: &UISheetPresentationController, spec: &SheetSpec, main: MainThreadMarker) {
        let detents = supported_detents(&spec.detents);
        let index = |detent: &SheetDetent| {
            let detent = normalize(detent)?;
            detents.iter().position(|candidate| *candidate == detent)
        };
        let selected = spec.selected_detent.as_ref().and_then(index);
        let undimmed = match &spec.background_interaction {
            BackgroundInteraction::Dimmed => Undimmed::None,
            BackgroundInteraction::Interactive => Undimmed::Largest,
            BackgroundInteraction::UpThrough(detent) => index(detent).map_or(Undimmed::None, Undimmed::Through),
        };
        let grabber = match &spec.drag_indicator {
            DragIndicatorVisibility::Automatic => detents.len() > 1,
            DragIndicatorVisibility::Visible => true,
            DragIndicatorVisibility::Hidden => false,
        };
        let radius = spec.corner_radius.filter(|radius| radius.is_finite() && *radius >= 0.0).map(f64::from);
        let configuration = Rc::new_cyclic(|configuration| Configuration {
            sheet: ObjcWeak::new(sheet),
            entries: detents.into_iter().map(|detent| Entry::new(detent, configuration, &self.content_height, main)).collect(),
            content_height: self.content_height.clone(),
            metrics: Cell::new(Metrics::estimate(sheet)),
            order: RefCell::default(),
            refresh_queued: Cell::new(false),
            undimmed,
        });
        self.configured.replace(Some(configuration.clone()));
        configuration.refresh_order(sheet);
        if let Some(selected) = selected {
            sheet.setSelectedDetentIdentifier(Some(&configuration.entries[selected].identifier));
        }
        sheet.setPrefersGrabberVisible(grabber);
        // SAFETY: UIKit exports an immutable sentinel for its default radius.
        sheet.setPreferredCornerRadius(radius.unwrap_or(unsafe { UISheetPresentationControllerAutomaticDimension }));
    }

    /// Invalidates FitContent when the natural height changes by at least one point.
    /// Returns whether UIKit received an update.
    pub(super) fn update_content_height(&self, sheet: &UISheetPresentationController, measured: f32) -> bool {
        let Some(measured) = positive(f64::from(measured)) else { return false };
        let Some(configuration) = self.configured.borrow().clone().filter(|configuration| {
            configuration.owns(sheet) && configuration.entries.iter().any(|entry| entry.detent == SheetDetent::FitContent)
        }) else {
            return false;
        };
        let previous = self.content_height.get();
        if (previous - measured).abs() < MIN_HEIGHT_CHANGE {
            return false;
        }
        // Store the natural height even when UIKit currently caps both sizes.
        self.content_height.set(measured);
        let metrics = configuration.metrics.get();
        if metrics.resolved && (within_sheet(previous, metrics.maximum) - within_sheet(measured, metrics.maximum)).abs() < MIN_HEIGHT_CHANGE
        {
            return false;
        }
        if !configuration.refresh_order(sheet) {
            sheet.invalidateDetents();
        }
        true
    }
}

#[derive(Clone, Copy)]
enum Undimmed {
    None,
    Largest,
    Through(usize),
}

struct Configuration {
    sheet: ObjcWeak<UISheetPresentationController>,
    entries: Vec<Entry>,
    content_height: Rc<Cell<f64>>,
    metrics: Cell<Metrics>,
    order: RefCell<Vec<usize>>,
    refresh_queued: Cell<bool>,
    undimmed: Undimmed,
}

impl Configuration {
    fn owns(&self, sheet: &UISheetPresentationController) -> bool {
        self.sheet.load().is_some_and(|configured| std::ptr::eq(&*configured, sheet))
    }

    fn observe_context(self: &Rc<Self>, context: &ResolutionContext, maximum: f64, main: MainThreadMarker) {
        let medium = self
            .entries
            .iter()
            .find(|entry| entry.detent == SheetDetent::Medium)
            .and_then(|entry| positive(entry.native.resolvedValueInContext(context)));
        let metrics = Metrics { maximum, medium, resolved: true };
        if self.metrics.replace(metrics) == metrics || self.refresh_queued.replace(true) {
            return;
        }
        // UIKit disallows presentation-controller setters inside a resolver.
        let state = MainThreadBound::new(Rc::downgrade(self), main);
        DispatchQueue::main().exec_async(move || {
            let main = MainThreadMarker::new().expect("UIKit detent refresh runs on the main queue");
            if let Some(state) = state.into_inner(main).upgrade() {
                state.refresh_queued.set(false);
                if let Some(sheet) = state.sheet.load() {
                    state.refresh_order(&sheet);
                }
            }
        });
    }

    // Fractions, fixed heights, and FitContent may exchange order as the sheet grows.
    fn refresh_order(&self, sheet: &UISheetPresentationController) -> bool {
        let metrics = self.metrics.get();
        let content = self.content_height.get();
        let mut order: Vec<_> = (0..self.entries.len()).collect();
        let height = |index: usize| metrics.height(&self.entries[index].detent, content).unwrap_or(0.0);
        order.sort_by(|&left, &right| height(left).total_cmp(&height(right)));

        let changed = *self.order.borrow() != order;
        if changed {
            self.order.replace(order.clone());
            let selected = sheet.selectedDetentIdentifier().filter(|id| self.entries.iter().any(|entry| entry.identifier == *id));
            let native: Vec<_> = order.iter().map(|&index| self.entries[index].native.clone()).collect();
            sheet.setDetents(&NSArray::from_retained_slice(&native));
            if sheet.selectedDetentIdentifier() != selected {
                sheet.setSelectedDetentIdentifier(selected.as_deref());
            }
        }
        let undimmed = match self.undimmed {
            Undimmed::None => None,
            Undimmed::Largest => order.into_iter().rev().find(|&index| height(index) > 0.0),
            Undimmed::Through(index) => (height(index) > 0.0).then_some(index),
        };
        let identifier = undimmed.map(|index| &*self.entries[index].identifier);
        if sheet.largestUndimmedDetentIdentifier().as_deref() != identifier {
            sheet.setLargestUndimmedDetentIdentifier(identifier);
        }
        changed
    }
}

type ResolutionContext = ProtocolObject<dyn UISheetPresentationControllerDetentResolutionContext>;

struct Entry {
    detent: SheetDetent,
    native: Retained<UISheetPresentationControllerDetent>,
    identifier: Retained<NSString>,
}

impl Entry {
    fn new(detent: SheetDetent, configuration: &Weak<Configuration>, content: &Rc<Cell<f64>>, main: MainThreadMarker) -> Self {
        let native = match &detent {
            SheetDetent::Medium => UISheetPresentationControllerDetent::mediumDetent(main),
            SheetDetent::Large => UISheetPresentationControllerDetent::largeDetent(main),
            custom => {
                let identifier = match custom {
                    SheetDetent::FitContent => NSString::from_str("octara.sheet.fit-content"),
                    SheetDetent::Fraction(value) => NSString::from_str(&format!("octara.sheet.fraction.{:08x}", value.to_bits())),
                    SheetDetent::Height(value) => NSString::from_str(&format!("octara.sheet.height.{:08x}", value.to_bits())),
                    SheetDetent::Medium | SheetDetent::Large => unreachable!("system detent has a UIKit identifier"),
                };
                let configuration = configuration.clone();
                let content = content.clone();
                let custom = *custom;
                let resolver = RcBlock::new(move |context: NonNull<ResolutionContext>| {
                    // SAFETY: UIKit lends the context for the duration of the main-thread block.
                    let context = unsafe { context.as_ref() };
                    let Some(maximum) = positive(context.maximumDetentValue()) else {
                        // SAFETY: UIKit exports an immutable inactive sentinel.
                        return unsafe { UISheetPresentationControllerDetentInactive };
                    };
                    if let Some(configuration) = configuration.upgrade() {
                        configuration.observe_context(context, maximum, main);
                    }
                    custom_height(&custom, content.get(), maximum)
                });
                UISheetPresentationControllerDetent::customDetentWithIdentifier_resolver(Some(&identifier), &resolver, main)
            }
        };
        let identifier = native.identifier();
        Self { detent, native, identifier }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Metrics {
    maximum: f64,
    medium: Option<f64>,
    resolved: bool,
}

impl Metrics {
    fn estimate(sheet: &UISheetPresentationController) -> Self {
        // The first UIKit resolver supplies the authoritative maximum and medium height.
        let maximum = sheet.containerView().and_then(|view| positive(view.bounds().size.height)).unwrap_or(800.0);
        Self { maximum, medium: Some(maximum * 0.5), resolved: false }
    }

    fn height(self, detent: &SheetDetent, content: f64) -> Option<f64> {
        match detent {
            SheetDetent::Medium => self.medium,
            SheetDetent::Large => Some(self.maximum),
            custom => Some(custom_height(custom, content, self.maximum)),
        }
    }
}

fn custom_height(detent: &SheetDetent, content: f64, maximum: f64) -> f64 {
    let height = match detent {
        SheetDetent::FitContent => content,
        SheetDetent::Fraction(fraction) => maximum * f64::from(*fraction),
        SheetDetent::Height(height) => f64::from(*height),
        SheetDetent::Medium | SheetDetent::Large => unreachable!("UIKit resolves the system detent"),
    };
    within_sheet(height, maximum)
}

fn within_sheet(height: f64, maximum: f64) -> f64 {
    height.max(1.0).min(maximum)
}

fn positive(value: f64) -> Option<f64> {
    (value.is_finite() && value > 0.0).then_some(value)
}

fn normalize(detent: &SheetDetent) -> Option<SheetDetent> {
    match detent {
        SheetDetent::Fraction(value) if !value.is_finite() || *value <= 0.0 => None,
        SheetDetent::Fraction(value) => Some(SheetDetent::Fraction(value.min(1.0))),
        SheetDetent::Height(value) if !value.is_finite() || *value <= 0.0 => None,
        detent => Some(*detent),
    }
}

fn supported_detents(detents: &[SheetDetent]) -> Vec<SheetDetent> {
    let mut unique = Vec::new();
    for detent in detents.iter().filter_map(normalize) {
        if !unique.contains(&detent) {
            unique.push(detent);
        }
    }
    if unique.is_empty() {
        unique.push(SheetDetent::Large);
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_and_duplicate_detents_leave_a_usable_native_set() {
        assert_eq!(supported_detents(&[SheetDetent::Height(0.0), SheetDetent::Fraction(f32::NAN)]), [SheetDetent::Large]);
        assert_eq!(
            supported_detents(&[SheetDetent::FitContent, SheetDetent::FitContent, SheetDetent::Fraction(1.2), SheetDetent::Fraction(1.0)]),
            [SheetDetent::FitContent, SheetDetent::Fraction(1.0)]
        );
    }

    #[test]
    fn heights_respect_the_current_sheet_geometry() {
        assert_eq!(custom_height(&SheetDetent::FitContent, 600.0, 400.0), 400.0);
        assert_eq!(custom_height(&SheetDetent::Height(20.0), 320.0, 0.5), 0.5);
        assert_eq!(custom_height(&SheetDetent::Fraction(0.25), 320.0, 400.0), 100.0);
        assert_eq!(custom_height(&SheetDetent::Fraction(0.001), 320.0, 400.0), 1.0);
    }
}
