use objc2::AnyThread;
use objc2_app_kit::NSView;
use objc2_foundation::{NSAttributedString, NSPoint, NSString};
use octara_core::model::surface::effect::{TextAction, TextActions};

pub(super) fn show_definition(view: &NSView, request: &TextActions) -> bool {
    if !request.actions.contains(&TextAction::LookUp) || request.selection.trim().is_empty() || view.window().is_none() {
        return false;
    }
    let point = request.anchor.rect.map_or_else(
        || {
            let bounds = view.bounds();
            NSPoint::new(bounds.origin.x + bounds.size.width * 0.5, bounds.origin.y + bounds.size.height * 0.5)
        },
        |rect| NSPoint::new(f64::from(rect.x), f64::from(rect.y + rect.h)),
    );
    if !point.x.is_finite() || !point.y.is_finite() {
        return false;
    }
    let word = NSAttributedString::initWithString(NSAttributedString::alloc(), &NSString::from_str(&request.selection));
    view.showDefinitionForAttributedString_atPoint(Some(&word), point);
    true
}
