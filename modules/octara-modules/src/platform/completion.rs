use std::sync::{Arc, Mutex};

use futures_channel::oneshot;
use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError};

use super::lease::Restore;

type Result<T> = std::result::Result<T, ModuleError>;

/// A UI-thread callback that can finish a native request at most once.
type Sender<T> = oneshot::Sender<Result<T>>;
pub(crate) struct Completion<T>(Arc<Mutex<Option<Sender<T>>>>);

impl<T> Clone for Completion<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Completion<T> {
    pub(crate) fn channel() -> (Self, oneshot::Receiver<Result<T>>) {
        let (send, receive) = oneshot::channel();
        (Self(Arc::new(Mutex::new(Some(send)))), receive)
    }

    pub(crate) fn finish(&self, result: Result<T>) {
        let sender = self.0.lock().expect("native request completion").take();
        if let Some(sender) = sender {
            let _ = sender.send(result);
        }
    }
}

pub(crate) fn wait<C: ModuleCall>(
    cx: &mut ModuleCallCx<'_>,
    ticket: CallTicket,
    receive: oneshot::Receiver<Result<C::Output>>,
    restore: Restore,
) -> Result<()> {
    cx.run_async::<C, _>(ticket, move |_| async move {
        let _restore = restore;
        receive.await.map_err(|_| ModuleError::Cancelled)?
    })
}
