//! Per-runtime ordering for writes to the shared viewer and discussion caches.
//! The caller checks these stamps while holding the database lock; never across HTTP.
use crate::db::Database;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub struct SocialClock {
    serial: u64,
    session: u64,
    pulse: u64,
    revisions: HashMap<String, u64>,
}

impl SocialClock {
    pub fn reset(&mut self) {
        self.session += 1;
        self.revisions.clear();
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

    pub fn current(&self, key: &str) -> bool {
        self.clock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current(self.stamp, key)
    }

    pub fn current_pulse(&self) -> bool {
        self.clock.lock().unwrap_or_else(|e| e.into_inner()).pulse == self.stamp.serial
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
