#![cfg(target_os = "android")]

use octara::prelude::*;
use octara::{AppDefinition, SurfaceDefinition};
use octara_native::{alert, button, secure_field, sheet, switch, text_area, text_field};
use std::ffi::c_void;

fn application() -> AppDefinition {
    AppDefinition::new().surface(SurfaceDefinition::new(SurfaceOptions { touch: true, ..SurfaceOptions::default() }, |build| {
        let viewport = build.viewport();
        let prompt = build.signal(false);
        let enabled = build.signal(false);
        let name = build.signal(String::new());
        let password = build.signal(String::new());
        let show_sheet = build.signal(false);
        let nav = build.navigator(false);
        route_stack(nav, RouteMount::KeepAlive, move |_, detail| {
            if *detail {
                return page(viewport).spacing(16.0).child(text("Project details")).child(button("Go back").on_tap(move |write| {
                    nav.pop(write);
                }));
            }
            page(viewport)
                .spacing(16.0)
                .child(text("Octara Android"))
                .child(text_field(name).label("Name").placeholder("Name"))
                .child(secure_field(password).content_type(TextContentType::NewPassword).placeholder("Password"))
                .child(switch(enabled).label("Notifications"))
                .child(button("Open alert").on_tap(move |write| write.set(prompt, true)))
                .child(alert(prompt, "Android dialog"))
                .child(button("Open sheet").on_tap(move |write| write.set(show_sheet, true)))
                .child(button("Show details").on_tap(move |write| {
                    nav.push(write, true);
                }))
                .child(
                    sheet(show_sheet, move |build| {
                        let note = build.signal(String::new());
                        let saved = build.signal(false);
                        vstack()
                            .fill_width()
                            .padding(20.0)
                            .spacing(12.0)
                            .child(text("Project sheet"))
                            .child(
                                text_area(note)
                                    .label("Sheet note")
                                    .placeholder("Sheet note")
                                    .accessory(true)
                                    .on_change(move |write| write.set(saved, false))
                                    .on_submit(move |write| write.set(saved, true)),
                            )
                            .child(text("Note saved").visible_when(saved))
                            .child(button("Close sheet").on_tap(move |write| write.set(show_sheet, false)))
                    })
                    .detents([SheetDetent::Medium, SheetDetent::Large], SheetDetent::Medium),
                )
        })
    }))
}

fn page(viewport: ReadSignal<SurfaceViewport>) -> El {
    vstack().fill().style_with(move |read, style| {
        let viewport = read.get(viewport);
        let safe = viewport.safe_area.unwrap_or(Rect::new(0.0, 0.0, viewport.size.width, viewport.size.height));
        style.padding(Edges::from([
            Some((safe.y + 20.0).into()),
            Some((viewport.size.width - safe.right() + 20.0).into()),
            Some(20.0.into()),
            Some((safe.x + 20.0).into()),
        ]))
    })
}

/// # Safety
/// Called by Android's Java VM with the VM that loaded this library.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut c_void, _: *mut c_void) -> i32 {
    // SAFETY: Android supplies the live VM pointer during library loading.
    unsafe { octara_host_native::register_android_app(vm.cast(), application, None) }
}
