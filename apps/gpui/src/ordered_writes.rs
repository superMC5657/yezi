//! Hand accepted writes to Tokio in UI order without tying them to a view lifetime.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use yezi_core::runtime::CoreRuntime;
use yezi_core::AppResult;

#[derive(Clone, Default)]
pub(crate) struct OrderedWrites {
    tails: Rc<RefCell<HashMap<String, oneshot::Receiver<()>>>>,
    committed: Arc<Mutex<HashMap<String, String>>>,
}

pub(crate) struct SettledWrite {
    pub result: AppResult<()>,
    pub committed: Option<String>,
}

impl OrderedWrites {
    pub fn enqueue<T: Send + 'static>(
        &self,
        tokio: &tokio::runtime::Runtime,
        core: Arc<CoreRuntime>,
        key: String,
        work: impl FnOnce() -> AppResult<T> + Send + 'static,
    ) -> oneshot::Receiver<AppResult<T>> {
        let (sender, result) = oneshot::channel();
        let admission = match core.admit_durable() {
            Ok(admission) => admission,
            Err(error) => {
                let _ = sender.send(Err(error));
                return result;
            }
        };
        let (done, tail) = oneshot::channel();
        let previous = {
            let mut tails = self.tails.borrow_mut();
            tails.retain(|_, pending| {
                matches!(pending.try_recv(), Err(oneshot::error::TryRecvError::Empty))
            });
            tails.insert(key, tail)
        };
        admission.spawn(tokio.handle(), async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let result = core.blocking(work).await;
            let _ = sender.send(result);
            let _ = done.send(());
        });
        result
    }

    pub fn enqueue_value(
        &self,
        tokio: &tokio::runtime::Runtime,
        core: Arc<CoreRuntime>,
        key: String,
        value: String,
        fallback: Option<String>,
        write: impl FnOnce(&str) -> AppResult<()> + Send + 'static,
    ) -> oneshot::Receiver<AppResult<SettledWrite>> {
        let committed = Arc::clone(&self.committed);
        self.enqueue(tokio, core, key.clone(), move || {
            let result = write(&value);
            let mut values = committed.lock().unwrap_or_else(|error| error.into_inner());
            let confirmed = if result.is_ok() {
                values.insert(key, value.clone());
                Some(value)
            } else {
                values.get(&key).cloned().or(fallback)
            };
            Ok(SettledWrite {
                result,
                committed: confirmed,
            })
        })
    }

    pub fn enqueue_ui_pref(
        &self,
        tokio: &tokio::runtime::Runtime,
        core: Arc<CoreRuntime>,
        key: String,
        value: String,
        fallback: Option<String>,
    ) -> oneshot::Receiver<AppResult<SettledWrite>> {
        let settings = core.settings();
        self.enqueue_value(
            tokio,
            core,
            format!("pref:{key}"),
            value,
            fallback,
            move |value| settings.ui_prefs_set(&key, value),
        )
    }

    #[cfg(test)]
    pub fn flush(&self, tokio: &tokio::runtime::Runtime) {
        let pending = std::mem::take(&mut *self.tails.borrow_mut());
        tokio.block_on(async {
            for (_, tail) in pending {
                let _ = tail.await;
            }
        });
    }
}
