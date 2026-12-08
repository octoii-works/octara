use super::*;

impl WriteCx<'_> {
    /// Cancel an outstanding call from this surface. Cancellation suppresses its completion.
    pub fn cancel_module_call(&mut self, ticket: CallTicket) {
        self.world.module_work.cancellations.push((self.window, ticket));
    }
}

impl AppRuntime {
    pub(crate) fn host_effects(&self) -> impl Iterator<Item = &HostEffect> {
        self.modules.staged_effects.iter().chain(&self.modules.published_effects)
    }

    pub fn take_host_effects(&mut self) -> Vec<HostEffect> {
        std::mem::take(&mut self.modules.published_effects)
    }

    pub(crate) fn publish_host_effects(&mut self) {
        self.modules.published_effects.append(&mut self.modules.staged_effects);
    }

    /// Resolve a built-in effect on the host thread. The normal module state
    /// checks the ticket, surface, result type, and originating scope.
    pub fn complete_host_effect(
        &mut self,
        surface: SurfaceId,
        ticket: CallTicket,
        outcome: HostEffectResult,
    ) -> Result<CycleReceipt, AppError> {
        self.require_active()?;
        if self.modules.pending.get(&ticket).and_then(|call| call.host_effect).is_none_or(|anchor| anchor.surface != surface) {
            return Ok(CycleReceipt::default());
        }
        let outcome: Box<dyn Any> = match outcome {
            HostEffectResult::Service(outcome) => Box::new(outcome),
            HostEffectResult::Modal(outcome) => Box::new(outcome),
            HostEffectResult::TextActions(outcome) => Box::new(outcome),
            HostEffectResult::System => Box::new(()),
        };
        self.guarded(|app| {
            if !app.resolve_module_call(ticket, None, Ok(outcome)) {
                return Ok(CycleReceipt::default());
            }
            app.run_cycle(None).map(|receipt| CycleReceipt { delivered: true, handled: true, ..receipt })
        })
    }

    pub(super) fn cancel_requested_calls(&mut self) {
        for (surface, ticket) in std::mem::take(&mut self.world.module_work.cancellations) {
            self.world.module_work.requests.retain(|request| request.ticket != ticket || request.pending.window != surface);
            if let Entry::Occupied(entry) = self.modules.pending.entry(ticket)
                && entry.get().window == surface
            {
                let pending = entry.remove();
                self.cancel_pending_call(ticket, pending);
            }
        }
    }

    pub(super) fn cancel_pending_call(&mut self, ticket: CallTicket, pending: PendingCall) {
        if let Some(task) = pending.task {
            self.tasks.cancel(task);
        }
        if let Some(module) = self.modules.modules.get_mut(&pending.call.module) {
            module.cancel(ticket);
        }
        if let Some(anchor) = pending.host_effect {
            let staged = &mut self.modules.staged_effects;
            let published = &mut self.modules.published_effects;
            let len = staged.len() + published.len();
            let retain = |effect: &HostEffect| !matches!(effect, HostEffect::Invoke { ticket: candidate, .. } if *candidate == ticket);
            staged.retain(retain);
            published.retain(retain);
            if staged.len() + published.len() == len {
                staged.push(HostEffect::Cancel { anchor, ticket });
            }
        }
    }

    pub(super) fn discard_unpublished_effects(&mut self) {
        self.modules.staged_effects.retain(|effect| {
            if let HostEffect::Invoke { ticket, .. } = effect {
                self.modules.pending.remove(ticket);
                false
            } else {
                true
            }
        });
    }
}
