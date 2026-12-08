//! `yezi://` 7 路由深链调度器（`DeepLinkRouter`，对标 `main:src/app/hooks/useDeepLink.ts`）。
//!
//! - 统一经 `yezi_core::services::system::handle_deep_link`（内部复用 `DeepLinkParser`）解析；
//! - 支持全 7 类路由及热启动堆叠覆盖：`InstallConfirmDialog` 打开期间入站深链排队，门禁结算后再派发；
//! - 守住安全边界：`install` 必压入 `InstallConfirmKind::DeepLink`，`collection` 仅开预览，未知视图静默忽略。

use crate::app_runtime::YeziGlobal;
use crate::stores::{AppStore, InstallConfirmKind, InstallConfirmRequest, OpenModal, ViewType};
use crate::theme::NoticeTone;
use gpui::{App, AppContext as _, Context, Entity, Global};
use std::collections::VecDeque;
use yezi_core::models::DeepLinkAction;

#[derive(Clone)]
struct GlobalDeepLinkRouter(Entity<DeepLinkRouter>);

impl Global for GlobalDeepLinkRouter {}

/// 全局深链路由器，维护在阻塞门禁（`InstallConfirmDialog`）期间到达的待处理队列。
pub struct DeepLinkRouter {
    app_store: Entity<AppStore>,
    queued_urls: VecDeque<String>,
}

impl DeepLinkRouter {
    pub fn init(cx: &mut App, app_store: Entity<AppStore>) -> Entity<Self> {
        let entity = cx.new(|cx| {
            let router = Self {
                app_store: app_store.clone(),
                queued_urls: VecDeque::new(),
            };
            cx.observe(&app_store, |this: &mut Self, _, cx| {
                this.drain_queued_if_unblocked(cx);
            })
            .detach();
            router
        });
        cx.set_global(GlobalDeepLinkRouter(entity.clone()));
        entity
    }

    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalDeepLinkRouter>().map(|g| g.0.clone())
    }

    pub fn queued_len(&self) -> usize {
        self.queued_urls.len()
    }

    /// 消费并分发一条原始 `yezi://` 深链：若存在阻塞确认弹窗则排队，否则立即解析并路由。
    pub fn dispatch_raw_url(&mut self, raw_url: &str, cx: &mut Context<Self>) {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.app_store.read(cx).has_blocking_modal() {
            self.queued_urls.push_back(trimmed.to_string());
            cx.notify();
            return;
        }
        self.execute_raw_url(trimmed, cx);
    }

    /// 若当前阻塞门禁已关闭，按 FIFO 逐条取出并执行排队深链（遇新门禁则停止继续出队）。
    pub fn drain_queued_if_unblocked(&mut self, cx: &mut Context<Self>) {
        while !self.queued_urls.is_empty() && !self.app_store.read(cx).has_blocking_modal() {
            if let Some(next_url) = self.queued_urls.pop_front() {
                self.execute_raw_url(&next_url, cx);
            }
        }
    }

    fn execute_raw_url(&mut self, raw_url: &str, cx: &mut Context<Self>) {
        let parsed = if let Some(global) = YeziGlobal::try_global(cx) {
            global.core.system().handle_deep_link(raw_url)
        } else {
            yezi_core::services::system::handle_deep_link(raw_url.to_string())
        };

        match parsed {
            Ok(action) => self.apply_action(action, cx),
            Err(err) => {
                let msg = err.to_string();
                self.app_store.update(cx, |s, cx| {
                    s.emit_toast(msg, NoticeTone::Error, cx);
                });
            }
        }
    }

    /// 执行已解析的 [`DeepLinkAction`] 7 类动作。
    pub fn apply_action(&mut self, action: DeepLinkAction, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| match action {
            DeepLinkAction::AppDetail { app_id } => {
                s.replace_or_open_app_detail(app_id, false, cx);
            }
            DeepLinkAction::InstallApp { app_id } => {
                // 绝不静默自动安装：打开详情并在最上层压入 DeepLink 安全确认门禁
                s.replace_or_open_app_detail(app_id.clone(), false, cx);
                s.open_modal(
                    OpenModal::InstallConfirm(InstallConfirmRequest {
                        app_id,
                        kind: InstallConfirmKind::DeepLink,
                    }),
                    cx,
                );
            }
            DeepLinkAction::Search { query } => {
                // 与标题栏回车同一入口：换词时清旧在线结果、写入搜索词（`TitleBar` 观察后同步输入框）、
                // 切到 `Home` 并立即发起本地检索；在线检索由 `SearchResultsView` 按新词接力。
                s.submit_catalog_search(query, cx);
                s.navigate(ViewType::Home, cx);
            }
            DeepLinkAction::DeveloperProfile { owner } => {
                s.open_modal(OpenModal::DeveloperProfile { login: owner }, cx);
            }
            DeepLinkAction::OpenView { view } => {
                // 含 `updates` 别名映射；未知视图名静默忽略且不写入 Toast
                let _ = s.navigate_str(&view, cx);
            }
            DeepLinkAction::LaunchpadApp { app_id } => {
                // 切至广场视图、高亮对应卡片并弹出详情（不进入 InstallConfirm 态）
                s.open_launchpad_item(app_id.clone(), cx);
                s.replace_or_open_app_detail(app_id, false, cx);
            }
            DeepLinkAction::Collection {
                title,
                note,
                app_ids,
            } => {
                // 合集预览（绝不自动安装或触发 InstallConfirm）
                s.open_modal(
                    OpenModal::CollectionPreview {
                        title: (!title.is_empty()).then_some(title),
                        note,
                        app_ids,
                    },
                    cx,
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::stores::ViewFocus;
    use crate::theme;
    use gpui::TestAppContext;

    #[gpui::test]
    fn deeplink_router_covers_all_seven_routes_and_queues_during_blocking_gate(
        cx: &mut TestAppContext,
    ) {
        let (store, router) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let s = AppStore::init(cx);
            let r = DeepLinkRouter::init(cx, s.clone());
            (s, r)
        });

        // 1. AppDetail & replace-in-place
        cx.update(|cx| {
            router.update(cx, |r, cx| r.dispatch_raw_url("yezi://app/acme/alpha", cx));
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::AppDetail {
                    app_id: "acme/alpha".into(),
                    force_refresh: false
                })
            );
            router.update(cx, |r, cx| r.dispatch_raw_url("yezi://acme/beta", cx));
            assert_eq!(
                store.read(cx).navigation.modal_stack,
                vec![OpenModal::AppDetail {
                    app_id: "acme/beta".into(),
                    force_refresh: false
                }]
            );
        });

        // 2. Search
        cx.update(|cx| {
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://search?q=markdown+editor", cx)
            });
            assert_eq!(store.read(cx).current_view(), ViewType::Home);
            assert_eq!(store.read(cx).catalog.search_query, "markdown editor");
            // 深链与标题栏提交同路径：本地检索已立即执行完毕（无核心时走内存兜底）
            assert!(!store.read(cx).search.is_searching_local);
        });

        // 3. DeveloperProfile
        cx.update(|cx| {
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://developer/octocat", cx)
            });
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::DeveloperProfile {
                    login: "octocat".into()
                })
            );
        });

        // 4. OpenView (including `updates` alias) & unknown view silently ignored
        cx.update(|cx| {
            let toast_before = store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len();
            router.update(cx, |r, cx| r.dispatch_raw_url("yezi://view/updates", cx));
            assert_eq!(store.read(cx).current_view(), ViewType::Installed);
            assert_eq!(
                store.read(cx).navigation.view_focus,
                Some(ViewFocus::Updates)
            );

            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://view/doesnotexist", cx)
            });
            assert_eq!(store.read(cx).current_view(), ViewType::Installed);
            let toast_after = store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len();
            assert_eq!(toast_after, toast_before);
        });

        // 5. LaunchpadApp (opens Launchpad + focuses + AppDetail, NOT InstallConfirm)
        cx.update(|cx| {
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://launchpad/acme/hyper", cx)
            });
            assert_eq!(store.read(cx).current_view(), ViewType::Launchpad);
            assert_eq!(
                store.read(cx).navigation.launchpad_focus_id.as_deref(),
                Some("acme/hyper")
            );
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::AppDetail {
                    app_id: "acme/hyper".into(),
                    force_refresh: false
                })
            );
            assert!(!store.read(cx).has_blocking_modal());
        });

        // 6. Collection (only opens CollectionPreview, never triggers install or InstallConfirm)
        cx.update(|cx| {
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://collection?title=Pack&ids=acme/one,acme/two", cx)
            });
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::CollectionPreview {
                    title: Some("Pack".into()),
                    note: None,
                    app_ids: vec!["acme/one".into(), "acme/two".into()],
                })
            );
            assert!(!store.read(cx).has_blocking_modal());
        });

        // 7. InstallApp triggers blocking InstallConfirmDialog::DeepLink; new deep links queue until settled
        cx.update(|cx| {
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://install/acme/target", cx)
            });
            assert!(store.read(cx).has_blocking_modal());
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::InstallConfirm(InstallConfirmRequest {
                    app_id: "acme/target".into(),
                    kind: InstallConfirmKind::DeepLink,
                }))
            );

            // Arrives while blocking gate is open -> queued cleanly
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("yezi://developer/queued-dev", cx);
            });
            assert_eq!(router.read(cx).queued_len(), 1);

            // Dismiss gate -> queued deep link drains automatically!
            let req = InstallConfirmRequest {
                app_id: "acme/target".into(),
                kind: InstallConfirmKind::DeepLink,
            };
            store.update(cx, |s, cx| s.cancel_install_confirm(&req, cx));
        });
        cx.run_until_parked();

        cx.read(|cx| {
            assert_eq!(router.read(cx).queued_len(), 0);
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::DeveloperProfile {
                    login: "queued-dev".into()
                })
            );
        });

        // 8. Invalid URL pushes error Toast
        cx.update(|cx| {
            let before = store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len();
            router.update(cx, |r, cx| {
                r.dispatch_raw_url("https://not-yezi.example", cx)
            });
            let after = store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len();
            assert_eq!(after, before + 1);
            assert_eq!(
                store
                    .read(cx)
                    .toast_store()
                    .unwrap()
                    .read(cx)
                    .current()
                    .unwrap()
                    .tone,
                NoticeTone::Error
            );
        });
    }
}
