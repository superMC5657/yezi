//! Instance-owned client pools, proxy discovery, and network diagnostics.
use crate::{client_registry::HttpClientRegistry, lifecycle::RuntimeTasks, proxy::ProxyMonitor};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Handle;

#[derive(Debug, PartialEq, Eq)]
enum Watermark {
    Low,
    Exhausted,
}

#[derive(Default)]
struct WarningState {
    reset: Option<i64>,
    crossed: bool,
    mask: u8,
}

impl WarningState {
    fn observe(&mut self, now: i64, reset: Option<i64>, watermark: Option<&Watermark>) -> bool {
        if let Some(reset) = reset.filter(|&value| value > 0) {
            if self.reset.is_some_and(|previous| reset < previous) {
                return false;
            }
            if self.reset != Some(reset) {
                self.reset = Some(reset);
                self.crossed = now >= reset;
                self.mask = 0;
            }
        }
        // Once a window is known, its expiry does not depend on every
        // subsequent response repeating the optional reset header.
        if !self.crossed && self.reset.is_some_and(|reset| now >= reset) {
            self.crossed = true;
            self.mask = 0;
        }
        let bit = match watermark {
            Some(Watermark::Low) => 1,
            Some(Watermark::Exhausted) => 2,
            None => {
                self.mask = 0;
                return false;
            }
        };
        let unseen = self.mask & bit == 0;
        self.mask |= bit;
        unseen
    }
}

#[derive(Default)]
pub struct NetContext {
    pub(crate) clients: Arc<HttpClientRegistry>,
    pub(crate) proxy: Arc<ProxyMonitor>,
    warned: Mutex<HashMap<String, WarningState>>,
    auth_warning_at: AtomicU64,
    oauth_info_at: [AtomicU64; 2],
}

impl NetContext {
    pub fn with_runtime(handle: Handle, tasks: Arc<RuntimeTasks>) -> Self {
        Self {
            proxy: Arc::new(ProxyMonitor::with_runtime(handle, tasks)),
            ..Self::default()
        }
    }

    pub fn capture_startup_proxy(&self, warm: bool) -> String {
        self.proxy.capture_startup(warm)
    }

    /// Standalone transport never holds a Core event hub, OAuth authority, or task tracker.
    pub(crate) fn current() -> Arc<Self> {
        static STANDALONE: OnceLock<Arc<NetContext>> = OnceLock::new();
        crate::RuntimeSignals::scoped()
            .map(|signals| signals.net.clone())
            .unwrap_or_else(|| STANDALONE.get_or_init(Default::default).clone())
    }

    fn watermark_at(
        &self,
        host: &str,
        remaining: u32,
        limit: u32,
        reset: Option<i64>,
        now: i64,
    ) -> Option<Watermark> {
        if limit == 0 {
            return None;
        }
        let watermark = match remaining {
            0 => Some(Watermark::Exhausted),
            low if low <= limit / 10 => Some(Watermark::Low),
            _ => None,
        };
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        let mut states = self.warned.lock().unwrap_or_else(|e| e.into_inner());
        if states.len() >= 128 && !states.contains_key(&key) {
            if let Some(victim) = states
                .iter()
                .min_by_key(|(_, state)| state.reset)
                .map(|(host, _)| host.clone())
            {
                states.remove(&victim);
            }
        }
        states
            .entry(key)
            .or_default()
            .observe(now, reset, watermark.as_ref())
            .then_some(watermark)
            .flatten()
    }

    pub(crate) fn observe_quota_warning(
        &self,
        host: &str,
        remaining: u32,
        limit: u32,
        reset: Option<i64>,
    ) {
        let host = host.trim().to_ascii_lowercase();
        match self.watermark_at(&host, remaining, limit, reset, yezi_model::now_secs()) {
            Some(Watermark::Exhausted) => log::error!(
                target: "network", "rate limit exhausted host={} remaining=0 limit={}", host, limit
            ),
            Some(Watermark::Low) => log::warn!(
                target: "network", "rate limit low host={} remaining={}/{}", host, remaining, limit
            ),
            None => {}
        }
    }

    pub fn allow_oauth_info(&self, login: bool, now: u64, interval: u64) -> bool {
        let previous = self.oauth_info_at[usize::from(login)].swap(now, Ordering::Relaxed);
        previous == 0 || now.saturating_sub(previous) >= interval
    }

    pub(crate) fn warn_auth_expired(&self, ctx: &str) {
        let now = yezi_model::now_ms();
        let was = self.auth_warning_at.load(Ordering::Relaxed);
        if (was == 0 || now.saturating_sub(was) >= 30_000)
            && self
                .auth_warning_at
                .compare_exchange(was, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            log::warn!(target: "oauth", "auth expired status=401 op={}", auth_operation(ctx));
        }
    }
}

// 调用方的诊断上下文可能附带私有仓库坐标。日志只保留操作名。
fn auth_operation(ctx: &str) -> &str {
    ctx.split_ascii_whitespace()
        .next()
        .and_then(|s| s.strip_prefix("op="))
        .filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
        .unwrap_or("github")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_warning_omits_repository_and_arbitrary_context() {
        assert_eq!(
            auth_operation("op=detail-release id=org/private"),
            "detail-release"
        );
        assert_eq!(auth_operation("op=star owner=org repo=private"), "star");
        assert_eq!(auth_operation("op=org/private"), "github");
        assert_eq!(auth_operation("https://github.com/org/private"), "github");
    }

    #[test]
    fn quota_warning_rearms_on_health_or_reset_only_in_its_runtime() {
        let a = NetContext::default();
        let b = NetContext::default();
        let saw = |ctx: &NetContext, h, n, q, reset, t| ctx.watermark_at(h, n, q, reset, t);
        assert_eq!(
            saw(&a, "GitHub.com", 8, 100, Some(20), 10),
            Some(Watermark::Low)
        );
        assert_eq!(saw(&a, "github.com", 8, 100, Some(20), 11), None);
        assert_eq!(
            saw(&b, "github.com", 8, 100, Some(20), 11),
            Some(Watermark::Low)
        );
        assert_eq!(
            saw(&a, "github.com", 0, 100, Some(20), 12),
            Some(Watermark::Exhausted)
        );
        assert_eq!(saw(&a, "github.com", 20, 100, Some(20), 13), None);
        assert_eq!(
            saw(&a, "github.com", 8, 100, Some(20), 14),
            Some(Watermark::Low)
        );
        assert_eq!(
            saw(&a, "github.com", 8, 100, Some(20), 20),
            Some(Watermark::Low)
        );
        assert_eq!(saw(&a, "github.com", 8, 100, Some(20), 21), None);
        assert_eq!(
            saw(&b, "github.com", 8, 100, None, 20),
            Some(Watermark::Low)
        );
        assert_eq!(saw(&b, "github.com", 8, 100, None, 21), None);
        assert_eq!(
            saw(&a, "github.com", 8, 100, Some(30), 22),
            Some(Watermark::Low)
        );
        assert_eq!(saw(&a, "github.com", 80, 100, Some(20), 23), None);
        assert_eq!(saw(&a, "github.com", 8, 100, Some(30), 24), None);
        assert_eq!(saw(&b, "else.test", 8, 0, None, 23), None);
        assert_eq!(saw(&b, "else.test", 8, 100, None, 23), Some(Watermark::Low));
        assert_eq!(saw(&b, "else.test", 20, 100, None, 24), None);
        assert_eq!(saw(&b, "else.test", 8, 100, None, 25), Some(Watermark::Low));
    }
}
