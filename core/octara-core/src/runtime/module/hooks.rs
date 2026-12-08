//! App-thread hooks for operating-system lifecycle events.

use super::{HostLifecycleEvent, ModuleLifecycleCx};

/// Dispatch order for lifecycle hooks. Higher values run first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostLifecyclePriority(i32);

impl HostLifecyclePriority {
    /// The priority used by hooks that leave priority unspecified.
    pub const NORMAL: Self = Self(0);

    pub const fn new(value: i32) -> Self {
        Self(value)
    }
}

/// A module-owned lifecycle observer installed for the life of the app.
///
/// Hooks run synchronously on the application's UI thread. Use the context's
/// dispatcher to queue follow-up events.
pub trait HostLifecycleHook: 'static {
    /// Evaluated once when the hook is registered.
    fn priority(&self) -> HostLifecyclePriority {
        HostLifecyclePriority::NORMAL
    }

    /// Receives the same lifecycle event and write context as other hooks in this dispatch.
    fn on_lifecycle(&mut self, event: &HostLifecycleEvent, cx: &mut ModuleLifecycleCx<'_>);
}

/// Owns the app's installed hooks and preserves registration order within each priority.
#[derive(Default)]
pub(super) struct HostLifecycleHooks {
    hooks: Vec<RegisteredHook>,
}

struct RegisteredHook {
    priority: HostLifecyclePriority,
    hook: Box<dyn HostLifecycleHook>,
}

impl HostLifecycleHooks {
    pub(super) fn register(&mut self, hook: Box<dyn HostLifecycleHook>) {
        let priority = hook.priority();
        let index = self.hooks.partition_point(|entry| entry.priority >= priority);
        self.hooks.insert(index, RegisteredHook { priority, hook });
    }

    pub(super) fn dispatch(&mut self, event: &HostLifecycleEvent, cx: &mut ModuleLifecycleCx<'_>) {
        for entry in &mut self.hooks {
            entry.hook.on_lifecycle(event, cx);
        }
    }

    pub(super) fn clear(&mut self) {
        self.hooks.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::runtime::{ReactiveWorld, module::HostSurfaceKind};

    struct Recorder {
        label: &'static str,
        priority: HostLifecyclePriority,
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl HostLifecycleHook for Recorder {
        fn priority(&self) -> HostLifecyclePriority {
            self.priority
        }

        fn on_lifecycle(&mut self, event: &HostLifecycleEvent, cx: &mut ModuleLifecycleCx<'_>) {
            assert_eq!(*event, HostLifecycleEvent::WillTerminate);
            assert_eq!(cx.host_kind(), HostSurfaceKind::Headless);
            self.calls.lock().unwrap().push(self.label);
        }
    }

    #[test]
    fn dispatches_highest_priority_first_and_is_fifo_for_ties() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut hooks = HostLifecycleHooks::default();
        for (label, priority) in [("low", i32::MIN), ("first high", i32::MAX), ("normal", 0), ("second high", i32::MAX)] {
            hooks.register(Box::new(Recorder { label, priority: HostLifecyclePriority::new(priority), calls: calls.clone() }));
        }

        let mut world = ReactiveWorld::new();
        let mut cx = ModuleLifecycleCx {
            write: world.write(world.root_scope(), None),
            dispatcher: Default::default(),
            host: HostSurfaceKind::Headless,
        };
        hooks.dispatch(&HostLifecycleEvent::WillTerminate, &mut cx);
        assert_eq!(&*calls.lock().unwrap(), &["first high", "second high", "normal", "low"]);

        calls.lock().unwrap().clear();
        hooks.register(Box::new(Recorder { label: "third high", priority: HostLifecyclePriority::new(i32::MAX), calls: calls.clone() }));
        hooks.dispatch(&HostLifecycleEvent::WillTerminate, &mut cx);
        assert_eq!(&*calls.lock().unwrap(), &["first high", "second high", "third high", "normal", "low"]);

        hooks.clear();
        assert_eq!(Arc::strong_count(&calls), 1);
    }
}
