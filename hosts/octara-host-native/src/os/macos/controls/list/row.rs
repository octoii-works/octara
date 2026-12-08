//! Reusable AppKit cell with native text, subtitle and symbol views.

use super::outline::ItemData;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSColor, NSFont, NSFontWeightSemibold, NSImage, NSImageScaling, NSImageView, NSLineBreakMode, NSOutlineView, NSTableCellView,
    NSTextField, NSUserInterfaceItemIdentification, NSUserInterfaceLayoutDirection, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use octara::native_controls::NativeRowAccessory;

struct CellParts {
    title: Retained<NSTextField>,
    subtitle: Retained<NSTextField>,
    image: Retained<NSImageView>,
    accessory: Retained<NSImageView>,
}

define_class!(
    // SAFETY: The cell and its parts are installed and laid out on AppKit's main thread.
    #[unsafe(super(NSTableCellView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraStructuredOutlineCell"]
    #[ivars = CellParts]
    struct CellView;

    impl CellView {
        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: Keep NSTableCellView's own layout bookkeeping intact.
            let _: () = unsafe { msg_send![super(self), layout] };
            let parts = self.ivars();
            let bounds = self.bounds();
            let icon_width = if parts.image.isHidden() { 0.0 } else { 22.0 };
            let accessory_width = if parts.accessory.isHidden() { 0.0 } else { 22.0 };
            let rtl = self.userInterfaceLayoutDirection() == NSUserInterfaceLayoutDirection::RightToLeft;
            let x = bounds.origin.x;
            let y = bounds.origin.y;
            let width = bounds.size.width;
            let height = bounds.size.height;
            let middle = y + height * 0.5;
            let rect = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
            let leading = if rtl { x + width - 18.0 } else { x + 2.0 };
            let trailing = if rtl { x + 2.0 } else { x + width - 18.0 };
            parts.image.setFrame(rect(leading, middle - 8.0, 16.0, 16.0));
            parts.accessory.setFrame(rect(trailing, middle - 8.0, 16.0, 16.0));

            let text_x = x + 2.0 + if rtl { accessory_width } else { icon_width };
            let text_width = (width - 4.0 - icon_width - accessory_width).max(0.0);
            let two_lines = !parts.subtitle.isHidden();
            parts.title.setFrame(rect(text_x, if two_lines { middle } else { middle - 8.5 }, text_width, 17.0));
            parts.subtitle.setFrame(rect(text_x, middle - 15.0, text_width, 15.0));
        }
    }
);

impl CellView {
    fn new(identifier: &NSString, main: MainThreadMarker) -> Retained<Self> {
        let title = label(main);
        let subtitle = label(main);
        let image = NSImageView::initWithFrame(main.alloc(), NSRect::ZERO);
        let accessory = NSImageView::initWithFrame(main.alloc(), NSRect::ZERO);
        image.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        accessory.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        subtitle.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
        let parts = CellParts { title, subtitle, image, accessory };
        let allocated = main.alloc::<Self>().set_ivars(parts);
        // SAFETY: Invoke the frame initializer on the UI thread.
        let view: Retained<Self> = unsafe { msg_send![super(allocated), initWithFrame: NSRect::ZERO] };
        let parts = view.ivars();
        view.setIdentifier(Some(identifier));
        view.addSubview(&parts.title);
        view.addSubview(&parts.subtitle);
        view.addSubview(&parts.image);
        view.addSubview(&parts.accessory);
        // SAFETY: The title and icon are each retained in the cell's live view hierarchy.
        unsafe {
            view.setTextField(Some(&parts.title));
            view.setImageView(Some(&parts.image));
        }
        view
    }
}

fn label(main: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::new(), main);
    label.setMaximumNumberOfLines(1);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label
}

pub(super) fn view(outline: &NSOutlineView, data: &ItemData, enabled: bool, main: MainThreadMarker) -> Retained<NSView> {
    let identifier = NSString::from_str("OctaraStructuredOutlineCell");
    // SAFETY: This identifier belongs to our cell pool, which has no nib owner.
    let existing = unsafe { outline.makeViewWithIdentifier_owner(&identifier, None) };
    let view = existing.and_then(|view| view.downcast::<CellView>().ok()).unwrap_or_else(|| CellView::new(&identifier, main));
    let parts = view.ivars();
    let row = data.row.as_ref();
    let title = NSString::from_str(&data.title);
    parts.title.setStringValue(&title);
    let font = if row.is_none() {
        // SAFETY: AppKit exports an immutable system font weight.
        NSFont::systemFontOfSize_weight(NSFont::smallSystemFontSize(), unsafe { NSFontWeightSemibold })
    } else {
        NSFont::systemFontOfSize(NSFont::systemFontSize())
    };
    parts.title.setFont(Some(&font));
    let enabled = enabled && row.is_none_or(|row| row.enabled);
    let color = if !enabled {
        NSColor::disabledControlTextColor()
    } else if row.is_none() {
        NSColor::secondaryLabelColor()
    } else {
        NSColor::labelColor()
    };
    parts.title.setTextColor(Some(&color));
    let subtitle = row.and_then(|row| row.subtitle.as_deref());
    parts.subtitle.setHidden(subtitle.is_none());
    parts.subtitle.setStringValue(&NSString::from_str(subtitle.unwrap_or_default()));
    let color = if enabled { NSColor::secondaryLabelColor() } else { NSColor::disabledControlTextColor() };
    parts.subtitle.setTextColor(Some(&color));
    let icon = row.and_then(|row| crate::os::apple_symbols::icon_image(row.icon.as_ref()?, 16.0));
    parts.image.setImage(icon.as_deref());
    parts.image.setHidden(icon.is_none());
    let symbol = match row.map(|row| row.accessory) {
        Some(NativeRowAccessory::Checkmark) => Some(("checkmark", "Checked")),
        Some(NativeRowAccessory::Detail) => Some(("info.circle", "Details")),
        Some(NativeRowAccessory::Disclosure) if data.children.is_empty() => {
            let name = if outline.userInterfaceLayoutDirection() == NSUserInterfaceLayoutDirection::RightToLeft {
                "chevron.left"
            } else {
                "chevron.right"
            };
            Some((name, "Disclosure"))
        }
        _ => None,
    };
    let accessory = symbol.and_then(|(symbol, label)| {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), Some(&NSString::from_str(label)))
    });
    parts.accessory.setImage(accessory.as_deref());
    parts.accessory.setHidden(accessory.is_none());
    view.setNeedsLayout(true);
    view.into_super().into_super()
}
