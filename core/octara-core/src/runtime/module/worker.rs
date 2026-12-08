use super::*;
use std::collections::hash_map::Entry;
use std::sync::Arc;

pub(super) type WorkerHandler = Box<dyn Fn(Box<dyn Any>, &mut ModuleCallCx<'_>) -> Result<(), ModuleError>>;

impl ModuleInstallCx<'_> {
    /// Register an effect declared with `execution = "worker_pool"` for this module.
    /// The runtime hands owned requests to the application's task pool in the
    /// selected QoS lane. The inline pool runs jobs on the application thread.
    /// A call without a registered worker handler returns [`ModuleError::Unavailable`].
    /// The handler receives no native surface or application-thread context.
    /// Completion runs on the application thread and is suppressed if the scope
    /// retires or the ticket is cancelled. Work already running can finish.
    pub fn register_worker<C: HostEffectCall + Send>(
        &mut self,
        qos: WorkerQos,
        run: impl Fn(C) -> Result<C::Output, ModuleError> + Send + Sync + 'static,
    ) -> Result<(), ModuleError>
    where
        C::Output: Send,
    {
        if C::MODULE != self.module || C::EXECUTION != HostEffectExecution::WorkerPool {
            return Err(ModuleError::InvalidArgs("worker registration requires a worker effect owned by this module".into()));
        }
        let Entry::Vacant(entry) = self.workers.entry(TypeId::of::<C>()) else {
            return Err(ModuleError::InvalidArgs(format!("worker handler for {}.{} is already registered", C::MODULE.0, C::METHOD)));
        };
        let run = Arc::new(run);
        entry.insert(Box::new(move |request, cx| {
            let request = cx.downcast::<C>(request)?;
            let run = run.clone();
            cx.run_worker::<C>(cx.ticket, qos, move || run(request))
        }));
        Ok(())
    }
}
