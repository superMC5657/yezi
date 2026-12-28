//! Per-runtime ordering for writes to the shared viewer and discussion caches.
//! The caller checks these stamps while holding the database lock; never across HTTP.
use crate::db::Database;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone)]
pub(super) struct VerifiedTopic {
    pub id: String,
    pub locked: bool,
    pub can_upvote: bool,
}

#[derive(Default)]
pub struct SocialClock {
    serial: u64,
    session: u64,
    pulse: u64,
    revisions: HashMap<String, u64>,
    // Persisted pulse rows can inherit a node from the manifest. Only a live
    // query for this thread in this session can establish its mutation target.
    verified_nodes: HashMap<String, VerifiedTopic>,
}

impl SocialClock {
    pub fn reset(&mut self) {
        self.session += 1;
        self.revisions.clear();
        self.verified_nodes.clear();
    }

    pub fn begin(&mut self, pulse: bool) -> Stamp {
        self.serial += 1;
        if pulse {
            self.pulse = self.serial;
        }
        Stamp {
            serial: self.serial,
            session: self.session,
        }
    }

    pub fn current(&self, stamp: Stamp, key: &str) -> bool {
        self.session == stamp.session
            && self.revisions.get(key).copied().unwrap_or(0) <= stamp.serial
    }

    pub fn publish(&mut self, key: String) {
        self.serial += 1;
        self.revisions.insert(key, self.serial);
    }
}

#[derive(Clone, Copy)]
pub struct Stamp {
    serial: u64,
    session: u64,
}

pub fn thread_key(repo: &str, number: u64) -> String {
    format!("{}#{number}", repo.trim().to_ascii_lowercase())
}

pub struct SocialRequest<'a> {
    pub token: Option<String>,
    tokens: &'a Mutex<Option<String>>,
    clock: &'a Mutex<SocialClock>,
    stamp: Stamp,
}

impl<'a> SocialRequest<'a> {
    pub fn begin(
        tokens: &'a Mutex<Option<String>>,
        clock: &'a Mutex<SocialClock>,
        token: Option<String>,
        pulse: bool,
    ) -> Self {
        let stamp = clock.lock().unwrap_or_else(|e| e.into_inner()).begin(pulse);
        Self {
            token,
            tokens,
            clock,
            stamp,
        }
    }

    pub fn check(&self, db: &Database) -> Result<(), String> {
        if crate::oauth::resolve_github_token(db, self.tokens) != self.token
            || self.clock.lock().unwrap_or_else(|e| e.into_inner()).session != self.stamp.session
        {
            return Err("GitHub session changed".into());
        }
        Ok(())
    }

    pub fn reserve_read(&self, key: String) {
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if clock.current(self.stamp, &key) {
            clock.revisions.insert(key, self.stamp.serial);
        }
    }

    /// Admit the whole row and fence older single-repository reads in one clock
    /// operation. A partial or anonymous row cannot confirm the viewer's Star.
    pub(super) fn accept_pulse(&self, repo: &str, thread: &str, viewer_star: Option<bool>) -> bool {
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if clock.pulse != self.stamp.serial
            || !clock.current(self.stamp, repo)
            || !clock.current(self.stamp, thread)
        {
            return false;
        }
        if self.token.is_some() && viewer_star.is_some() {
            clock.revisions.insert(repo.to_owned(), self.stamp.serial);
        }
        true
    }

    pub fn current(&self, key: &str) -> bool {
        self.clock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current(self.stamp, key)
    }

    pub fn current_pulse(&self) -> bool {
        self.clock.lock().unwrap_or_else(|e| e.into_inner()).pulse == self.stamp.serial
    }

    pub(super) fn verified_node(&self, key: &str) -> Option<VerifiedTopic> {
        let clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if clock.session != self.stamp.session {
            return None;
        }
        clock.verified_nodes.get(key).cloned()
    }

    pub(super) fn remember_node(&self, key: String, topic: VerifiedTopic) {
        if self.token.is_none() || topic.id.trim().is_empty() {
            return;
        }
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if clock.session != self.stamp.session {
            return;
        }
        let nodes = &mut clock.verified_nodes;
        if nodes.len() >= crate::db::launchpad::LAUNCHPAD_DISCUSSION_CACHE_MAX_ROWS
            && !nodes.contains_key(&key)
        {
            if let Some(expired) = nodes.keys().next().cloned() {
                nodes.remove(&expired);
            }
        }
        nodes.insert(key, topic);
    }

    pub fn publish(&self, key: String) {
        self.clock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .publish(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmed_pulse_and_single_repo_reads_share_the_same_revision() {
        let clock = Mutex::new(SocialClock::default());
        let tokens = Mutex::new(Some("fixture".into()));
        let start = |pulse| SocialRequest::begin(&tokens, &clock, Some("fixture".into()), pulse);
        let repo = "o/app";
        let thread = "o/discussions#1";
        let old = start(false);
        old.reserve_read(repo.into());
        let partial = start(true);
        assert!(partial.accept_pulse(repo, thread, None));
        assert!(old.current(repo));
        let pulse = start(true);
        assert!(pulse.accept_pulse(repo, thread, Some(true)));
        // The same check guards OAuth's DB write of both viewer and total.
        assert!(!old.current(repo));
        assert!(old.current("o/other"));
        let stale = start(true);
        let newer = start(false);
        newer.reserve_read(repo.into());
        assert!(!stale.accept_pulse(repo, thread, Some(false)));
        assert!(newer.current(repo));
        newer.publish(repo.into());
        assert!(!stale.accept_pulse(repo, thread, Some(false)));
        let prior_session = start(true);
        clock.lock().unwrap().reset();
        assert!(!prior_session.accept_pulse(repo, thread, Some(true)));
    }

    #[test]
    fn late_pulse_or_old_session_cannot_overwrite_newer_writes() {
        let mut clock = SocialClock::default();
        let old = clock.begin(true);
        clock.publish("o/app".into());
        assert!(!clock.current(old, "o/app"));
        assert!(clock.current(old, "o/other"));
        let new = clock.begin(true);
        assert!(clock.current(new, "o/app"));
        clock.reset();
        assert!(!clock.current(new, "o/app"));
    }
}
