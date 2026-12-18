//! A single FIFO for close-time window saves. Normal close callbacks only
//! enqueue; process exit waits for a fence after the last accepted sample.
use crate::{AppError, AppResult, AppState};
use std::sync::{mpsc, Arc, Mutex};

enum Message {
    Save(
        String,
        Arc<Mutex<crate::db::Database>>,
        crate::runtime::DurableAdmission,
    ),
    Flush(mpsc::Sender<AppResult<()>>),
}

#[derive(Clone, Default)]
pub(crate) struct WindowWrites(Arc<Mutex<Option<mpsc::Sender<Message>>>>);

impl WindowWrites {
    pub(crate) fn save(&self, state: &AppState, value: &str) -> AppResult<()> {
        let mut writer = self.0.lock().map_err(|e| AppError::new(e.to_string()))?;
        let admission = state
            .signals
            .tasks()
            .admit_durable()
            .ok_or_else(|| AppError::new("runtime is shutting down"))?;
        if writer.is_none() {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("yezi-window-save".into())
                .spawn(move || {
                    let mut last = Ok(());
                    while let Ok(message) = rx.recv() {
                        match message {
                            Message::Save(value, db, _admission) => {
                                last = db.lock().map_err(|e| e.to_string()).and_then(|db| {
                                    db.set_setting(crate::window_size::SAVED_SIZE_KEY, &value)
                                        .map_err(|e| e.to_string())
                                });
                                if let Err(err) = &last {
                                    log::warn!(target: "app", "save window size failed: {err}");
                                }
                            }
                            Message::Flush(reply) => {
                                let _ = reply.send(last.clone().map_err(AppError::new));
                            }
                        }
                    }
                })?;
            *writer = Some(tx);
        }
        writer
            .as_ref()
            .expect("initialized")
            .send(Message::Save(
                value.into(),
                Arc::clone(&state.db),
                admission,
            ))
            .map_err(|_| AppError::new("window size writer stopped"))
    }

    pub(crate) fn close(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    pub(crate) fn flush(&self) -> AppResult<()> {
        let (reply, result) = mpsc::channel();
        {
            let writer = self.0.lock().map_err(|e| AppError::new(e.to_string()))?;
            let Some(writer) = writer.as_ref() else {
                return Ok(());
            };
            writer
                .send(Message::Flush(reply))
                .map_err(|_| AppError::new("window size writer stopped"))?;
        }
        result
            .recv()
            .map_err(|_| AppError::new("window size writer stopped"))?
    }
}
