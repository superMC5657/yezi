//! 设置持久化：写入设置并同步语言、主题与缩放。

use super::*;

impl AppStore {
    /// 持久化单个设置项并即时应用全局外观/语言/缩放/目录开关；失败时保持原值并提示。
    pub fn save_setting(
        &mut self,
        key: &str,
        value: &str,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return Err("CoreRuntime unavailable".to_string());
        };
        let core = Arc::clone(&global.core);
        if let Err(err) = core.settings().save_setting(key, value) {
            let msg = err.to_string();
            let locale = Locale::current(cx);
            self.push_toast_internal(
                t_args(
                    locale,
                    "settings.persist_failed",
                    &[("error", msg.as_str())],
                ),
                NoticeTone::Error,
                cx,
            );
            return Err(msg);
        }
        if let Ok(map) = core.settings().get_settings() {
            self.library.apply_persisted_settings(&map);
        } else if key == "catalog_source_urls" {
            // 写入已经提交，回读暂时失败也不能让编辑器恢复成旧列表。
            self.library.settings.catalog_source_urls = serde_json::from_str(value).ok();
        }
        self.sync_library_settings(window, cx);
        if key == "enable_local_affinity" || key == "enable_github_affinity" {
            cx.emit(AppEvent::AffinityUpdated);
        }
        cx.notify();
        Ok(())
    }

    /// 将 `library.settings` 同步到目录可见性、全局语言与主题/缩放（主题未初始化时跳过）。
    pub(super) fn sync_library_settings(
        &mut self,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) {
        self.catalog
            .set_show_custom(self.library.settings.show_custom);
        Locale::set(cx, self.library.settings.language);
        if YeziTheme::try_global(cx).is_some() {
            let settings = &self.library.settings;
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
