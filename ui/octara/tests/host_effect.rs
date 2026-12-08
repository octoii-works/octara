use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread::{self, ThreadId};
use std::time::Duration;

use octara::model::{inspect::privacy::REDACTION_MARKER, interaction::input::ContactTarget};
use octara::module::{
    CallTicket, HostEffect, HostEffectResult, HostOperation, ModuleCall, ModuleCallCx, ModuleError, ModuleId, ModuleObservationKind,
    OctaraModule, SurfaceAnchor, TextAction, TextActions,
};
use octara::prelude::*;
use octara::tree::{NodeId, Tree, TreeDelta};
use octara::{CommitOutput, HostEngine, ProjectError, ProjectFeedback};

struct TestHost;

impl HostEngine for TestHost {
    fn project(&mut self, _: &Tree, _: &TreeDelta, _: SurfaceViewport, _: f64) -> Result<ProjectFeedback, ProjectError> {
        Ok(ProjectFeedback::default())
    }

    fn commit(&mut self, _: &mut Tree, _: SurfaceViewport, _: Duration) -> CommitOutput {
        CommitOutput::default()
    }

    fn rollback(&mut self) {}

    fn hit_test(&self, _: &Tree, _: Point) -> Option<ContactTarget> {
        None
    }

    fn geometry(&self, _: NodeId) -> Option<LayoutBox> {
        None
    }
}

fn app() -> App {
    App::new(|_, _| Box::new(TestHost))
}

#[derive(HostEffect)]
#[octara_effect(module = "test.constants", method = "read", output = Rc<String>, cached = true, sensitive = true)]
struct ReadConstant<const KIND: u8>;

struct Constants {
    attempts: Rc<Cell<usize>>,
    ui_thread: ThreadId,
    system: &'static str,
}

impl OctaraModule for Constants {
    fn id(&self) -> ModuleId {
        ReadConstant::<0>::MODULE
    }

    fn call(&mut self, _: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        assert_eq!(thread::current().id(), self.ui_thread);
        self.attempts.set(self.attempts.get() + 1);
        if request.is::<ReadConstant<1>>() {
            cx.reply::<ReadConstant<1>>(Ok(Rc::new("another constant".into()))).unwrap();
        } else {
            assert!(request.is::<ReadConstant<0>>());
            let result =
                if self.attempts.get() == 1 { Err(ModuleError::Failed("private error".into())) } else { Ok(Rc::new(self.system.into())) };
            cx.reply::<ReadConstant<0>>(result).unwrap();
        }
    }
}

#[test]
fn main_effects_cache_success_by_request_type_and_runtime() {
    fn install(app: &mut App, system: &'static str) -> Rc<Cell<usize>> {
        let attempts = Rc::new(Cell::new(0));
        let module = Constants { attempts: attempts.clone(), ui_thread: thread::current().id(), system };
        AppDefinition::new().with_module(module).launch(app, None).unwrap();
        attempts
    }

    fn read<const KIND: u8>(app: &mut App) -> Result<Rc<String>, ModuleError> {
        let received = Rc::new(RefCell::new(None));
        let capture = received.clone();
        app.update(|write| write.call_module(ReadConstant::<KIND>, move |_, result| *capture.borrow_mut() = Some(result))).unwrap();
        received.borrow_mut().take().expect("synchronous reply")
    }

    let mut primary = app();
    let attempts = install(&mut primary, "primary");
    let observations = Rc::new(RefCell::new(Vec::new()));
    let capture = observations.clone();
    primary.runtime_mut().set_module_observer(Some(Box::new(move |observation| capture.borrow_mut().push(observation))));

    assert_eq!(read::<0>(&mut primary), Err(ModuleError::Failed("private error".into())));
    let cached = read::<0>(&mut primary).unwrap();
    assert_eq!(&**cached, "primary");
    assert!(Rc::ptr_eq(&cached, &read::<0>(&mut primary).unwrap()));
    assert_eq!(&**read::<1>(&mut primary).unwrap(), "another constant");
    assert!(Rc::ptr_eq(&cached, &read::<0>(&mut primary).unwrap()));
    assert_eq!(attempts.get(), 3);

    assert_eq!(observations.borrow().len(), 10);
    for pair in observations.borrow().as_chunks::<2>().0 {
        assert_eq!(pair[0].kind, ModuleObservationKind::Call);
        assert_eq!(pair[1].kind, ModuleObservationKind::Reply);
        assert_eq!(pair[0].ticket, pair[1].ticket);
        for observation in pair {
            assert_eq!(observation.payload.as_ref().and_then(serde_json::Value::as_str), Some(REDACTION_MARKER));
        }
    }

    let mut secondary = app();
    let attempts = install(&mut secondary, "secondary");
    assert!(read::<0>(&mut secondary).is_err());
    assert_eq!(&**read::<0>(&mut secondary).unwrap(), "secondary");
    assert_eq!(attempts.get(), 2);
}

#[derive(octara::HostEffect)]
#[octara_effect(module = "test.anchors", method = "optional", output = (), anchor = "type")]
struct OptionalAnchor {
    r#type: Option<SurfaceAnchor>,
}

#[test]
fn text_actions_keep_the_surface_anchor_and_typed_completion() {
    let mut app = app();
    let surface = app.open_surface(SurfaceOptions::default(), |_| text("Selection")).unwrap();
    let anchor = SurfaceAnchor { surface, rect: Some(Rect::new(1.0, 2.0, 3.0, 4.0)) };
    assert_eq!(OptionalAnchor { r#type: Some(anchor) }.anchor(), Some(anchor));
    assert_eq!(OptionalAnchor { r#type: None }.anchor(), None);

    let selection = String::from("private selection");
    let call = TextActions { anchor, selection: selection.clone(), actions: vec![TextAction::LookUp] };
    assert!(!format!("{call:?}").contains(&selection));
    let reply = Rc::new(Cell::new(None));
    let capture = reply.clone();
    let ticket = app.update(|write| write.call_module(call, move |_, result| capture.set(result.unwrap()))).unwrap();
    let effects = app.runtime_mut().take_host_effects();
    let [HostEffect::Invoke { anchor: actual, ticket: issued, operation: HostOperation::TextActions(request) }] = effects.as_slice() else {
        panic!("expected one text actions effect");
    };
    assert_eq!((*actual, *issued, &request.selection), (anchor, ticket, &selection));
    let complete = |app: &mut App, action| {
        app.runtime_mut().complete_host_effect(surface, ticket, HostEffectResult::TextActions(Some(action))).unwrap().delivered
    };
    assert!(!complete(&mut app, TextAction::Copy));
    assert_eq!(reply.get(), None);
    assert!(complete(&mut app, TextAction::LookUp));
    assert_eq!(reply.get(), Some(TextAction::LookUp));
}

#[cfg(not(target_family = "wasm"))]
mod workers {
    use super::*;
    use octara::module::{ModuleInstallCx, WorkerQos};
    use octara::runtime::task::WorkerPool;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    };

    #[derive(HostEffect)]
    #[octara_effect(module = "test.workers", method = "constant", output = u32, execution = "worker_pool", cached = true)]
    struct WorkerConstant {
        release: mpsc::Receiver<()>,
    }

    #[derive(HostEffect)]
    #[octara_effect(module = "test.workers", method = "unregistered", output = u32, execution = "worker_pool")]
    struct Unregistered;

    struct Workers {
        calls: Arc<AtomicUsize>,
        started: mpsc::Sender<ThreadId>,
        finished: mpsc::Sender<()>,
    }

    impl OctaraModule for Workers {
        fn id(&self) -> ModuleId {
            WorkerConstant::MODULE
        }

        fn install(&mut self, cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
            let Self { calls, started, finished } = self;
            let (calls, started, finished) = (calls.clone(), started.clone(), finished.clone());
            cx.register_worker::<WorkerConstant>(WorkerQos::Utility, move |request| {
                calls.fetch_add(1, Relaxed);
                assert!(thread::current().name().is_some_and(|name| name.starts_with("octara-utility")));
                started.send(thread::current().id()).unwrap();
                request.release.recv_timeout(Duration::from_secs(5)).unwrap();
                finished.send(()).unwrap();
                Ok(42)
            })
        }

        fn call(&mut self, _: CallTicket, _: Box<dyn Any>, _: &mut ModuleCallCx<'_>) {
            panic!("worker effect was dispatched to the application's module handler");
        }
    }

    #[test]
    fn worker_effects_use_the_pool_and_cancel_with_their_scope() {
        let mut app = app();
        let ui_thread = thread::current().id();
        let calls = Arc::new(AtomicUsize::new(0));
        let (started, start) = mpsc::channel();
        let (finished, finish) = mpsc::channel();
        app.runtime_mut().set_worker_pool(WorkerPool::native());
        AppDefinition::new().with_module(Workers { calls: calls.clone(), started, finished }).launch(&mut app, None).unwrap();

        let surface = app.open_surface(SurfaceOptions::default(), |_| text("Worker")).unwrap();
        let (release, wait) = mpsc::channel();
        app.update_surface(surface, |write| {
            write.call_module(WorkerConstant { release: wait }, |_, _| panic!("retired scope received a result"));
        })
        .unwrap();
        assert_ne!(start.recv_timeout(Duration::from_secs(5)).unwrap(), ui_thread);
        app.close_surface(surface).unwrap();
        release.send(()).unwrap();
        finish.recv_timeout(Duration::from_secs(5)).unwrap();

        let (wake, woken) = mpsc::channel();
        app.runtime_mut().set_wake(Some(Arc::new(move || {
            let _ = wake.send(());
        })));
        let (release, wait) = mpsc::channel();
        let (reply, received) = mpsc::channel();
        app.update(|write| {
            write.call_module(WorkerConstant { release: wait }, move |_, result| {
                assert_eq!(thread::current().id(), ui_thread);
                reply.send(result).unwrap();
            });
        })
        .unwrap();
        assert_ne!(start.recv_timeout(Duration::from_secs(5)).unwrap(), ui_thread);
        assert_eq!(received.try_recv(), Err(mpsc::TryRecvError::Empty));
        while woken.try_recv().is_ok() {}
        release.send(()).unwrap();
        woken.recv_timeout(Duration::from_secs(5)).unwrap();
        app.runtime_mut().settle().unwrap();
        assert_eq!(received.try_recv(), Ok(Ok(42)));
        finish.recv_timeout(Duration::from_secs(5)).unwrap();

        let (_release, wait) = mpsc::channel();
        let (cached, cached_result) = mpsc::channel();
        let (unregistered, unregistered_result) = mpsc::channel();
        app.update(|write| {
            write.call_module(WorkerConstant { release: wait }, move |_, result| cached.send(result).unwrap());
            write.call_module(Unregistered, move |_, result| unregistered.send(result).unwrap());
        })
        .unwrap();
        assert_eq!(cached_result.try_recv(), Ok(Ok(42)));
        assert_eq!(unregistered_result.try_recv(), Ok(Err(ModuleError::Unavailable)));
        assert_eq!(calls.load(Relaxed), 2);
    }
}
