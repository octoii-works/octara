use super::*;

impl AppRuntime {
    pub(super) fn deliver_module_event(&mut self, metadata: EventMetadata, payload: &dyn Any) {
        if self.observes_modules() {
            self.observe_module(ModuleObservation {
                at: self.now(),
                kind: ModuleObservationKind::Event,
                module: metadata.module.0.into(),
                name: metadata.name.into(),
                ticket: None,
                payload: if metadata.sensitive {
                    Some(Value::from(crate::model::inspect::privacy::REDACTION_MARKER))
                } else {
                    (metadata.inspect)(payload)
                },
            });
        }
        self.broadcast(metadata.id, payload);
    }

    pub(crate) fn deliver_lifecycle(&mut self, event: &HostLifecycleEvent) {
        let window = match event {
            HostLifecycleEvent::WindowAttached { window }
            | HostLifecycleEvent::WindowDetached { window }
            | HostLifecycleEvent::FirstFramePresented { window } => self.windows.contains_key(window).then_some(*window),
            _ => None,
        };
        let scope = window.map_or_else(|| self.world.root_scope(), |window| self.windows[&window].scope);
        let dispatcher = self.module_dispatcher();
        let host = self.modules.host_kind();
        let write = self.world.write(scope, window).with_tasks(self.tasks.spawner()).with_commands(&mut self.commands);
        let mut cx = ModuleLifecycleCx { write, dispatcher, host };
        self.modules.lifecycle_hooks.dispatch(event, &mut cx);
        for module in self.modules.modules.values_mut() {
            module.on_lifecycle(event, &mut cx);
        }
        self.broadcast(TypeId::of::<HostLifecycleEvent>(), event);
    }

    fn broadcast(&mut self, event: TypeId, payload: &dyn Any) {
        let subscriptions = std::mem::take(&mut self.world.module_work.subscriptions);
        for subscription in &subscriptions {
            if subscription.event == event && self.world.is_scope_alive(subscription.scope) {
                (subscription.callback)(&mut self.module_write(subscription.scope, subscription.window), payload);
            }
        }
        self.world.module_work.subscriptions = subscriptions;
    }

    pub(super) fn module_write(&mut self, scope: ScopeId, window: Option<SurfaceId>) -> WriteCx<'_> {
        if let Some(surface) = window.and_then(|id| self.windows.get(&id)) {
            return surface.write(&mut self.world, scope, self.tasks.spawner(), &mut self.commands);
        }
        self.world.write(scope, window).with_tasks(self.tasks.spawner()).with_commands(&mut self.commands)
    }
}
