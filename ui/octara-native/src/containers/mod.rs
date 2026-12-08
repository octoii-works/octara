//! Independently rendered native sheets and anchored popovers.

mod popover;
mod sheet;

use crate::modals::Route;
use octara::SurfaceActions;
use octara::prelude::*;
use std::rc::Rc;

pub use popover::{Popover, popover};
pub use sheet::{Sheet, sheet};

type Content = Rc<dyn Fn(&mut BuildCx<'_>) -> View>;

fn watch_surface(
    build: &mut BuildCx<'_>,
    open: Binding<bool>,
    route: Route,
    options: SurfaceOptions,
    content: Content,
    kind: impl Fn(&mut ReadCx<'_>, SurfaceId) -> Option<SurfaceKind> + 'static,
) {
    let Some(parent) = build.surface_id() else { return };
    let child = build.signal(None);
    build.watch(
        move |read| (read.get(open) && route.native(read)).then(|| kind(read, parent)).flatten(),
        move |write, next, _| match (write.get(child), next) {
            (None, Some(kind)) => {
                let mut options = options.clone();
                options.kind = kind.clone();
                let content = content.clone();
                let id = write.open_surface(options, move |build| {
                    build.on_close_request(move |write| {
                        write.set(open, false);
                        true
                    });
                    build.provide_close(move |write| write.set(open, false));
                    content(build)
                });
                write.set(child, Some(id));
            }
            (Some(id), None) => {
                write.set(child, None);
                write.close_surface(id);
            }
            _ => {}
        },
    );
}
