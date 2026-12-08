use super::*;

impl AppRuntime {
    pub(crate) fn dispatch_module_requests(&mut self) {
        self.cancel_requested_calls();
        let requests = std::mem::take(&mut self.world.module_work.requests);
        for Request { ticket, mut pending, payload } in requests {
            if !pending.is_live(&self.world) {
                continue;
            }
            let call = pending.call;
            let anchor = pending.anchor.filter(|anchor| self.windows.contains_key(&anchor.surface));
            let window = anchor.map(|anchor| anchor.surface).or(pending.window);
            if self.observes_modules() {
                self.observe_call(ModuleObservationKind::Call, call, ticket, || (call.args)(&*payload));
            }
            let result = if pending.anchor.is_some() && anchor.is_none() {
                Some(Err(ModuleError::Unavailable))
            } else if let Some(stub) = self.modules.stubs.get_mut(&call.id) {
                Some(stub(payload))
            } else if let Some(clone) = call.clone_output
                && let Some(cached) = self.modules.cached_outputs.get(&call.id)
            {
                Some(Ok(clone(&**cached)))
            } else {
                self.start_module_call(ticket, &mut pending, payload, anchor, window)
            };

            if let Some(result) = result {
                self.finish_module_call(ticket, pending, result);
            } else {
                self.modules.pending.insert(ticket, pending);
            }
        }
    }

    fn start_module_call(
        &mut self,
        ticket: CallTicket,
        pending: &mut PendingCall,
        payload: Box<dyn Any>,
        anchor: Option<SurfaceAnchor>,
        window: Option<SurfaceId>,
    ) -> Option<ErasedResult> {
        let call = pending.call;
        let dispatcher = self.module_dispatcher();
        let host = self.modules.host_kind();
        let native_surface = window.and_then(|window| self.modules.native_surfaces.get(&window).copied());
        let mut result = None;
        let tasks = self.tasks.spawner();
        let mut cx = ModuleCallCx {
            call,
            anchor,
            host_effects: &mut self.modules.staged_effects,
            host_effect: &mut pending.host_effect,
            validate: &mut pending.validate,
            reply: &mut result,
            dispatcher,
            host,
            window,
            native_surface,
            ticket,
            scope: pending.scope,
            caller: pending.lifetime.clone(),
            tasks: &tasks,
            task: &mut pending.task,
        };
        match call.execution {
            HostEffectExecution::Main => {
                let Some(module) = self.modules.modules.get_mut(&call.module) else { return Some(Err(ModuleError::Unavailable)) };
                module.call(ticket, payload, &mut cx);
                result
            }
            HostEffectExecution::WorkerPool => {
                let Some(worker) = self.modules.workers.get(&call.id) else { return Some(Err(ModuleError::Unavailable)) };
                worker(payload, &mut cx).err().map(Err)
            }
        }
    }

    pub(super) fn finish_module_call(&mut self, ticket: CallTicket, pending: PendingCall, mut result: ErasedResult) {
        let call = pending.call;
        if result.as_ref().is_ok_and(|value| (**value).type_id() != call.output) {
            result = Err(type_mismatch());
        }
        if let (Ok(value), Some(clone)) = (&result, call.clone_output)
            && !self.modules.stubs.contains_key(&call.id)
        {
            self.modules.cached_outputs.entry(call.id).or_insert_with(|| clone(&**value));
        }
        if self.observes_modules() {
            self.observe_call(ModuleObservationKind::Reply, call, ticket, || match &result {
                Ok(value) => (call.inspect_output)(&**value),
                Err(error) => serde_json::to_value(error).ok(),
            });
        }
        (pending.completion)(&mut self.module_write(pending.scope, pending.window), result);
    }

    fn observe_call(
        &mut self,
        kind: ModuleObservationKind,
        call: CallMetadata,
        ticket: CallTicket,
        inspect: impl FnOnce() -> Option<Value>,
    ) {
        self.observe_module(ModuleObservation {
            at: self.now(),
            kind,
            module: call.module.0.into(),
            name: call.name.into(),
            ticket: Some(ticket),
            payload: if call.sensitive { Some(Value::from(crate::model::inspect::privacy::REDACTION_MARKER)) } else { inspect() },
        });
    }
}
