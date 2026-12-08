//! 应用合集预览弹窗（`CollectionPreviewModal`，对标 `main:src/components/CollectionPreviewModal.tsx`）。
//!
//! 安全红线：`CollectionPreviewModal` 仅水合预览列表，打开时默认**绝不**触发任何自动下载或安装；
//! 只有用户显式勾选未安装条目并点击「安装所选」才逐个派发 `AppStore::install_app_with_options`。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, AppIconFrame, AppIconFrameSize, CountBadge, EmptyState, StatusBanner, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppStore, OpenModal, PlatformId};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{host_os, platform_icon};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

pub struct CollectionPreviewModal {
    app_store: Entity<AppStore>,
    title: Option<String>,
    note: Option<String>,
    app_ids: Vec<String>,
    req_seq: u64,
    is_loading: bool,
    load_error: Option<String>,
    items: Vec<AppSummary>,
    selected_ids: BTreeSet<String>,
    is_favoriting_all: bool,
    is_batch_installing: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for CollectionPreviewModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn host_platform_supported(app: &AppSummary) -> bool {
    if app.core.platforms.is_empty() {
        return true;
    }
    let host = host_os();
    app.core
        .platforms
        .iter()
        .any(|p| p.trim().eq_ignore_ascii_case(host))
}

impl CollectionPreviewModal {
    pub fn new(
        app_store: Entity<AppStore>,
        title: Option<String>,
        note: Option<String>,
        app_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        // 安装开始/完成、收藏变化与图标就绪都要实时反映到预览列表
        let mut subs = vec![cx.observe(&app_store, |_, _, cx| cx.notify())];
        if let Some(icon_store) = app_store.read(cx).icon_store() {
            subs.push(cx.observe(&icon_store, |_, _, cx| cx.notify()));
        }
        let mut modal = Self {
            app_store,
            title,
            note,
            app_ids,
            req_seq: 0,
            is_loading: false,
            load_error: None,
            items: Vec::new(),
            selected_ids: BTreeSet::new(),
            is_favoriting_all: false,
            is_batch_installing: false,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.hydrate_items(cx);
        modal
    }

    pub fn hydrate_items(&mut self, cx: &mut Context<Self>) {
        if self.app_ids.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let ids = self.app_ids.clone();
        self.req_seq += 1;
        let seq = self.req_seq;
        self.is_loading = true;
        self.load_error = None;
        cx.notify();

        spawn_core(
            cx,
            async move { core.detail().resolve_collection_apps(ids).await },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.is_loading = false;
                match res {
                    Ok(apps) => {
                        this.apply_hydrated_items(apps, cx);
                    }
                    Err(err) => {
                        this.load_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    /// 注入水合后的合集条目并默认预选未安装且匹配宿主平台的应用（绝不自动触发安装）。
    pub fn apply_hydrated_items(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        let preselect: BTreeSet<String> = apps
            .iter()
            .filter(|app| !store.library.is_installed(&app.core.id) && host_platform_supported(app))
            .map(|app| canonical_lookup_id(&app.core.id))
            .collect();
        self.items = apps;
        self.selected_ids = preselect;
        self.is_loading = false;
        self.load_error = None;
        cx.notify();
    }

    pub fn toggle_select(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if self.is_batch_installing {
            return;
        }
        let key = canonical_lookup_id(app_id);
        if self.selected_ids.contains(&key) {
            self.selected_ids.remove(&key);
        } else {
            self.selected_ids.insert(key);
        }
        cx.notify();
    }

    pub fn toggle_select_uninstalled(&mut self, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        let uninstalled: Vec<String> = self
            .items
            .iter()
            .filter(|a| !store.library.is_installed(&a.core.id))
            .map(|a| canonical_lookup_id(&a.core.id))
            .collect();
        let all_selected =
            !uninstalled.is_empty() && uninstalled.iter().all(|id| self.selected_ids.contains(id));
        if all_selected {
            self.selected_ids.clear();
        } else {
            self.selected_ids = uninstalled.into_iter().collect();
        }
        cx.notify();
    }

    pub fn favorite_all(&mut self, cx: &mut Context<Self>) {
        if self.is_favoriting_all || self.items.is_empty() {
            return;
        }
        self.is_favoriting_all = true;
        let to_fav: Vec<String> = {
            let store = self.app_store.read(cx);
            let existing: HashSet<String> = store
                .library
                .favorite_ids
                .iter()
                .map(|s| canonical_lookup_id(s))
                .collect();
            self.items
                .iter()
                .filter(|a| !existing.contains(&canonical_lookup_id(&a.core.id)))
                .map(|a| a.core.id.clone())
                .collect()
        };
        let count = to_fav.len();
        self.app_store.update(cx, |s, cx| {
            for id in &to_fav {
                s.toggle_favorite(id, true, cx);
            }
            let locale = Locale::current(cx);
            if count == 0 {
                s.emit_toast(
                    t(locale, "collection.preview.favorite_all_noop"),
                    NoticeTone::Info,
                    cx,
                );
            } else {
                let c_s = count.to_string();
                s.emit_toast(
                    t_args(
                        locale,
                        "collection.preview.favorite_all_done",
                        &[("count", c_s.as_str())],
                    ),
                    NoticeTone::Success,
                    cx,
                );
            }
        });
        self.is_favoriting_all = false;
        cx.notify();
    }

    /// 显式勾选确认后逐个入队标准安装流程（由核心与安全门禁负责校验与 Confirm）。
    pub fn install_selected(&mut self, cx: &mut Context<Self>) {
        if self.is_batch_installing || self.selected_ids.is_empty() {
            return;
        }
        let targets: Vec<String> = {
            let store = self.app_store.read(cx);
            self.items
                .iter()
                .filter(|a| {
                    let key = canonical_lookup_id(&a.core.id);
                    self.selected_ids.contains(&key) && !store.library.is_installed(&a.core.id)
                })
                .map(|a| a.core.id.clone())
                .collect()
        };
        if targets.is_empty() {
            return;
        }

        self.is_batch_installing = true;
        self.app_store.update(cx, |s, cx| {
            for id in &targets {
                s.install_app_with_options(id, None, None, false, false, cx);
            }
        });
        self.is_batch_installing = false;
        cx.notify();
    }

    pub fn open_detail(&mut self, app_id: String, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id,
                    force_refresh: false,
                },
                cx,
            );
        });
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}

impl Render for CollectionPreviewModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let icon_store = self.app_store.read(cx).icon_store();
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let display_title = self
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| t(locale, "collection.preview.default_title").to_string());

        let header = v_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .gap(px(6.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::PackageCheck)
                                    .size(px(18.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.lg)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(display_title),
                            )
                            .when(!self.is_loading && self.load_error.is_none(), |row| {
                                row.child(CountBadge::new(self.items.len()))
                            }),
                    )
                    .child(
                        Button::new("collection-preview-close")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .when_some(
                self.note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                |col, note_s| {
                    col.child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(note_s),
                    )
                },
            )
            .child(
                div()
                    .text_size(theme.typography.xs)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, "collection.preview.subtitle")),
            )
            .into_any_element();

        let store = self.app_store.read(cx);
        let mut uninstalled_count = 0usize;
        let mut selected_uninstalled_count = 0usize;

        let body = if self.is_loading {
            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_secondary)
                        .child(t(locale, "collection.preview.loading")),
                )
                .child(skeleton_box(px(480.0).into(), px(56.0).into(), cx))
                .child(skeleton_box(px(480.0).into(), px(56.0).into(), cx))
                .into_any_element()
        } else if let Some(err) = self.load_error.clone() {
            div()
                .w_full()
                .p(px(20.0))
                .child(StatusBanner::new(NoticeTone::Error, err))
                .into_any_element()
        } else if self.items.is_empty() {
            div()
                .w_full()
                .p(px(20.0))
                .child(
                    EmptyState::new()
                        .icon(YeziIcon::Package)
                        .title(t(locale, "collection.preview.empty")),
                )
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = self
                .items
                .iter()
                .enumerate()
                .map(|(ix, app)| {
                    let key = canonical_lookup_id(&app.core.id);
                    let installed = store.library.is_installed(&app.core.id);
                    let is_installing = store.library.installing_app_ids.contains(&key);
                    let is_sel = !installed && self.selected_ids.contains(&key);
                    if !installed {
                        uninstalled_count += 1;
                        if is_sel {
                            selected_uninstalled_count += 1;
                        }
                    }
                    let supports_host = host_platform_supported(app);
                    let desc = match locale {
                        Locale::EnUs => app
                            .core
                            .description_en
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(app.core.description.as_str()),
                        Locale::ZhCn => app.core.description.as_str(),
                    }
                    .trim()
                    .to_string();

                    let toggle_id = app.core.id.clone();
                    let detail_id = app.core.id.clone();
                    let platforms: Vec<AnyElement> = app
                        .core
                        .platforms
                        .iter()
                        .filter_map(|p| PlatformId::parse(p))
                        .map(|pid| {
                            Icon::new(platform_icon(pid))
                                .size(px(12.0))
                                .text_color(palette.text_tertiary)
                                .into_any_element()
                        })
                        .collect();

                    h_flex()
                        .id(("collection-preview-row", ix))
                        .w_full()
                        .p(px(12.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(if is_sel {
                            palette.brand_primary
                        } else {
                            palette.border_subtle
                        })
                        .bg(if is_sel {
                            palette.brand_subtle
                        } else {
                            palette.bg_card
                        })
                        .when(!installed, |r| {
                            r.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_select(&toggle_id, cx);
                                }))
                        })
                        .child(
                            Icon::new(if installed {
                                YeziIcon::CheckCircle2
                            } else if is_sel {
                                YeziIcon::Check
                            } else {
                                YeziIcon::Plus
                            })
                            .size(px(14.0))
                            .text_color(if installed {
                                palette.status_success
                            } else if is_sel {
                                palette.brand_primary
                            } else {
                                palette.text_tertiary
                            }),
                        )
                        .child({
                            let frame = AppIconFrame::new(app.core.name.clone())
                                .app_id(app.core.id.clone())
                                .icon_bg(app.core.icon_bg.clone())
                                .remote_url_hint(app.core.icon.clone())
                                .size(AppIconFrameSize::Md);
                            match icon_store.clone() {
                                Some(store) => frame.icon_store(store),
                                None => frame,
                            }
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.0))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            Button::new(("col-prev-name", ix))
                                                .ghost()
                                                .xsmall()
                                                .compact()
                                                .label(SharedString::from(app.core.name.clone()))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.open_detail(detail_id.clone(), cx);
                                                })),
                                        )
                                        .child(
                                            div()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(app.core.id.clone()),
                                        )
                                        .when(!app.core.latest_version.trim().is_empty(), |r| {
                                            r.child(StatusTag::new(
                                                app.core.latest_version.trim().to_string(),
                                            ))
                                        })
                                        .when(!app.core.license.is_empty(), |r| {
                                            r.child(StatusTag::new(app.core.license.clone()))
                                        })
                                        .when(!platforms.is_empty(), |r| {
                                            r.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .children(platforms),
                                            )
                                        })
                                        .when(!supports_host && !installed, |r| {
                                            r.child(
                                                StatusTag::new(t(
                                                    locale,
                                                    "collection.preview.incompatible_hint",
                                                ))
                                                .tone(NoticeTone::Warning),
                                            )
                                        }),
                                )
                                .when(!desc.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_secondary)
                                            .truncate()
                                            .child(desc),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .when(is_installing || installed, |slot| {
                                    slot.child(
                                        StatusTag::new(t(
                                            locale,
                                            if is_installing {
                                                "collection.preview.installing_tag"
                                            } else {
                                                "collection.preview.installed_tag"
                                            },
                                        ))
                                        .tone(
                                            if is_installing {
                                                NoticeTone::Info
                                            } else {
                                                NoticeTone::Success
                                            },
                                        ),
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(8.0))
                .children(rows)
                .into_any_element()
        };

        let all_uninstalled_selected =
            uninstalled_count > 0 && selected_uninstalled_count == uninstalled_count;
        let sel_count_s = selected_uninstalled_count.to_string();

        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        Button::new("col-prev-toggle-all")
                            .secondary()
                            .small()
                            .label(SharedString::from(t(
                                locale,
                                if all_uninstalled_selected {
                                    "collection.preview.deselect_all"
                                } else {
                                    "collection.preview.select_all_uninstalled"
                                },
                            )))
                            .disabled(
                                self.is_loading
                                    || uninstalled_count == 0
                                    || self.is_batch_installing,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_select_uninstalled(cx);
                            })),
                    )
                    .when(!self.is_loading && uninstalled_count > 0, |row| {
                        row.child(
                            div()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .child(t_args(
                                    locale,
                                    "collection.preview.selected_summary",
                                    &[("count", sel_count_s.as_str())],
                                )),
                        )
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("col-prev-fav-all")
                            .secondary()
                            .small()
                            .icon(Icon::new(YeziIcon::BookmarkPlus).size(px(13.0)))
                            .label(SharedString::from(t(
                                locale,
                                "collection.preview.favorite_all",
                            )))
                            .disabled(
                                self.is_loading || self.items.is_empty() || self.is_favoriting_all,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.favorite_all(cx);
                            })),
                    )
                    .child(
                        Button::new("col-prev-install-selected")
                            .primary()
                            .small()
                            .icon(Icon::new(YeziIcon::Download).size(px(13.0)))
                            .label(SharedString::from(t(
                                locale,
                                "collection.preview.install_selected",
                            )))
                            .disabled(
                                self.is_loading
                                    || selected_uninstalled_count == 0
                                    || self.is_batch_installing,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.install_selected(cx);
                            })),
                    ),
            )
            .into_any_element();

        ModalShell::new("yezi-collection-preview-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(720.0))
            .max_height(Some(px(680.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modals::init_keybindings;
    use crate::theme;
    use gpui::{AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::models::AppCore;

    fn make_app(id: &str, platforms: &[&str]) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: id.to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "v1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "Dev".to_string(),
                is_verified: true,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: platforms.iter().map(|s| (*s).to_string()).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[gpui::test]
    fn collection_preview_never_auto_installs_and_only_queues_explicit_selection(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| {
                    CollectionPreviewModal::new(
                        st,
                        Some("Dev Tools".to_string()),
                        Some("Reviewed list".to_string()),
                        vec!["acme/alpha".into(), "acme/beta".into()],
                        cx,
                    )
                });
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let host = host_os();
        vcx.update(|_window, cx| {
            modal.update(cx, |m, cx| {
                m.apply_hydrated_items(
                    vec![
                        make_app("acme/alpha", &[host]),
                        make_app("acme/beta", &["other_os_only"]),
                    ],
                    cx,
                );
                // 水合完成后默认仅选中宿主支持的应用，且绝不自动派发下载/安装
                assert!(m.selected_ids.contains("acme/alpha"));
                assert!(!m.selected_ids.contains("acme/beta"));
                assert!(m.app_store.read(cx).library.installing_app_ids.is_empty());
                assert!(m.app_store.read(cx).downloads.tasks().is_empty());

                // 取消选中后，点击 install_selected 也不应有副作用
                m.toggle_select("acme/alpha", cx);
                assert!(m.selected_ids.is_empty());
                m.install_selected(cx);
                assert!(m.app_store.read(cx).library.installing_app_ids.is_empty());
            });
        });
    }
}
