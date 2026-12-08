use super::{Shell, tracing};
use crate::os::{self, HostEvent, OsHost, OsWindowContext, PlatformEvent};
use crate::surface::{SurfaceSession, transparent_background};
use octara::module::{HostLifecycleEvent, SurfaceAction};
use octara::runtime::cycle::AppError;
use octara::runtime::{Input, SurfaceId};
use octara::{HostCommand, SurfaceOptions};
use octara_core::model::interaction::input::{InteractionEvent, TimedPacket};
use octara_core::model::scene::geometry::Size;
use octara_core::model::surface::effect::{HostError, HostOutcome, PlatformService};
use octara_core::model::surface::host::{HostReply, SurfaceChromeUpdate};
use octara_core::model::surface::modal::ModalResult;
use octara_core::model::surface::native::TypedNativeCommand;
use octara_core::model::surface::surface::WindowMaterial;

impl Shell {
    fn create_window(&mut self, os: &mut dyn OsHost, id: SurfaceId) -> Result<(), String> {
        let Some(runtime) = self.app.runtime().surface(id) else { return Ok(()) };
        #[cfg(not(target_os = "macos"))]
        if matches!(runtime.options().kind, octara::SurfaceKind::MenuBarExtra { .. }) {
            return Err("Menu bar surfaces require the AppKit host".into());
        }
        let options = runtime.options().clone();
        if !os.prepare_surface(id, &options)? {
            self.pending_windows.insert(id);
            return Ok(());
        }
        let presentation = runtime.presentation();
        let transparent = transparent_background(&presentation.theme)
            || (os.supports_surface_materials() && matches!(presentation.material, WindowMaterial::Platform(_)));
        let initial_fullscreen = runtime.window_geometry().fullscreen;
        let container_parent =
            options.kind.parent().and_then(|parent| self.windows.get(&parent).and_then(|host| host.os.host_surface().raw_native()));
        let mut window = os.create_window(
            id,
            &options,
            OsWindowContext { config: &self.config, sender: self.sender.clone(), transparent, container_parent },
        )?;
        window.configure_chrome(&options);
        if let Some(chrome) = window.chrome_host() {
            chrome.apply_window_chrome(&options.chrome);
        }
        window.apply_presentation(
            &presentation.title,
            presentation.theme.scheme,
            presentation.material,
            presentation.status_bar,
            presentation.level,
        );
        let surface = self.attach_render_surface(window.as_ref())?;
        let mut host = SurfaceSession::new(id, (&options.kind).into(), window, surface, transparent, options.color_space);
        #[cfg(target_os = "android")]
        if let Some(presentation) = self.suspended_surfaces.remove(&id) {
            host.resume_presentation(presentation);
            self.app
                .runtime_mut()
                .with_host_engine_mut::<octara_pipeline::SceneProjector, _>(id, |_, engine| engine.replay_native_mounts());
        }
        host.initial_fullscreen = initial_fullscreen;
        if host.externally_paced() {
            host.os.show();
        }
        self.windows.insert(id, host);
        self.register_module_surface(id);
        self.lifecycle(HostLifecycleEvent::WindowAttached { window: id })?;
        self.refresh_viewport(id)
    }

    pub(super) fn detach_window(&mut self, id: SurfaceId) -> Result<(), String> {
        self.pending_windows.remove(&id);
        #[cfg(target_os = "android")]
        self.suspended_surfaces.remove(&id);
        self.app.runtime_mut().clear_module_native_surface(id);
        if let Some(host) = self.windows.remove(&id) {
            // Submitted commands can still refer to this window's surface. Retain it until
            // the shared queue reports completion.
            self.retired.push(host);
            self.retired.last_mut().expect("retiring window").retire();
            self.lifecycle(HostLifecycleEvent::WindowDetached { window: id })?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(super) fn suspend_window_surface(&mut self, id: SurfaceId) -> Result<(), String> {
        let Some(presentation) = self.windows.get(&id).map(SurfaceSession::replacement_presentation) else { return Ok(()) };
        self.detach_window(id)?;
        if self.app.runtime().surface(id).is_some() {
            self.suspended_surfaces.insert(id, presentation);
            self.pending_windows.insert(id);
        }
        if let (Some(device), Some(generation)) = (&self.device, &self.device_generation) {
            device.drain(generation);
        }
        self.retired.clear();
        Ok(())
    }

    pub(super) fn drain_commands(&mut self, os: &mut dyn OsHost) -> Result<(), String> {
        let ready = os.is_ready();
        if ready {
            for id in std::mem::take(&mut self.pending_windows) {
                self.create_window(os, id)?;
            }
        }
        let mut native_commands = Vec::new();
        for command in self.app.runtime_mut().take_host_commands() {
            match command {
                HostCommand::OpenSurface(id) if ready => self.create_window(os, id)?,
                HostCommand::OpenSurface(id) => {
                    self.pending_windows.insert(id);
                }
                HostCommand::CloseSurface(id) => {
                    self.detach_window(id)?;
                    self.presented_surfaces.remove(&id);
                    #[cfg(target_os = "android")]
                    self.suspended_surfaces.remove(&id);
                    os.retire_surface(id);
                }
                HostCommand::UpdateSurfaceChrome(update) => self.apply_surface_chrome(os, update)?,
                HostCommand::RequestAttention { window, attention } => {
                    let id = window.filter(|id| self.windows.contains_key(id)).or_else(|| {
                        self.windows.iter().find(|(_, host)| host.os.is_focused()).or_else(|| self.windows.iter().next()).map(|(&id, _)| id)
                    });
                    let window = id.and_then(|id| self.windows.get_mut(&id));
                    if let Some(host) = window {
                        os.request_user_attention(Some(&mut *host.os), attention);
                    } else {
                        os.request_user_attention(None, attention);
                    }
                }
                HostCommand::CommitSurfaceFrame { window, command } => native_commands.push((window, command)),
            }
        }
        self.drain_host_effects(os)?;
        self.synchronize(os)?;
        for (window, command) in native_commands {
            self.send_typed_native_command(window, command);
        }
        Ok(())
    }

    fn apply_surface_chrome(&mut self, os: &mut dyn OsHost, update: SurfaceChromeUpdate) -> Result<(), String> {
        match update {
            SurfaceChromeUpdate::Menus(menus) => os.set_menus(&menus),
            SurfaceChromeUpdate::AppBadge(badge) => os.set_app_badge(badge.as_deref()),
            SurfaceChromeUpdate::Presentation { window, title, color_scheme, material, status_bar, level } => {
                if let Some(host) = self.windows.get_mut(&window) {
                    host.os.apply_presentation(&title, color_scheme, material, status_bar, level);
                }
            }
            SurfaceChromeUpdate::Controls { window, chrome } => {
                if let Some(chrome_host) = self.windows.get_mut(&window).and_then(|host| host.os.chrome_host()) {
                    chrome_host.apply_window_chrome(&chrome);
                    self.refresh_viewport(window)?;
                }
            }
            SurfaceChromeUpdate::Geometry { window, mut geometry } => {
                if let Some(host) = self.windows.get_mut(&window)
                    && let Some(runtime) = self.app.runtime().surface(window)
                {
                    geometry.size = geometry.size.map(|size| constrained_size(size, runtime.options()));
                    if geometry.fullscreen.is_some() {
                        host.initial_fullscreen = false;
                    }
                    host.os.set_window_geometry(geometry);
                    self.refresh_viewport(window)?;
                }
            }
        }
        Ok(())
    }

    fn perform_surface_action(&mut self, os: &mut dyn OsHost, window: SurfaceId, action: SurfaceAction) -> Result<(), String> {
        if let SurfaceAction::OpenUrl(url) = action {
            os.open_url(&url);
            return Ok(());
        }
        let Some(host) = self.windows.get_mut(&window) else { return Ok(()) };
        match action {
            SurfaceAction::Focus => host.os.focus(),
            SurfaceAction::Minimize => host.os.minimize(),
            SurfaceAction::ToggleMaximize => {
                host.os.toggle_maximize();
                self.refresh_viewport(window)?;
            }
            SurfaceAction::StartWindowDrag => host.os.start_window_drag(),
            SurfaceAction::StartDragOut { contact, items } => {
                if host.os.start_drag_out(items)
                    && let Some(id) = contact
                {
                    self.dispatch(window, Input::Interaction(InteractionEvent::PointerCancel { id }))?;
                }
            }
            SurfaceAction::OpenUrl(_) => unreachable!("handled above"),
        }
        Ok(())
    }

    fn drain_host_effects(&mut self, os: &mut dyn OsHost) -> Result<(), String> {
        use octara::module::{HostEffect, HostEffectResult, HostOperation};

        for effect in self.app.runtime_mut().take_host_effects() {
            match effect {
                HostEffect::Cancel { anchor, ticket } => {
                    if let Some(host) = self.windows.get_mut(&anchor.surface) {
                        if let Some(cleanup) = host.request_cleanup.remove(&ticket) {
                            cleanup();
                        }
                        if let Some(modals) = host.os.modals() {
                            modals.dismiss_modal(ticket);
                        }
                    }
                }
                HostEffect::Invoke { anchor, ticket, operation } => {
                    let window = anchor.surface;
                    let host = self.windows.get_mut(&window);
                    match operation {
                        HostOperation::Modal(modal) => {
                            let unhandled = match host.and_then(|host| host.os.modals()) {
                                Some(modals) => modals.present_modal(ticket, modal),
                                None => Some(modal),
                            };
                            if let Some(modal) = unhandled {
                                os::complete_effect(&self.sender, window, ticket, ModalResult::dismissed(&modal));
                            }
                        }
                        HostOperation::Service(request) => {
                            if let Some(host) = host
                                && let Some(cleanup) = host.os.send_request(ticket, request.clone())
                            {
                                host.request_cleanup.insert(ticket, cleanup);
                                continue;
                            }
                            let outcome = match request {
                                PlatformService::ReadClipboard { accept } => {
                                    os.read_clipboard(accept).map_or(HostOutcome::Error(HostError::Unavailable), HostOutcome::Clipboard)
                                }
                                PlatformService::WriteClipboard { items } => {
                                    os.write_clipboard(&items).map_or_else(HostOutcome::Error, |()| HostOutcome::ClipboardWritten)
                                }
                                PlatformService::Print { .. } => HostOutcome::Error(HostError::Unavailable),
                            };
                            os::complete_effect(&self.sender, window, ticket, outcome);
                        }
                        HostOperation::TextActions(request) => {
                            if let Some(host) = host
                                && let Some(cleanup) = host.os.show_text_actions(ticket, request)
                            {
                                host.request_cleanup.insert(ticket, cleanup);
                                continue;
                            }
                            os::complete_effect(&self.sender, window, ticket, HostEffectResult::TextActions(None));
                        }
                        HostOperation::System(action) => {
                            self.perform_surface_action(os, window, action)?;
                            os::complete_effect(&self.sender, window, ticket, HostEffectResult::System);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn send_typed_native_command(&mut self, window: SurfaceId, command: TypedNativeCommand) {
        let runtime = self.app.runtime();
        let Some(window_runtime) = runtime.surface(window) else { return };
        let tree = window_runtime.tree();
        let node = command.id.node();
        if tree.is_live(node)
            && tree.native(node).is_some_and(|native| native.live)
            && let Some(host) = self.windows.get_mut(&window)
        {
            let dispatcher = runtime.module_dispatcher();
            if host.native_mounts.command(command, &dispatcher) && host.native_mounts.wants_display_tick() {
                host.request_frame();
            }
        }
    }

    pub(super) fn refresh_viewport(&mut self, window: SurfaceId) -> Result<(), String> {
        if let Some(host) = self.windows.get_mut(&window) {
            host.os.prepare_window_metrics();
            let viewport = host.viewport();
            let active = host.os.in_live_resize();
            let geometry = host.os.window_geometry(viewport.clone());
            let chrome = host.os.window_chrome();
            let chrome_changed = std::mem::replace(&mut host.chrome, chrome) != chrome;
            let Some(runtime) = self.app.runtime().surface(window) else { return Ok(()) };
            let geometry_changed = runtime.window_geometry() != geometry;
            let viewport_changed = runtime.options().viewport != viewport;
            if viewport_changed {
                // Fence the prior publication only when the runtime is about to receive new geometry.
                // AppKit can report a settled viewport again when the display tick configures its surface.
                if let Some(engine) = runtime.host_engine::<octara_pipeline::SceneProjector>() {
                    engine.invalidate_geometry();
                }
            }
            if active || runtime.in_live_resize() {
                let viewport_changed = viewport_changed || runtime.in_live_resize() != active;
                let keyboard_open = host.os.scene().is_some_and(|scene| scene.keyboard_open());
                let inputs = [
                    geometry_changed.then_some(HostReply::GeometryChanged(geometry)),
                    viewport_changed.then_some(HostReply::LiveResize { viewport, active }),
                    chrome_changed.then_some(HostReply::ChromeChanged(chrome)),
                ];
                if inputs.iter().all(Option::is_none) {
                    return Ok(());
                }
                // The geometry and viewport belong to one display tick. Settle them
                // together so native resize cannot publish an intermediate layout.
                self.flush_frame_input(None)?;
                let time = self.input_time();
                self.app.runtime_mut().set_keyboard_open(window, keyboard_open);
                let inputs = inputs.into_iter().flatten().map(Input::Host);
                if let Some(hook) = &mut self.hook {
                    for input in inputs.clone() {
                        hook.before_input(&self.app, window, &input);
                    }
                }
                let inputs = inputs.map(|input| TimedPacket::at(input, None));
                return match tracing::dispatch_frame_inputs(&mut self.app, &mut self.hook, window, inputs, time, Some(keyboard_open)) {
                    Ok(_) | Err(AppError::UnknownSurface(_)) => Ok(()),
                    Err(error) => Err(error.to_string()),
                };
            }
            if geometry_changed {
                self.dispatch(window, Input::Host(HostReply::GeometryChanged(geometry)))?;
            }
            if self.app.runtime().surface(window).is_some_and(|runtime| runtime.options().viewport != viewport) {
                self.dispatch(window, Input::Host(HostReply::ViewportChanged(viewport)))?;
            }
            if chrome_changed {
                self.dispatch(window, Input::Host(HostReply::ChromeChanged(chrome)))?;
            }
        }
        Ok(())
    }

    fn synchronize(&mut self, os: &mut dyn OsHost) -> Result<(), String> {
        let mut upcoming = Vec::new();
        os.drain_platform_events(&mut upcoming);
        let runtime = self.app.runtime_mut();
        let dispatcher = runtime.module_dispatcher();
        for host in self.windows.values_mut() {
            let Some(engine) = runtime.surface(host.id).and_then(|window| window.host_engine::<octara_pipeline::SceneProjector>()) else {
                continue;
            };
            if engine.latest().is_some_and(|frame| Some(frame.number) != host.synchronized) {
                host.synchronize_native(runtime, &dispatcher);
                host.os.update_accessibility(runtime);
                let window = runtime.surface(host.id).expect("attached runtime window");
                let engine = window.host_engine::<octara_pipeline::SceneProjector>().expect("native window engine");
                let frame = engine.latest().expect("settled native frame");
                host.synchronize(window, frame);
                let tree = window.tree();
                for id in tree.native_nodes() {
                    let native = tree.native(id).expect("indexed native");
                    let live = host.native_mounts.contains(id.into());
                    if live != native.live {
                        upcoming.push(HostEvent {
                            window: host.id,
                            input: Input::Host(HostReply::NativeLive { target: tree.guard(id), live }),
                        });
                    }
                }
                for request in &frame.measurements {
                    if let Some(size) = runtime.native_views().measure_props(request).or_else(|| host.native_mounts.measure(request)) {
                        upcoming.push(HostEvent {
                            window: host.id,
                            input: Input::Host(HostReply::NativeMeasurement { ticket: request.ticket, size }),
                        });
                    }
                }
            }
            let mut input = Vec::new();
            if let Some(scene) = host.os.scene() {
                scene.drain_scene_events(&mut input);
            }
            host.os.text_input().drain_text_input(&mut input);
            upcoming.extend(input.into_iter().map(|input| HostEvent { window: host.id, input }));
        }
        if !upcoming.is_empty() {
            for HostEvent { window, input } in upcoming {
                self.dispatch(window, input)?;
            }
            self.sender.send_event(PlatformEvent::UserWake);
        }
        Ok(())
    }
}

fn constrained_size(mut size: Size, options: &SurfaceOptions) -> Size {
    if size.width.is_finite() && size.height.is_finite() && size.width > 0.0 && size.height > 0.0 {
        if let Some(max) = options.max_size {
            size.width = size.width.min(max.width);
            size.height = size.height.min(max.height);
        }
        if let Some(min) = options.min_size {
            size.width = size.width.max(min.width);
            size.height = size.height.max(min.height);
        }
    }
    size
}
