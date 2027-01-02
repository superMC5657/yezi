use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Registry {
    pub(super) check_generation: watch::Sender<u64>,
    pub(super) link_generation: u64,
    pub(super) link_preview: Option<inventory::Managed>,
    pub(super) observation: u64,
    pub(super) revision: u64,
    pub(super) tasks: Vec<Task>,
    pub(super) submitting: HashSet<String>,
    running: HashMap<String, watch::Sender<bool>>,
}

pub(super) fn root(state: &AppState) -> PathBuf {
    state.data_dir.join("apk-downloads")
}

pub(super) fn discard(dir: &Path) {
    // Never follow links or recursively remove unknown files from storage.
    if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        for name in [
            "transfer.part",
            "candidate.apk",
            "complete.apk",
            "manifest.zip",
        ] {
            let _ = fs::remove_file(dir.join(name));
        }
        let _ = fs::remove_dir(dir);
    }
}

pub(super) fn save(state: &AppState, task: &Task) -> Result<()> {
    let json = serde_json::to_string(task).map_err(|_| STORAGE)?;
    state
        .db()
        .map_err(|_| STORAGE)?
        .save_apk_attempt(&task.attempt_id, &json)
        .map_err(|_| STORAGE)?
        .then_some(())
        .ok_or(STORAGE)
}

impl Registry {
    fn completed_index(&self, attempt: &str) -> Result<usize> {
        self.tasks
            .iter()
            .position(|task| task.attempt_id == attempt && task.complete())
            .ok_or(STALE)
    }

    pub(super) fn completed_task(&self, attempt: &str) -> Result<&Task> {
        Ok(&self.tasks[self.completed_index(attempt)?])
    }

    pub(super) fn access<T>(state: &AppState, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut guard = state.apk_tasks.lock().map_err(|_| STORAGE)?;
        if guard.is_none() {
            *guard = Some(Self::recover(state)?);
        }
        f(guard.as_mut().expect("initialized registry"))
    }

    fn recover(state: &AppState) -> Result<Self> {
        let root = root(state);
        fs::create_dir_all(&root).map_err(storage_error)?;
        if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(STORAGE);
        }
        let rows = state
            .db()
            .map_err(|_| STORAGE)?
            .current_apk_attempts()
            .map_err(|_| STORAGE)?;
        let mut keep = HashSet::new();
        let mut tasks = Vec::new();
        for (app, id, json) in rows {
            let Ok(mut task) = serde_json::from_str::<Task>(&json) else {
                continue;
            };
            if !valid_id(&id) || task.attempt_id != id || task.app_id != app {
                continue;
            }
            if task.active() {
                task.status = Status::Interrupted;
                discard(&root.join(&id));
                save(state, &task)?;
            } else if task.complete() {
                let dir = root.join(&id);
                if task.matches_complete_file(&dir) {
                    keep.insert(id);
                } else {
                    task.fail("file_changed");
                    discard(&dir);
                    save(state, &task)?;
                }
            }
            tasks.push(task);
        }
        for entry in fs::read_dir(&root).map_err(storage_error)? {
            let entry = entry.map_err(storage_error)?;
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|id| valid_id(id)) else {
                continue;
            };
            if !keep.contains(id) {
                discard(&entry.path());
            }
        }
        Ok(Self {
            tasks,
            ..Self::default()
        })
    }

    pub(super) fn snapshot(&self) -> ApkSnapshot {
        ApkSnapshot {
            revision: self.revision,
            tasks: self.tasks.clone(),
        }
    }

    pub(super) fn begin(
        &mut self,
        state: &Arc<AppState>,
        req: StartApk,
        device: AndroidDevice,
    ) -> Result<(Attempt, Selection, ApkSnapshot)> {
        let id = req.attempt_id;
        if !valid_id(&id) || req.selection_key.len() != 64 {
            return Err(STALE);
        }
        let app = super::super::require_app_id(&req.app_id).map_err(|_| STALE)?;
        if !req.app_id.eq_ignore_ascii_case(&app) {
            return Err(STALE);
        }
        let prev = self.tasks.iter().position(|t| t.app_id == app);
        // Compare the observed predecessor under the admission lock. An IPC
        // request may outlive a WebView and arrive after a later retry settled.
        if prev.is_some_and(|i| self.tasks[i].active() || self.tasks[i].attempt_id == id)
            || prev.map(|i| &self.tasks[i].attempt_id) != req.previous_attempt_id.as_ref()
        {
            return Err("already_started");
        }
        let selected = resolve(state, &app, &req.selection_key, &device)?;
        let task = Task {
            app_id: app,
            app_name: selected.app_name.clone(),
            attempt_id: id.clone(),
            selection_key: req.selection_key,
            release_repo: selected.repo.clone(),
            version: selected.version.clone(),
            file_name: selected.asset.name.clone(),
            package_name: selected.package.clone(),
            status: Status::Downloading,
            received: 0,
            total: None,
            sha256: None,
            digest: Digest::Pending,
            reason: None,
            facts: None,
        };
        let dir = root(state).join(&id);
        fs::create_dir(&dir).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                "already_started"
            } else {
                storage_error(e)
            }
        })?;
        let admitted = (|| {
            let json = serde_json::to_string(&task).map_err(|_| STORAGE)?;
            state
                .db()
                .map_err(|_| STORAGE)?
                .begin_apk_attempt(&task.app_id, &id, &json)
                .map_err(|_| STORAGE)?
                .then_some(())
                .ok_or("already_started")
        })();
        if let Err(reason) = admitted {
            discard(&dir);
            return Err(reason);
        }
        if let Some(i) = prev {
            let old = self.tasks.remove(i);
            discard(&root(state).join(old.attempt_id));
        }
        let (sender, stop) = watch::channel(false);
        self.running.insert(id, sender);
        self.tasks.insert(0, task.clone());
        self.revision += 1;
        let trace = yezi_net::z_log::new_trace_id();
        let mut event = yezi_net::z_log::WideEvent::new("download", "apk_started");
        event.field("t", &trace);
        event.info();
        Ok((
            Attempt {
                trace,
                started: std::time::Instant::now(),
                state: state.clone(),
                task,
                device,
                dir,
                stop,
            },
            selected,
            self.snapshot(),
        ))
    }

    fn update(&mut self, id: &str, f: impl FnOnce(&mut Task)) -> bool {
        let Some(task) = self
            .tasks
            .iter_mut()
            .find(|t| t.attempt_id == id && t.active())
        else {
            return false;
        };
        f(task);
        self.revision += 1;
        true
    }

    pub(super) fn progress(state: &AppState, id: &str, received: u64, total: u64) -> bool {
        Self::access(state, |r| {
            Ok(r.update(id, |task| {
                if task.status == Status::Downloading {
                    task.received = received;
                    task.total = (total > 0).then_some(total);
                }
            }))
        })
        .unwrap_or(false)
    }

    pub(super) fn inspecting(state: &AppState, task: &Task) -> bool {
        Self::access(state, |r| {
            Ok(r.update(&task.attempt_id, |entry| *entry = task.clone()))
        })
        .unwrap_or(false)
    }

    fn settle(&mut self, state: &AppState, task: &mut Task) {
        let id = &task.attempt_id;
        let Some(entry) = self.tasks.iter_mut().find(|t| t.attempt_id == *id) else {
            return;
        };
        // A digest mismatch already measured on this attempt takes precedence
        // over cancellation while its terminal write was queued.
        if !(entry.active()
            || (entry.status == Status::Cancelled && task.digest == Digest::Mismatch))
        {
            return;
        }
        self.running.remove(id);
        if task.received == 0 {
            task.received = entry.received;
            task.total = entry.total;
        }
        if save(state, task).is_err() {
            task.fail(STORAGE);
        }
        if !task.complete() {
            discard(&root(state).join(&task.attempt_id));
        }
        *entry = task.clone();
        self.revision += 1;
    }

    pub(super) fn finish(state: &AppState, task: &mut Task) {
        let _ = Self::access(state, |r| {
            r.settle(state, task);
            Ok(())
        });
    }

    pub(super) fn cancel(&mut self, state: &AppState, id: &str) {
        if let Some(signal) = self.running.get(id) {
            signal.send_replace(true);
            if let Some(mut task) = self.tasks.iter().find(|t| t.attempt_id == id).cloned() {
                task.status = Status::Cancelled;
                self.settle(state, &mut task);
            }
        }
    }

    pub(super) fn recheck(
        state: &AppState,
        id: &str,
        device: AndroidDevice,
    ) -> Result<ApkSnapshot> {
        let task = Self::access(state, |r| r.completed_task(id).cloned())?;
        let dir = root(state).join(id);
        let intact = task.matches_complete_file(&dir);
        Self::access(state, |r| {
            let index = r.completed_index(id)?;
            let row = &mut r.tasks[index];
            if !intact {
                row.fail("file_changed");
                r.revision += 1;
                discard(&dir);
                save(state, row)?;
                return Err("file_changed");
            }
            task.check_selection(state, &device)?;
            Ok(r.snapshot())
        })
    }
}

impl Task {
    pub(super) fn check_selection(
        &self,
        state: &AppState,
        device: &AndroidDevice,
    ) -> Result<String> {
        let selection = resolve(state, &self.app_id, &self.selection_key, device)?;
        let bound = match (selection.checksum, selection.asset.sha256) {
            (AssetChecksum::Available, Some(sha)) => {
                self.status == Status::Verified
                    && self.digest == Digest::Verified
                    && self
                        .sha256
                        .as_ref()
                        .is_some_and(|actual| sha.eq_ignore_ascii_case(actual))
            }
            (AssetChecksum::Absent, None) => {
                self.status == Status::CompletedUnverified
                    && self.digest == Digest::CompletedUnverified
            }
            _ => false,
        };
        if !bound
            || selection.package != self.package_name
            || selection.asset.name != self.file_name
            || selection.repo != self.release_repo
            || selection.version != self.version
        {
            return Err(STALE);
        }
        self.check_facts(device)?;
        Ok(selection.release_id)
    }
}
