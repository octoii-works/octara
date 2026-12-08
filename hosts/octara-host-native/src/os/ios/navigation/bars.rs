//! Standalone UIKit bars over the window's existing content canvas.

mod buttons;
mod search;
mod tabs;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    UIBarPosition, UIBarPositioning, UIBarPositioningDelegate, UIColor, UIFont, UIFontTextStyleHeadline, UIFontTextStyleSubheadline,
    UILabel, UILayoutConstraintAxis, UINavigationBar, UINavigationBarDelegate, UINavigationItem, UIStackView, UIStackViewAlignment, UIView,
};
use octara_core::model::surface::surface::{ChromeAction, NavigationBar, TabBar};
use std::cell::Cell;
use std::ptr;
use std::rc::Rc;

type Send = Rc<dyn Fn(ChromeAction)>;

// The native overlay plane is at z = 2, above the Metal content at z = 1.
const BAR_Z: f64 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::os::ios) struct BarInsets {
    pub top: f32,
    pub bottom: f32,
}

pub(in crate::os::ios) struct Bars {
    nav: Retained<UINavigationBar>,
    item: Retained<UINavigationItem>,
    _position: Retained<Position>,
    nav_spec: Option<NavigationBar>,
    buttons_live: Rc<Cell<bool>>,
    search: Option<search::Search>,
    tabs: tabs::Tabs,
    send: Send,
}

impl Bars {
    pub(in crate::os::ios) fn new(main: MainThreadMarker, send: Send) -> Self {
        let nav = UINavigationBar::new(main);
        let item = UINavigationItem::initWithTitle(main.alloc(), &NSString::new());
        // SAFETY: The delegate is initialized as an NSObject on the main thread.
        let position: Retained<Position> = unsafe { msg_send![super(main.alloc::<Position>().set_ivars(())), init] };
        nav.setDelegate(Some(ProtocolObject::from_ref(&*position)));
        nav.setTranslucent(true);
        nav.setItems_animated(Some(&NSArray::from_slice(&[&*item])), false);
        Self {
            nav,
            item,
            _position: position,
            nav_spec: None,
            buttons_live: Rc::new(Cell::new(false)),
            search: None,
            tabs: tabs::Tabs::new(main, send.clone()),
            send,
        }
    }

    pub(in crate::os::ios) fn update(&mut self, content: &UIView, nav: Option<&NavigationBar>, tabs: Option<&TabBar>) {
        if let Some(spec) = nav {
            let main = MainThreadMarker::from(content);
            if self.nav_spec.as_ref().is_none_or(|old| old.title != spec.title || old.subtitle != spec.subtitle) {
                self.item.setTitle(Some(&NSString::from_str(&spec.title)));
                let custom =
                    spec.subtitle.as_ref().filter(|subtitle| !subtitle.is_empty()).map(|subtitle| title_view(main, &spec.title, subtitle));
                self.item.setTitleView(custom.as_deref().map(|view| view as &UIView));
            }
            if self.nav_spec.as_ref().is_none_or(|old| old.leading != spec.leading || old.trailing != spec.trailing) {
                self.buttons_live.set(false);
                self.buttons_live = Rc::new(Cell::new(true));
                let (leading, trailing) = buttons::build(main, &spec.leading, &spec.trailing, &self.buttons_live, &self.send);
                self.item.setLeftBarButtonItems_animated(Some(&NSArray::from_retained_slice(&leading)), false);
                self.item.setRightBarButtonItems_animated(Some(&NSArray::from_retained_slice(&trailing)), false);
            }
            if self.nav_spec.as_ref() != Some(spec) {
                self.nav_spec = Some(spec.clone());
            }
            attach(content, &self.nav);
            if let Some(model) = spec.search.as_ref() {
                if self.search.as_ref().is_none_or(|search| search.id() != model.id) {
                    self.search.take();
                    self.search = Some(search::Search::new(main, model, self.send.clone()));
                }
                if let Some(search) = &mut self.search {
                    search.update(model);
                    attach(content, search.view());
                    search.bind_presentation_context(content);
                }
            } else {
                self.search.take();
            }
        } else {
            self.clear_navigation();
        }

        self.tabs.update(tabs);
        if self.tabs.has_items() {
            attach(content, self.tabs.view());
        } else {
            self.tabs.view().removeFromSuperview();
        }
        self.layout(content);
    }

    /// Lays out the bars in the system safe area. The returned heights are the
    /// extra top and bottom insets to add to the system safe area for Octara content.
    pub(in crate::os::ios) fn layout(&self, content: &UIView) -> BarInsets {
        let bounds = content.bounds();
        let safe = content.safeAreaInsets();
        let mut top = bounds.origin.y + safe.top;
        let bottom = (bounds.max().y - safe.bottom).max(top);
        let origin = top;
        if attached(content, &self.nav) {
            let height = fitting_height(&self.nav, bounds.size.width, bottom - top);
            place(&self.nav, bounds.origin.x, top, bounds.size.width, height);
            top += height;
        }
        if let Some(search) = &self.search
            && attached(content, search.view())
        {
            let width = (bounds.size.width - safe.left - safe.right).max(0.0);
            let height = fitting_height(search.view(), width, bottom - top);
            place(search.view(), bounds.origin.x + safe.left, top, width, height);
            top += height;
        }
        let tab_height = if attached(content, self.tabs.view()) {
            let available = if top < bottom { bounds.max().y - top } else { 0.0 };
            let height = fitting_height(self.tabs.view(), bounds.size.width, available);
            // UIKit lays out the tab bar through the home-indicator area. Only the
            // portion above the system inset consumes space in the safe viewport.
            place(self.tabs.view(), bounds.origin.x, bounds.max().y - height, bounds.size.width, height);
            (height - safe.bottom).max(0.0)
        } else {
            0.0
        };
        BarInsets { top: (top - origin) as f32, bottom: tab_height as f32 }
    }

    /// Allows the window to leave the keyboard with the native search editor.
    pub(in crate::os::ios) fn search_is_editing(&self) -> bool {
        self.search.as_ref().is_some_and(search::Search::is_editing)
    }

    fn clear_navigation(&mut self) {
        if self.nav_spec.take().is_some() {
            self.buttons_live.set(false);
            self.search.take();
            self.item.setLeftBarButtonItems_animated(None, false);
            self.item.setRightBarButtonItems_animated(None, false);
            self.item.setTitleView(None);
            self.nav.removeFromSuperview();
        }
    }
}

impl Drop for Bars {
    fn drop(&mut self) {
        self.clear_navigation();
        self.nav.setDelegate(None);
    }
}

fn attached(content: &UIView, view: &UIView) -> bool {
    view.superview().is_some_and(|parent| ptr::eq(&*parent, content))
}

fn attach(content: &UIView, view: &UIView) {
    if !attached(content, view) {
        view.layer().setZPosition(BAR_Z);
        content.addSubview(view);
    } else {
        content.bringSubviewToFront(view);
    }
}

fn fitting_height(view: &UIView, width: f64, available: f64) -> f64 {
    if width <= 0.0 || available <= 0.0 {
        return 0.0;
    }
    let height = view.sizeThatFits(CGSize::new(width, 0.0)).height;
    if height.is_finite() { height.clamp(0.0, available) } else { 0.0 }
}

fn place(view: &UIView, x: f64, y: f64, width: f64, height: f64) {
    let frame = CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
    if view.frame() != frame {
        view.setFrame(frame);
    }
    view.setHidden(height == 0.0);
}

fn title_view(main: MainThreadMarker, title: &str, subtitle: &str) -> Retained<UIStackView> {
    let top = UILabel::new(main);
    let bottom = UILabel::new(main);
    top.setText(Some(&NSString::from_str(title)));
    bottom.setText(Some(&NSString::from_str(subtitle)));
    // SAFETY: Both text style names are UIKit constants, and UIKit retains the assigned fonts and color.
    unsafe {
        top.setFont(Some(&UIFont::preferredFontForTextStyle(UIFontTextStyleHeadline)));
        bottom.setFont(Some(&UIFont::preferredFontForTextStyle(UIFontTextStyleSubheadline)));
        bottom.setTextColor(Some(&UIColor::secondaryLabelColor()));
    }
    let stack = UIStackView::initWithArrangedSubviews(main.alloc(), &NSArray::from_slice(&[&*top as &UIView, &*bottom as &UIView]));
    stack.setAxis(UILayoutConstraintAxis::Vertical);
    stack.setAlignment(UIStackViewAlignment::Center);
    stack
}

define_class!(
    // SAFETY: UIKit owns all navigation-bar delegate callbacks on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OctaraNavigationBarPosition"]
    struct Position;

    // SAFETY: NSObject supplies these protocol methods.
    unsafe impl NSObjectProtocol for Position {}

    // SAFETY: The callback signature matches UIKit and takes a borrowed bar.
    unsafe impl UIBarPositioningDelegate for Position {
        #[unsafe(method(positionForBar:))]
        fn position(&self, _: &ProtocolObject<dyn UIBarPositioning>) -> UIBarPosition {
            UIBarPosition::TopAttached
        }
    }

    // SAFETY: The delegate inherits the position callback and uses UIKit's defaults for the navigation stack.
    unsafe impl UINavigationBarDelegate for Position {}
);
