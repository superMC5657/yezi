//! Only visible cards join a batched SQLite-only read. A result belongs to
//! its original app ID; no stale callback may change the newly visible app.
use crate::app_runtime::YeziGlobal;
use gpui::{App, AsyncApp, Global};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Cache {
    entries: HashMap<String, (Instant, Option<bool>)>,
    busy: HashSet<String>,
    queued: Vec<String>,
}
impl Global for Cache {}

pub(crate) fn available(id: &str, cx: &mut App) -> Option<bool> {
    let runtime = YeziGlobal::try_global(cx)?.clone();
    let key = yezi_core::forge::canonical_lookup_id(id);
    if key.is_empty() {
        return None;
    }
    let cache = cx.default_global::<Cache>();
    let previous = cache.entries.get(&key).copied();
    if previous.is_some_and(|(t, _)| t.elapsed() < Duration::from_secs(30))
        || !cache.busy.insert(key.clone())
    {
        return previous.and_then(|(_, v)| v);
    }
    cache.queued.push(key);
    if cache.queued.len() == 1 {
        cx.defer(move |cx| {
            let ids = std::mem::take(&mut cx.default_global::<Cache>().queued);
            for chunk in ids.chunks(128) {
                let ids = chunk.to_vec();
                let request = ids.clone();
                let core = runtime.core.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                runtime.tokio.spawn(async move {
                    let result = core
                        .scope(core.installer().cached_card_actions(request))
                        .await;
                    let _ = tx.send(result);
                });
                cx.spawn(async move |cx: &mut AsyncApp| {
                    let rows = rx.await.ok().and_then(Result::ok).unwrap_or_default();
                    cx.update(|cx| {
                        let cache = cx.default_global::<Cache>();
                        let mut changed = false;
                        let now = Instant::now();
                        if cache.entries.len() > 1024 {
                            cache
                                .entries
                                .retain(|_, (at, _)| at.elapsed() < Duration::from_secs(30));
                        }
                        for id in ids {
                            cache.busy.remove(&id);
                            let value = rows.get(&id).map(|v| v.can_attempt());
                            let old = cache.entries.insert(id, (now, value)).and_then(|(_, v)| v);
                            changed |= old != value;
                        }
                        if changed {
                            cx.refresh_windows();
                        }
                    });
                })
                .detach();
            }
        });
    }
    previous.and_then(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use crate::components::app_card::{projected_install_action, InstallActionKind, InstallStatus};

    #[test]
    fn known_unavailable_card_preserves_managed_and_running_actions() {
        let p = ["linux".to_string()];
        let fresh = InstallStatus::new(false, Some(false), false);
        assert_eq!(
            projected_install_action(&p, fresh, None),
            InstallActionKind::Get
        );
        assert_eq!(
            projected_install_action(&p, fresh, Some(false)),
            InstallActionKind::Detail
        );
        assert_eq!(
            projected_install_action(&p, InstallStatus::new(true, Some(true), false), Some(false)),
            InstallActionKind::Managed
        );
        assert_eq!(
            projected_install_action(
                &p,
                InstallStatus::new(false, Some(false), true),
                Some(false)
            ),
            InstallActionKind::Installing
        );
    }
}
