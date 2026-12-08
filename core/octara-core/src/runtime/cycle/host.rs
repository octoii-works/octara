//! Route host replies and apply application commands at the cycle boundary.

use super::{AppError, AppRuntime, Routed};
use crate::model::inspect::telemetry::CpuTimer;
use crate::model::interaction::input::{BackPhase, KeyEvent};
use crate::model::scene::geometry::Vec2;
use crate::model::scene::identity::{NativeId, SurfaceId};
use crate::model::surface::host::{HostCommand, HostReply, SurfaceChromeUpdate};
use crate::model::surface::native::TypedNativeEvent;
use crate::model::surface::system::UrlPayload;
use crate::runtime::app::{AppCommand, Input};
use crate::runtime::arena::ScopeId;
use crate::runtime::module::{ModuleObservation, ModuleObservationKind};
use crate::runtime::surface::{HandlerEvent, HandlerOutcome};
use crate::tree::editor::EditorSession;
use crate::tree::tables::{HandlerId, HandlerKind};
use crate::tree::{NodeId, NodeRef, RuntimeOp, ScrollUpdate};
use std::collections::VecDeque;

impl AppRuntime {
    /// Whether the window has a close guard in a live scope.
    pub fn has_window_close_request(&self, window: SurfaceId) -> bool {
        self.windows.get(&window).is_some_and(|window| window.authoring.close_request(&self.world).is_some())
    }

    /// Run the close guard when the host owns the close decision. Apply its effects on the next cycle.
    pub fn check_window_close(&mut self, window: SurfaceId) -> Result<bool, AppError> {
        self.require_active()?;
        if !self.windows.contains_key(&window) {
            return Err(AppError::UnknownSurface(window));
        }
        Ok(self.guarded(|app| app.invoke_close_request(window)))
    }

    fn invoke_close_request(&mut self, window: SurfaceId) -> bool {
        let callback = self.windows[&window].authoring.close_request(&self.world);
        callback.is_none_or(|(scope, callback)| callback(&mut self.write(scope, window)))
    }

    pub(super) fn route_host(&mut self, id: SurfaceId, reply: HostReply, routed: &mut VecDeque<Routed>) -> bool {
        match reply {
            reply @ (HostReply::ViewportChanged(_) | HostReply::LiveResize { .. }) => {
                let window = self.windows.get_mut(&id).expect("known window");
                let viewport = match reply {
                    HostReply::LiveResize { viewport, active } => {
                        if window.live_resize != active {
                            window.live_resize = active;
                            window.engine.set_live_resize(active);
                            window.force_project = true;
                        }
                        viewport
                    }
                    HostReply::ViewportChanged(viewport) => viewport,
                    _ => unreachable!(),
                };
                if window.options.viewport != viewport {
                    window.options.viewport = viewport.clone();
                    window.viewport_rev.0 = window.viewport_rev.0.checked_add(1).expect("viewport revision exhausted");
                    window.force_project = true;
                    let breakpoint = window.tree.theme().breakpoint_of(viewport.size.width);
                    let mut write = self.world.write(window.scope, Some(id));
                    let width = viewport.size.width;
                    let scale = viewport.scale;
                    window.env.update_viewport(&mut write, &viewport, window.tree.theme());
                    write.set_if_changed(window.viewport_source, viewport);
                    let touch = window.options.touch;
                    self.apply_operation(id, RuntimeOp::SetViewportScale(scale), routed);
                    self.apply_operation(id, RuntimeOp::SetViewportContext { breakpoint, width, touch }, routed);
                }
                true
            }
            HostReply::ChromeChanged(chrome) => {
                let window = &self.windows[&id];
                self.world.write(window.scope, Some(id)).set_if_changed(window.chrome_source, chrome);
                true
            }
            HostReply::GeometryChanged(geometry) => {
                let window = self.windows.get_mut(&id).expect("known window");
                if window.geometry.position != geometry.position {
                    window.arbiter.window_moved();
                }
                window.geometry = geometry;
                self.world.write(window.scope, Some(id)).set_if_changed(window.geometry_source, geometry);
                true
            }
            HostReply::SystemPreferencesChanged(preferences) => {
                self.update_system_preferences(preferences);
                true
            }
            HostReply::CloseRequested => {
                if self.invoke_close_request(id) {
                    self.commands.queued.push_back(AppCommand::Close(id));
                }
                true
            }
            HostReply::FocusChanged { target, visible } => {
                let node = target.and_then(|target| target.node());
                self.apply_operation(id, RuntimeOp::SetFocus { node, visible }, routed);
                if let Some(window) = self.windows.get_mut(&id)
                    && window.tree.focus() != node
                {
                    window.force_project = true;
                }
                true
            }
            HostReply::ScrollChanged { target, offset, at_end } => {
                let window = self.windows.get_mut(&id).expect("known window");
                let Some(node) = target.node() else { return false };
                let Some(slot) = window.tree.scroll(node).filter(|slot| slot.requested.is_none() && slot.offset != offset) else {
                    return false;
                };
                if !offset.x.is_finite() || !offset.y.is_finite() {
                    return false;
                }
                if offset.y < slot.offset.y && !at_end {
                    window.apply(RuntimeOp::ReleaseFollowTail { node });
                } else if offset.y > slot.offset.y && at_end {
                    window.apply(RuntimeOp::ResumeFollowTail { node });
                }
                window.apply_external_scroll(node, offset);
                true
            }
            HostReply::FilesDropped { target, files } => {
                let Some(handler) = self.windows[&id].file_drop_handler(target) else { return false };
                if files.is_empty() {
                    return false;
                }
                self.invoke(id, handler, HandlerEvent::FileDrop(&files));
                true
            }
            HostReply::Paste(event) => self.deliver_paste(id, None, event, routed),
            HostReply::MenuCommand { name, chord } => {
                if chord.is_some()
                    && EditorSession::active(&self.windows[&id].tree).is_some_and(|session| session.editor().composition().is_some())
                {
                    return true;
                }
                self.invoke_command(id, &name)
            }
            HostReply::ChromeAction { window, action } => {
                if window != id {
                    return false;
                }
                let Some(window) = self.windows.get(&id) else { return false };
                let handlers: Vec<_> = window.authoring.chrome_actions.iter().rev().cloned().collect();
                handlers
                    .into_iter()
                    .any(|(scope, handler)| self.world.is_scope_alive(scope) && handler(&mut self.write(scope, id), &action))
            }
            HostReply::CapabilitiesChanged { capabilities, metrics } => {
                self.update_host_capabilities(capabilities, metrics);
                true
            }
            HostReply::ExitFinished(ticket) => {
                let window = self.windows.get_mut(&id).expect("reply window");
                if !window.tree.accepts_exit(ticket) {
                    return false;
                }
                let previous = window.tree.focus();
                window.finish_exit(&mut self.world, ticket);
                Self::note_focus(window, previous, routed);
                true
            }
            HostReply::NativeLive { target, live } => {
                let Some(node) = target.node().filter(|_| self.windows[&id].tree.contains_target(target)) else { return false };
                self.apply_operation(id, RuntimeOp::SetNativeLive { node, live }, routed);
                true
            }
            HostReply::DocumentSelection { selection } => {
                let Some((target, [anchor, focus])) = selection else { return self.clear_document_selection(id, routed) };
                let tree = &self.windows[&id].tree;
                let Some(region) = target.node().filter(|_| tree.contains_target(target)) else { return false };
                let selection = [(anchor.node, anchor.offset), (focus.node, focus.offset)];
                if selection[0] == selection[1] || !tree.valid_doc_selection(region, selection) {
                    return false;
                }
                if tree.doc_selection(region) != Some(selection) {
                    self.set_document_selection(id, region, selection, routed);
                }
                true
            }
            HostReply::SemanticAction { target, action } => self.route_semantic(id, target, action, routed),
            HostReply::ActivateRequested { target } => self.activate_guarded(id, target),
            HostReply::ContextMenuRequested { target } => {
                target.node().is_some_and(|node| self.windows[&id].tree.is_interactive(node) && self.context_menu(id, node, None))
            }
            reply @ HostReply::NativeMeasurement { .. } => {
                let window = self.windows.get_mut(&id).expect("known window");
                let accepted = window.engine.accept_native_reply(&reply);
                window.force_project |= accepted;
                accepted
            }
        }
    }

    pub(crate) fn route_typed_native_event(&mut self, window: SurfaceId, id: NativeId, incarnation: u64, event: TypedNativeEvent) -> bool {
        if event.incarnation != incarnation {
            return false;
        }
        let started = self.frame_telemetry_enabled().then(CpuTimer::start);
        let Some(state) = self.windows.get(&window) else { return false };
        let node = id.node();
        let Some(view) = state.tree.native(node) else { return false };
        if state.settled.is_none() || !state.tree.is_live(node) || view.props.is_none() {
            return false;
        }
        if self.observes_modules() {
            self.observe_module(ModuleObservation {
                at: self.now(),
                kind: ModuleObservationKind::NativeEvent,
                module: view.kind.into(),
                name: event.name.into(),
                ticket: None,
                payload: event.inspect.clone(),
            });
        }
        let consumed = self.invoke_node(window, node, HandlerKind::Native, HandlerEvent::TypedNative(&event)).consumed;
        if let Some(started) = started {
            self.record_frame_ingress(window, started.elapsed());
        }
        consumed
    }

    pub(super) fn invoke_node(&mut self, id: SurfaceId, node: NodeId, kind: HandlerKind, event: HandlerEvent<'_>) -> HandlerOutcome {
        let handler = self.windows.get(&id).and_then(|window| window.tree.handler(node, kind));
        handler.map_or_default(|handler| self.invoke(id, handler, event))
    }

    pub(super) fn invoke(&mut self, id: SurfaceId, handler: HandlerId, event: HandlerEvent<'_>) -> HandlerOutcome {
        let Some(window) = self.windows.get(&id) else { return HandlerOutcome::default() };
        let Some(callback) = window.handlers.get(&handler) else {
            return HandlerOutcome::default();
        };
        let scope = callback.scope;
        if !self.world.is_scope_alive(scope) {
            return HandlerOutcome::default();
        }
        (callback.call)(&mut window.write(&mut self.world, scope, self.tasks.spawner(), &mut self.commands), &event)
    }

    pub(super) fn write(&mut self, scope: ScopeId, window: SurfaceId) -> crate::runtime::WriteCx<'_> {
        self.windows[&window].write(&mut self.world, scope, self.tasks.spawner(), &mut self.commands)
    }

    pub(super) fn invoke_shortcut(&mut self, id: SurfaceId, key: KeyEvent) -> bool {
        let window = &self.windows[&id];
        let Some((scope, callback)) = window.authoring.shortcut(&self.world, key, window.shortcut_modifier) else {
            return false;
        };
        callback(&mut window.write(&mut self.world, scope, self.tasks.spawner(), &mut self.commands));
        true
    }

    pub(super) fn invoke_open_url(&mut self, id: SurfaceId, url: &UrlPayload) -> bool {
        let window = &self.windows[&id];
        window.authoring.open_urls.iter().rev().any(|&(scope, ref callback)| {
            self.world.is_scope_alive(scope)
                && callback(&mut window.write(&mut self.world, scope, self.tasks.spawner(), &mut self.commands), url)
        })
    }

    pub(super) fn invoke_command(&mut self, id: SurfaceId, name: &str) -> bool {
        let handler = self.windows.get(&id).and_then(|window| window.named_command(name));
        handler.is_some_and(|(_, handler)| self.invoke(id, handler, HandlerEvent::Command(name)).consumed)
    }

    pub(super) fn back_gesture(&mut self, id: SurfaceId, token: u64, phase: BackPhase) -> bool {
        let state = self.windows.get_mut(&id).expect("known window");
        let candidate = state.named_command("navigation.back").map(|(_, handler)| (token, handler));
        match phase {
            BackPhase::Started => {
                state.back = candidate;
                self.world.write(state.scope, Some(id)).set_if_changed(state.env.back_progress, candidate.map(|_| 0.0));
                candidate.is_some()
            }
            BackPhase::Progress(progress) => {
                if !progress.is_finite() || candidate.is_none() || state.back != candidate {
                    return false;
                }
                self.world.write(state.scope, Some(id)).set_if_changed(state.env.back_progress, Some(progress.clamp(0.0, 1.0)));
                true
            }
            BackPhase::Cancelled => {
                if state.back.is_some_and(|(id, _)| id == token) {
                    state.back = None;
                    self.world.write(state.scope, Some(id)).set_if_changed(state.env.back_progress, None);
                    true
                } else {
                    false
                }
            }
            BackPhase::Completed => {
                if state.back.is_none_or(|(id, _)| id != token) {
                    return false;
                }
                let started = state.back.take();
                self.world.write(state.scope, Some(id)).set_if_changed(state.env.back_progress, None);
                candidate
                    .filter(|candidate| started == Some(*candidate))
                    .is_some_and(|(_, handler)| self.invoke(id, handler, HandlerEvent::Command("navigation.back")).consumed)
            }
        }
    }

    pub(super) fn drain_commands(&mut self, routed: &mut VecDeque<Routed>) {
        let queued = std::mem::take(&mut self.commands.queued);
        for command in queued {
            match command {
                AppCommand::Open { id, options, root, surface_owner } => self.insert_surface(id, *options, root, surface_owner),
                AppCommand::Close(id) => self.remove_surface(id),
                AppCommand::TransitionAnchor { surface, id, rect } => {
                    if self.surface_tree().contains(surface) {
                        self.transition_anchors.update(id, surface, rect);
                    }
                }
                AppCommand::SurfaceGeometry { window, geometry } => {
                    if self.windows.contains_key(&window) {
                        self.staged_host.push(HostCommand::UpdateSurfaceChrome(SurfaceChromeUpdate::Geometry { window, geometry }));
                    }
                }
                AppCommand::SurfacePresentation { window, update } => {
                    if let Some(window) = self.windows.get_mut(&window) {
                        update.apply(window.pending_presentation.get_or_insert_with(|| window.options.presentation.clone()));
                    }
                }
                AppCommand::SetTaskbarProgress { window, progress } => {
                    if let Some(state) = self.windows.get_mut(&window) {
                        state.pending_chrome.get_or_insert_with(|| state.options.chrome.clone()).taskbar_progress = progress;
                    }
                }
                AppCommand::SetSurfaceChrome { window, chrome } => {
                    if let Some(window) = self.windows.get_mut(&window) {
                        window.pending_chrome = Some(*chrome);
                    }
                }
                AppCommand::SetAppBadge(badge) => self.app_badge = badge,
                AppCommand::RequestUserAttention { window, attention } => {
                    self.staged_host.push(HostCommand::RequestAttention { window, attention });
                }
                AppCommand::Focus { window, test_id } => {
                    let target = if let Some(test_id) = test_id {
                        let Some(state) = self.windows.get(&window) else { continue };
                        let [node] = state.tree.named_nodes(&test_id) else { continue };
                        Some(*node)
                    } else {
                        None
                    };
                    self.apply_operation(window, RuntimeOp::SetFocus { node: target, visible: true }, routed);
                }
                AppCommand::Command { window, name, after_commit } => {
                    if after_commit {
                        routed.push_back(Routed::Command(window, name));
                    } else {
                        self.invoke_command(window, &name);
                    }
                }
                AppCommand::Scroll { window, node, offset } => {
                    self.apply_operation(
                        window,
                        RuntimeOp::UpdateScroll { node, update: ScrollUpdate::Request { target: offset } },
                        routed,
                    );
                }
                AppCommand::ScrollEnd { window, container } => {
                    let Some(state) = self.windows.get(&window) else { continue };
                    let [node] = state.tree.named_nodes(&container) else { continue };
                    let Some(scroll) = state.tree.scroll(*node) else { continue };
                    let node = *node;
                    let target = Vec2::new(scroll.offset.x, f32::MAX);
                    self.apply_operation(window, RuntimeOp::ResumeFollowTail { node }, routed);
                    self.apply_operation(window, RuntimeOp::UpdateScroll { node, update: ScrollUpdate::Request { target } }, routed);
                }
                AppCommand::Reveal { window, container, key } => {
                    let Some(state) = self.windows.get(&window) else { continue };
                    let [container] = state.tree.named_nodes(&container) else { continue };
                    let callback = state.reveal.iter().find(|entry| {
                        matches!(
                            entry.node, NodeRef::Existing { id, .. } if id == *container
                        ) && self.world.is_scope_alive(entry.scope)
                    });
                    if let Some(callback) = callback {
                        let offset = state.scroll_state_at(*container, self.now()).map_or_else(Vec2::default, |scroll| scroll.offset);
                        let mut write = state.write(&mut self.world, callback.scope, self.tasks.spawner(), &mut self.commands);
                        (callback.call)(&mut write, key.as_ref(), offset);
                    }
                }
                AppCommand::SearchMarks(window, region, marks) => {
                    self.apply_operation(window, RuntimeOp::SearchMarks { region, marks }, routed);
                }
                AppCommand::EditorEdit { window, event } => routed.push_back(Routed::input(window, Input::Editor(event))),
                AppCommand::Paste { window, target, event } => {
                    self.deliver_paste(window, Some(target), event, routed);
                }
                AppCommand::TypedNativeCommand { window, command } => {
                    self.staged_host.push(HostCommand::CommitSurfaceFrame { window, command });
                }
            }
        }
    }
}
