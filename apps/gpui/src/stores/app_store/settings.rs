//! 设置持久化：写入设置并同步语言、主题与缩放。

use super::*;

impl AppStore {
    /// Optimistically apply one setting; the returned result acknowledges validation and enqueue.
    pub fn save_setting(
        &mut self,
        key: &str,
        value: &str,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.save_setting_with_ack(key, value, window, cx)
            .map(|_| ())
    }

    /// Side effects dependent on committed settings (e.g. syncing a new source) await this receipt.
    pub fn save_setting_with_ack(
        &mut self,
        key: &str,
        value: &str,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<tokio::sync::oneshot::Receiver<Result<(), String>>, String> {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return Err("CoreRuntime unavailable".to_string());
        };
        let value = match yezi_core::services::prepared_setting_value(key, value) {
            Ok(value) => value,
            Err(error) => {
                let message = error.to_string();
                self.setting_failed(&message, cx);
                return Err(message);
            }
        };
        let key = key.to_owned();
        let write_key = key.clone();
        let fallback = self.persisted_settings.get(&key).cloned();
        let settings = global.core.settings();
        let pending = global.writes.enqueue_value(
            &global.tokio,
            Arc::clone(&global.core),
            format!("setting:{key}"),
            value.clone(),
            fallback.clone(),
            move |value| settings.save_setting(&write_key, value).map(|_| ()),
        );
        self.settings_serial = self.settings_serial.wrapping_add(1);
        let serial = self.settings_serial;
        self.last_setting_edits.insert(key.clone(), serial);
        self.pending_settings.insert(key.clone(), (serial, value));
        self.render_effective_settings(window, cx);
        let (ack, receipt) = tokio::sync::oneshot::channel();
        cx.spawn(async move |this, cx| {
            let settled = match pending.await {
                Ok(Ok(settled)) => settled,
                _ => crate::ordered_writes::SettledWrite {
                    result: Err(yezi_core::AppError::new("setting worker closed")),
                    committed: fallback,
                },
            };
            let result = settled.result.map_err(|error| error.to_string());
            let _ = this.update(cx, |store, cx| {
                if store.pending_settings.get(&key).map(|(seq, _)| *seq) != Some(serial) {
                    return;
                }
                store.pending_settings.remove(&key);
                match settled.committed {
                    Some(confirmed) => {
                        store.persisted_settings.insert(key.clone(), confirmed);
                    }
                    None => {
                        store.persisted_settings.remove(&key);
                    }
                }
                store.render_effective_settings(None, cx);
                if let Err(error) = &result {
                    store.setting_failed(error, cx);
                } else if matches!(
                    key.as_str(),
                    "enable_local_affinity" | "enable_github_affinity"
                ) {
                    cx.emit(AppEvent::AffinityUpdated);
                }
            });
            let _ = ack.send(result);
        })
        .detach();
        Ok(receipt)
    }

    pub(crate) fn note_persisted_mirror(&mut self, value: String, cx: &mut Context<Self>) {
        self.settings_serial = self.settings_serial.wrapping_add(1);
        self.last_setting_edits
            .insert("active_mirror".into(), self.settings_serial);
        self.persisted_settings
            .insert("active_mirror".to_owned(), value.clone());
        self.library.settings.active_mirror = value;
        cx.notify();
    }

    fn setting_failed(&mut self, error: &str, cx: &mut Context<Self>) {
        self.push_toast_internal(
            t_args(
                Locale::current(cx),
                "settings.persist_failed",
                &[("error", error)],
            ),
            NoticeTone::Error,
            cx,
        );
    }

    pub(super) fn render_effective_settings(
        &mut self,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) {
        let mut settings = self.persisted_settings.clone();
        settings.extend(
            self.pending_settings
                .iter()
                // The source editor retains its draft; the shared projection changes only on commit.
                .filter(|(key, _)| key.as_str() != "catalog_source_urls")
                .map(|(key, (_, value))| (key.clone(), value.clone())),
        );
        self.library.apply_persisted_settings(&settings);
        self.sync_library_settings(window, cx);
        cx.notify();
    }

    /// 将 `library.settings` 同步到目录可见性、全局语言与主题/缩放（主题未初始化时跳过）。
    pub(super) fn sync_library_settings(
        &mut self,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) {
        self.catalog
            .set_show_custom(self.library.settings.show_custom);
        let settings = &self.library.settings;
        if cx.try_global::<Locale>().copied() != Some(settings.language) {
            Locale::set(cx, settings.language);
        }
        // A receipt repeats the optimistic values. Only publish a different projection;
        // the window appearance observer independently handles system light/dark changes.
        if YeziTheme::try_global(cx).is_some_and(|theme| {
            theme.preference != settings.theme
                || theme.ui_scale != settings.ui_scale
                || theme.font_scale != settings.font_scale
        }) {
            apply_theme_settings(
                settings.theme,
                settings.ui_scale,
                settings.font_scale,
                window,
                cx,
            );
        }
    }
}
