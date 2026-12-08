use super::*;
use octara_core::model::surface::host::{HostCommand, SurfaceChromeUpdate};
use std::{cell::RefCell, rc::Rc};

#[test]
fn window_chrome_changes_and_actions_stay_in_their_window() {
    let mut driver = driver();
    let observed = Rc::new(RefCell::new(Vec::new()));
    let window = driver
        .app_mut()
        .open_surface(options(), {
            let observed = observed.clone();
            move |build| {
                build.on_chrome_action(move |_, action| {
                    observed.borrow_mut().push(action.clone());
                    true
                });
                hstack()
            }
        })
        .unwrap();
    let other = driver.app_mut().open_surface(options(), |_| hstack()).unwrap();
    driver.take_host_commands();
    let chrome = SurfaceChrome {
        toolbar: Some(WindowToolbar::new([ToolbarItem::Search { id: "find".into(), placeholder: "Find".into(), text: String::new() }])),
        nav_bar: Some(NavigationBar { title: "Inbox".into(), ..Default::default() }),
        tab_bar: Some(TabBar {
            items: vec![TabBarItem {
                id: "inbox".into(),
                label: "Inbox".into(),
                icon: None,
                selected_icon: None,
                badge: None,
                enabled: true,
            }],
            selected: Some("inbox".into()),
        }),
        represented_url: Some("file:///tmp/example.txt".into()),
        document_edited: true,
        ..Default::default()
    };
    driver.app_mut().update_surface(window, |write| write.set_window_chrome(chrome.clone())).unwrap();
    let commands = driver.take_host_commands();
    assert!(commands.iter().any(|command| {
        matches!(command, HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Controls { window: target, chrome: update })
                if *target == window && **update == chrome)
    }));
    let action = ChromeAction::ToolbarSearch { id: "find".into(), text: "example".into() };
    driver.dispatch(other, Input::Host(HostReply::ChromeAction { window, action: action.clone() })).unwrap();
    assert!(observed.borrow().is_empty());
    driver.dispatch(window, Input::Host(HostReply::ChromeAction { window, action: action.clone() })).unwrap();
    let tab_selected = ChromeAction::TabSelected { id: "inbox".into() };
    driver.dispatch(window, Input::Host(HostReply::ChromeAction { window, action: tab_selected.clone() })).unwrap();
    assert_eq!(*observed.borrow(), [action, tab_selected]);
}

#[test]
fn taskbar_progress_preserves_the_rest_of_the_surface_chrome() {
    use octara::TaskbarProgress;

    let mut driver = driver();
    let window = driver.app_mut().open_surface(options(), |_| hstack()).unwrap();
    driver.take_host_commands();
    driver
        .app_mut()
        .update_surface(window, |write| {
            write.set_window_chrome(SurfaceChrome { represented_url: Some("file:///tmp/report.pdf".into()), ..Default::default() });
            write.set_taskbar_progress(Some(TaskbarProgress::Normal(0.4)));
        })
        .unwrap();
    assert!(driver.take_host_commands().iter().any(|command| {
        matches!(command, HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Controls { window: id, chrome })
            if *id == window && chrome.taskbar_progress == Some(TaskbarProgress::Normal(0.4))
                && chrome.represented_url.as_deref() == Some("file:///tmp/report.pdf"))
    }));
    driver.app_mut().update_surface(window, |write| write.set_taskbar_progress(None)).unwrap();
    assert!(driver.take_host_commands().iter().any(|command| {
        matches!(command, HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Controls { window: id, chrome })
            if *id == window && chrome.taskbar_progress.is_none()
                && chrome.represented_url.as_deref() == Some("file:///tmp/report.pdf"))
    }));
}
