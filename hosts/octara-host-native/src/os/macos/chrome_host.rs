//! AppKit projection of declarative toolbar, and titlebar metadata.

use super::{MacWindow, dock_progress::DockProgress};
use crate::os::WindowChromeHost;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSWindowStyleMask, NSWindowTabbingMode};
use objc2_foundation::{NSString, NSURL};
use octara_core::model::surface::surface::{SurfaceChrome, WindowTabbing};

impl WindowChromeHost for MacWindow {
    fn apply_window_chrome(&mut self, chrome: &SurfaceChrome) {
        self.toolbar.update(&self.window, &self.container, chrome.toolbar.as_ref());
        DockProgress::update(&self.dock_progress, self.id, chrome.taskbar_progress, MainThreadMarker::from(&*self.window));
        let url = chrome.represented_url.as_deref().and_then(|url| NSURL::URLWithString(&NSString::from_str(url)));
        self.window.setRepresentedURL(url.as_deref());
        self.window.setDocumentEdited(chrome.document_edited);
        if let Some(group) = chrome.tab_group.as_deref() {
            self.window.setTabbingIdentifier(&NSString::from_str(group));
        }
        let tabbing = if self.window.styleMask().contains(NSWindowStyleMask::NonactivatingPanel) || chrome.tab_group.is_none() {
            NSWindowTabbingMode::Disallowed
        } else {
            match chrome.tabbing {
                WindowTabbing::Automatic => NSWindowTabbingMode::Automatic,
                WindowTabbing::Preferred => NSWindowTabbingMode::Preferred,
                WindowTabbing::Disallowed => NSWindowTabbingMode::Disallowed,
            }
        };
        self.window.setTabbingMode(tabbing);
    }
}
