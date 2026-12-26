//! 开发者主页弹窗（`DeveloperProfileModal`）：头像与账户角色、GitHub 关注/取关、离线兜底横幅、语言分布条与双仓库分区。

pub mod model;
pub mod profile_header;
pub mod repos_list;

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{skeleton_box, EmptyState};
use crate::i18n::{t, Locale};
use crate::modals::developer_profile::model::{
    filter_and_sort_other_repos, partition_developer_repos, DeveloperRepoSort,
    OtherReposFilterOptions, PartitionedRepos,
};
use crate::modals::developer_profile::profile_header::{render_profile_header, FollowUiState};
use crate::modals::developer_profile::repos_list::{
    render_cataloged_apps_grid, render_public_repos_list, PublicReposListProps,
};
use crate::modals::{modal_icon_button, ModalShell, ModalSize};
use crate::stores::{AppStore, OpenModal, ViewFocus, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, AppContext as _, Context, Entity,
    FocusHandle, Focusable, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::{rc::Rc, sync::Arc};
use yezi_core::models::{DeveloperProfile, GitHubAccountType};

type FilteredRepos = Rc<Vec<yezi_core::models::DeveloperRepoItem>>;

pub struct DeveloperProfileModal {
    profile_read: TaskSlot,
    following_read: TaskSlot,
    app_store: Entity<AppStore>,
    login: String,
    reads_closed: bool,
    req_seq: u64,
    profile: Option<Rc<DeveloperProfile>>,
    repos: Option<PartitionedRepos>,
    has_forks: bool,
    visible_repos: Option<(OtherReposFilterOptions, FilteredRepos)>,
    list_revision: u64,
    is_loading: bool,
    load_error: Option<String>,
    is_following: bool,
    follow_checking: bool,
    follow_pending: bool,
    follow_error: Option<String>,
    follower_delta: i64,
    filter_opts: OtherReposFilterOptions,
    search_input: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for DeveloperProfileModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl DeveloperProfileModal {
    pub fn new(
        app_store: Entity<AppStore>,
        login: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "developer_profile.search_placeholder"))
        });
        let sub_input = cx.subscribe_in(
            &search_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.filter_opts.query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_store = cx.observe(&app_store, |_, _, cx| cx.notify());
        let subs = vec![sub_input, sub_store];

        let mut modal = Self {
            profile_read: TaskSlot::default(),
            following_read: TaskSlot::default(),
            app_store,
            login,
            reads_closed: false,
            req_seq: 0,
            profile: None,
            repos: None,
            has_forks: false,
            visible_repos: None,
            list_revision: 0,
            is_loading: true,
            load_error: None,
            is_following: false,
            follow_checking: false,
            follow_pending: false,
            follow_error: None,
            follower_delta: 0,
            filter_opts: OtherReposFilterOptions::default(),
            search_input,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.load_profile(cx);
        modal
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    pub fn profile(&self) -> Option<&DeveloperProfile> {
        self.profile.as_deref()
    }

    /// 注入档案载荷（供单测与 headless 验证离线横幅、截断提示及仓库点击切换）。
    #[cfg(test)]
    pub fn set_profile_for_test(&mut self, profile: DeveloperProfile, cx: &mut Context<Self>) {
        self.is_loading = false;
        self.load_error = None;
        self.replace_profile(profile);
        cx.notify();
    }

    fn replace_profile(&mut self, profile: DeveloperProfile) {
        let repos = partition_developer_repos(&profile.repos);
        self.has_forks = repos.others.iter().any(|r| r.is_fork);
        self.repos = Some(repos);
        self.visible_repos = None;
        self.profile = Some(Rc::new(profile));
    }

    fn visible_repos(&mut self) -> FilteredRepos {
        if let Some((_, visible)) = self
            .visible_repos
            .as_ref()
            .filter(|(key, _)| key == &self.filter_opts)
        {
            return visible.clone();
        }
        self.list_revision = self.list_revision.wrapping_add(1);
        let visible = Rc::new(filter_and_sort_other_repos(
            self.repos.as_ref().map_or(&[], |r| r.others.as_slice()),
            &self.filter_opts,
        ));
        self.visible_repos = Some((self.filter_opts.clone(), visible.clone()));
        visible
    }

    pub(crate) fn close_reads(&mut self) {
        self.reads_closed = true;
        self.profile_read.cancel();
        self.following_read.cancel();
    }

    pub fn load_profile(&mut self, cx: &mut Context<Self>) {
        if self.reads_closed {
            return;
        }
        self.following_read.cancel();
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.is_loading = false;
            return;
        };
        self.req_seq = self.req_seq.wrapping_add(1);
        let seq = self.req_seq;
        self.is_loading = true;
        self.load_error = None;
        self.is_following = false;
        self.follow_checking = false;
        self.follow_pending = false;
        self.follow_error = None;
        self.follower_delta = 0;

        let core = Arc::clone(&global.core);
        let dev = self.login.clone();
        let task = spawn_core(
            cx,
            async move { core.forge().get_developer_profile(&dev).await },
            move |this, res, cx| {
                if this.reads_closed || this.req_seq != seq {
                    return;
                }
                this.is_loading = false;
                match res {
                    Ok(profile) => {
                        let is_org = profile.account_type == GitHubAccountType::Organization;
                        let is_offline = profile.is_offline_fallback;
                        let login_for_follow = profile.login.clone();
                        this.replace_profile(profile);
                        if !is_offline {
                            this.check_following(&login_for_follow, is_org, seq, cx);
                        }
                    }
                    Err(err) => {
                        this.load_error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        );
        self.profile_read.replace(task);
    }

    fn check_following(
        &mut self,
        target_login: &str,
        is_org: bool,
        seq: u64,
        cx: &mut Context<Self>,
    ) {
        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let Some(user) = oauth.filter(|u| !u.is_expired) else {
            return;
        };
        if is_org && !user.has_org_scope {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.follow_checking = true;
        let core = Arc::clone(&global.core);
        let login_owned = target_login.to_string();
        let task = spawn_core(
            cx,
            async move {
                core.oauth()
                    .check_github_following(&login_owned, is_org)
                    .await
            },
            move |this, res, cx| {
                if this.reads_closed || this.req_seq != seq {
                    return;
                }
                this.follow_checking = false;
                if let Ok(following) = res {
                    this.is_following = following;
                }
                cx.notify();
            },
        );
        self.following_read.replace(task);
    }

    pub fn handle_follow_click(&mut self, cx: &mut Context<Self>) {
        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let Some(user) = oauth.filter(|u| !u.is_expired) else {
            self.app_store.update(cx, |s, cx| {
                s.close_top_modal(cx);
                s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
                s.emit_toast(
                    t(Locale::current(cx), "developer_profile.follow_login_hint"),
                    NoticeTone::Info,
                    cx,
                );
            });
            return;
        };
        let Some(profile) = self.profile.as_ref() else {
            return;
        };
        let is_org = profile.account_type == GitHubAccountType::Organization;
        if profile.is_offline_fallback
            || (is_org && !user.has_org_scope)
            || self.follow_pending
            || self.follow_checking
        {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let target_login = profile.login.clone();
        let was_following = self.is_following;
        let seq = self.req_seq;
        self.follow_pending = true;
        self.follow_error = None;
        cx.notify();

        spawn_core(
            cx,
            async move {
                if was_following {
                    core.oauth()
                        .unfollow_github_user(&target_login, is_org)
                        .await
                } else {
                    core.oauth().follow_github_user(&target_login, is_org).await
                }
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.follow_pending = false;
                match res {
                    Ok(_) => {
                        this.is_following = !was_following;
                        this.follower_delta += if was_following { -1 } else { 1 };
                    }
                    Err(err) => {
                        this.follow_error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }

    /// 仓库详情叠在当前作者页之上，返回时复用该页的筛选、滚动和触发焦点。
    pub fn open_repo_detail(&mut self, app_id: String, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            if matches!(s.navigation.top_modal(),
                Some(OpenModal::DeveloperProfile { login }) if login.eq_ignore_ascii_case(&self.login))
            {
                s.open_modal(
                    OpenModal::AppDetail { app_id, force_refresh: false },
                    cx,
                );
            }
        });
    }

    pub fn toggle_language_filter(&mut self, lang: &str, cx: &mut Context<Self>) {
        let already = self
            .filter_opts
            .language_filter
            .as_deref()
            .is_some_and(|cur| cur.eq_ignore_ascii_case(lang));
        self.filter_opts.language_filter = (!already).then(|| lang.to_string());
        cx.notify();
    }

    pub fn toggle_exclude_archived(&mut self, cx: &mut Context<Self>) {
        self.filter_opts.exclude_archived = !self.filter_opts.exclude_archived;
        cx.notify();
    }

    pub fn toggle_include_forks(&mut self, cx: &mut Context<Self>) {
        self.filter_opts.include_forks = !self.filter_opts.include_forks;
        cx.notify();
    }

    pub fn set_sort_by(&mut self, sort: DeveloperRepoSort, cx: &mut Context<Self>) {
        if self.filter_opts.sort_by != sort {
            self.filter_opts.sort_by = sort;
            cx.notify();
        }
    }

    pub fn reset_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_opts.query.clear();
        self.filter_opts.language_filter = None;
        self.filter_opts.include_forks = false;
        self.filter_opts.exclude_archived = false;
        self.search_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        cx.notify();
    }
}

impl Render for DeveloperProfileModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let is_logged_in = oauth.as_ref().is_some_and(|u| !u.is_expired);
        let is_org = self
            .profile
            .as_ref()
            .is_some_and(|p| p.account_type == GitHubAccountType::Organization);
        let missing_org_scope =
            is_logged_in && is_org && !oauth.as_ref().is_some_and(|u| u.has_org_scope);

        let is_self = self.profile.as_ref().is_some_and(|p| {
            oauth
                .as_ref()
                .is_some_and(|u| u.login.eq_ignore_ascii_case(&p.login))
        });

        let header = if self.is_loading {
            div()
                .relative()
                .w_full()
                .px(px(20.0))
                .py(px(16.0))
                .child(
                    h_flex()
                        .w_full()
                        .pr(px(40.0))
                        .gap(px(16.0))
                        .items_start()
                        .child(
                            div()
                                .size(px(72.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .overflow_hidden()
                                .child(skeleton_box(px(72.0).into(), px(72.0).into(), cx)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .child(skeleton_box(px(180.0).into(), px(22.0).into(), cx))
                                        .child(skeleton_box(px(120.0).into(), px(26.0).into(), cx)),
                                )
                                .child(skeleton_box(px(300.0).into(), px(14.0).into(), cx))
                                .child(
                                    h_flex()
                                        .gap(px(12.0))
                                        .child(skeleton_box(px(82.0).into(), px(16.0).into(), cx))
                                        .child(skeleton_box(px(82.0).into(), px(16.0).into(), cx))
                                        .child(skeleton_box(px(82.0).into(), px(16.0).into(), cx)),
                                )
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap(px(6.0))
                                        .child(skeleton_box(
                                            relative(1.0).into(),
                                            px(4.0).into(),
                                            cx,
                                        ))
                                        .child(skeleton_box(px(240.0).into(), px(10.0).into(), cx)),
                                ),
                        ),
                )
                .child(
                    div().absolute().top(px(16.0)).right(px(20.0)).child(
                        modal_icon_button(
                            "dev-profile-loading-close",
                            t(locale, "developer_profile.close"),
                            YeziIcon::X,
                            palette.text_secondary,
                            false,
                            &theme,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close(cx);
                        })),
                    ),
                )
                .into_any_element()
        } else if let Some(err) = self.load_error.clone() {
            h_flex()
                .w_full()
                .px(px(20.0))
                .py(px(16.0))
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_color(palette.status_danger)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(t(locale, "developer_profile.load_failed")),
                        )
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.sm)
                                .child(err),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("dev-profile-retry")
                                .secondary()
                                .small()
                                .h(px(28.0))
                                .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                                .label(SharedString::from(t(locale, "developer_profile.retry")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.load_profile(cx);
                                })),
                        )
                        .child(
                            modal_icon_button(
                                "dev-profile-err-close",
                                t(locale, "developer_profile.close"),
                                YeziIcon::X,
                                palette.text_secondary,
                                false,
                                &theme,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                        ),
                )
                .into_any_element()
        } else if let Some(profile) = self.profile.clone() {
            let follow_state = FollowUiState {
                is_logged_in,
                is_self,
                missing_org_scope,
                is_following: self.is_following,
                checking: self.follow_checking,
                pending: self.follow_pending,
                error: self.follow_error.as_deref(),
                follower_delta: self.follower_delta,
            };
            render_profile_header(&profile, follow_state, cx)
        } else {
            div().into_any_element()
        };

        let body = if self.is_loading {
            v_flex()
                .w_full()
                .gap(px(20.0))
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .child(skeleton_box(px(140.0).into(), px(18.0).into(), cx))
                        .child(
                            h_flex()
                                .w_full()
                                .gap(px(8.0))
                                .child(div().flex_1().child(skeleton_box(
                                    relative(1.0).into(),
                                    px(108.0).into(),
                                    cx,
                                )))
                                .child(div().flex_1().child(skeleton_box(
                                    relative(1.0).into(),
                                    px(108.0).into(),
                                    cx,
                                ))),
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .child(skeleton_box(px(160.0).into(), px(18.0).into(), cx))
                                .child(skeleton_box(px(220.0).into(), px(28.0).into(), cx)),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .rounded(theme.radii.lg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.bg_card)
                                .overflow_hidden()
                                .children((0..5).map(|i| {
                                    div()
                                        .w_full()
                                        .h(px(62.0))
                                        .px(px(16.0))
                                        .py(px(12.0))
                                        .when(i < 4, |d| {
                                            d.border_b_1().border_color(palette.border_subtle)
                                        })
                                        .child(
                                            v_flex()
                                                .gap(px(8.0))
                                                .child(skeleton_box(
                                                    px(180.0).into(),
                                                    px(14.0).into(),
                                                    cx,
                                                ))
                                                .child(skeleton_box(
                                                    px(320.0).into(),
                                                    px(12.0).into(),
                                                    cx,
                                                )),
                                        )
                                })),
                        ),
                )
                .into_any_element()
        } else if self.load_error.is_some() {
            div().into_any_element()
        } else if let Some(profile) = self.profile.clone() {
            if profile.repos.is_empty() {
                EmptyState::new()
                    .title(t(locale, "developer_profile.empty_repos"))
                    .into_any_element()
            } else {
                let visible = self.visible_repos();
                let part = self
                    .repos
                    .as_ref()
                    .expect("profile and repo partition are replaced together");
                v_flex()
                    .w_full()
                    .gap(px(20.0))
                    .child(render_cataloged_apps_grid(
                        &part.cataloged,
                        &self.app_store,
                        cx,
                    ))
                    .child(render_public_repos_list(
                        PublicReposListProps {
                            others_len: part.others.len(),
                            visible,
                            revision: self.list_revision,
                            has_forks: self.has_forks,
                            has_cataloged: !part.cataloged.is_empty(),
                            repos_truncated: profile.repos_truncated,
                            public_repos: profile.public_repos,
                            total_fetched_count: profile.repos.len(),
                            search_input: &self.search_input,
                            filter_opts: &self.filter_opts,
                        },
                        cx,
                    ))
                    .into_any_element()
            }
        } else {
            div().into_any_element()
        };

        ModalShell::new("yezi-developer-profile-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Lg)
            .fill_height()
            .custom_header(header)
            .body(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modals::developer_profile::model::DeveloperRepoSort;
    use crate::stores::OpenModal;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::models::DeveloperRepoItem;

    #[gpui::test]
    fn issue28_developer_profile_bounded_rows_and_sort(cx: &mut TestAppContext) {
        use crate::frame_trace as trace;
        let (modal, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = AppStore::init(cx);
                let modal =
                    cx.new(|cx| DeveloperProfileModal::new(store, "alice".into(), window, cx));
                modal.update(cx, |m, cx| {
                    let mut p = sample_profile(false);
                    let base = p.repos.pop().unwrap();
                    p.repos.extend((0..200).map(|i| {
                        let mut r = base.clone();
                        r.name = format!("helper-{i:03}");
                        r.id = format!("alice/{}", r.name);
                        r.full_name = r.id.clone();
                        r.stars = (200 - i) as u64;
                        r.description = (i % 2 == 0).then(|| "A row with a description".repeat(3));
                        r
                    }));
                    p.public_repos = 201;
                    m.set_profile_for_test(p, cx);
                });
                (modal.clone(), Root::new(modal, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(gpui::size(px(1050.), px(720.)));
        let draw = |v: &mut VisualTestContext| {
            v.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        for _ in 0..3 {
            draw(&mut vcx);
            vcx.run_until_parked();
        }
        trace::enable_for_test();
        for _ in 0..6 {
            draw(&mut vcx);
        }
        let repeat = trace::value("28.developer.filter");
        let rows = trace::value("28.developer.row");
        modal.update(&mut vcx, |m, cx| {
            m.set_sort_by(DeveloperRepoSort::Stars, cx)
        });
        draw(&mut vcx);
        let sort_changes = trace::value("28.developer.filter") - repeat;
        eprintln!("28 developer frames=6 entries=200 filter={repeat} rows={rows} after_sort={sort_changes}");
        assert!(rows > 0);
        assert_eq!(repeat, 0);
        assert!(rows < 150, "visible row bound violated: {rows}");
        assert_eq!(sort_changes, 1);
        use crate::components::app_card::press_card_key;
        vcx.update(|window, cx| {
            let search = modal.read(cx).search_input.clone();
            window.focus(&search.read(cx).focus_handle(cx), cx);
        });
        let mut keyboard_row = 0;
        for _ in 0..60 {
            press_card_key(&mut vcx, "tab");
            vcx.run_until_parked();
            let rows = crate::views::viewport::record(|| draw(&mut vcx));
            keyboard_row = rows
                .iter()
                .find(|row| row.y + row.height > row.clip.top() && row.y < row.clip.bottom())
                .map_or(0, |row| row.start);
            if keyboard_row > 10 {
                break;
            }
        }
        assert!(
            (11..40).contains(&keyboard_row),
            "Tab must focus and reveal repo rows after the initial virtual slice: {keyboard_row}"
        );
        let visible_row = |rows: &[crate::views::viewport::BuiltRow]| {
            rows.iter()
                .find(|row| row.y + row.height > row.clip.top() && row.y < row.clip.bottom())
                .map_or(0, |row| row.start)
        };
        let mut keyboard_back = keyboard_row;
        for _ in 0..60 {
            press_card_key(&mut vcx, "shift-tab");
            vcx.run_until_parked();
            keyboard_back = visible_row(&crate::views::viewport::record(|| draw(&mut vcx)));
            if keyboard_back + 3 < keyboard_row {
                break;
            }
        }
        assert!(
            keyboard_back + 3 < keyboard_row,
            "Shift+Tab must go back through real earlier virtual rows: {keyboard_back}"
        );
        eprintln!("28 developer keyboard reveal first row={keyboard_row}, back={keyboard_back}");
        use gpui::{point, ScrollDelta, ScrollEvent};
        let drawn = crate::views::viewport::record(|| draw(&mut vcx));
        let first = drawn
            .iter()
            .find(|row| {
                row.y + row.height / 2. > row.clip.top()
                    && row.y + row.height / 2. < row.clip.bottom()
            })
            .expect("visible mouse target");
        vcx.simulate_event(ScrollEvent {
            position: point(first.clip.center().x, first.y + first.height / 2.),
            delta: ScrollDelta::Pixels(point(px(0.), px(-2600.))),
            ..Default::default()
        });
        let rows = crate::views::viewport::record(|| draw(&mut vcx));
        assert!(
            rows.iter().any(|row| row.count == 200 && row.start > 15),
            "wheel must paint later repository rows using the modal scroll: {rows:?}"
        );
        assert!(rows.len() < 35, "scroll must not build all rows");
        let new_profile = sample_profile(false);
        modal.update(&mut vcx, |m, cx| m.set_profile_for_test(new_profile, cx));
        draw(&mut vcx);
        assert_eq!(
            modal.read_with(&vcx, |m, _| m.visible_repos.as_ref().unwrap().1.len()),
            1
        );
    }

    fn sample_profile(is_offline_fallback: bool) -> DeveloperProfile {
        DeveloperProfile {
            login: "alice".to_string(),
            name: Some("Alice Dev".to_string()),
            avatar_url: String::new(),
            html_url: "https://github.com/alice".to_string(),
            bio: Some("Builds desktop tools".to_string()),
            company: None,
            location: None,
            blog: None,
            account_type: GitHubAccountType::User,
            followers: 42,
            following: 10,
            public_repos: 2,
            repos_truncated: false,
            is_offline_fallback,
            repos: vec![
                DeveloperRepoItem {
                    id: "alice/yezi-app".to_string(),
                    name: "yezi-app".to_string(),
                    full_name: "alice/yezi-app".to_string(),
                    description: Some("Cataloged app".to_string()),
                    html_url: "https://github.com/alice/yezi-app".to_string(),
                    stars: 120,
                    forks: 8,
                    language: Some("Rust".to_string()),
                    has_releases: true,
                    in_catalog: true,
                    latest_release_tag: Some("v1.0.0".to_string()),
                    is_fork: false,
                    is_archived: false,
                    pushed_at: Some("2026-01-02T00:00:00Z".to_string()),
                    license: Some("MIT".to_string()),
                    icon: None,
                    icon_bg: None,
                    description_en: None,
                    platforms: vec!["windows".to_string()],
                    is_verified: true,
                    source: None,
                },
                DeveloperRepoItem {
                    id: "alice/helper-lib".to_string(),
                    name: "helper-lib".to_string(),
                    full_name: "alice/helper-lib".to_string(),
                    description: Some("Other repo".to_string()),
                    html_url: "https://github.com/alice/helper-lib".to_string(),
                    stars: 15,
                    forks: 2,
                    language: Some("TypeScript".to_string()),
                    has_releases: false,
                    in_catalog: false,
                    latest_release_tag: None,
                    is_fork: false,
                    is_archived: false,
                    pushed_at: Some("2026-01-01T00:00:00Z".to_string()),
                    license: None,
                    icon: None,
                    icon_bg: None,
                    description_en: None,
                    platforms: vec![],
                    is_verified: false,
                    source: None,
                },
            ],
        }
    }

    #[gpui::test]
    fn round_three_repo_returns_to_the_same_author_filter_scroll_and_trigger(
        cx: &mut TestAppContext,
    ) {
        use crate::components::app_card::press_card_key;
        use crate::modals::modal_host::{ModalHost, ModalViewInstance};
        use gpui::{point, px, size, Modifiers, MouseButton, ScrollDelta, ScrollEvent};

        let ((store, host), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = AppStore::init(cx);

                let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));

                ((store, host.clone()), Root::new(host, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1120.), px(900.)));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        };
        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/original".into(),
                    force_refresh: false,
                },
                cx,
            );
            s.open_modal(
                OpenModal::DeveloperProfile {
                    login: "alice".into(),
                },
                cx,
            );
        });
        draw(&mut vcx);
        let author = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::DeveloperProfile(e) => e.clone(),
            _ => panic!("expected the developer profile"),
        });
        vcx.update(|window, cx| {
            author.update(cx, |m, cx| {
                let mut profile = sample_profile(false);
                let template = profile.repos[1].clone();
                profile.repos.extend((0..20).map(|i| {
                    let mut repo = template.clone();
                    repo.id = format!("alice/helper-{i}");
                    repo.full_name = repo.id.clone();
                    repo.name = format!("helper-{i}");
                    repo.stars = 2;
                    repo
                }));
                m.set_profile_for_test(profile, cx);
                m.set_sort_by(DeveloperRepoSort::Stars, cx);
                m.toggle_exclude_archived(cx);
                m.filter_opts.query = "helper".into();
                m.search_input
                    .update(cx, |input, cx| input.set_value("helper", window, cx));
            })
        });
        draw(&mut vcx);
        let row = |vcx: &mut VisualTestContext| vcx.debug_bounds("dev-other-repo-row-0").unwrap();
        let original_y = row(&mut vcx).top();
        vcx.simulate_event(ScrollEvent {
            position: point(px(560.), px(450.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-96.))),
            ..Default::default()
        });
        draw(&mut vcx);
        let target = row(&mut vcx);
        assert!(target.top() < original_y, "fixture must actually scroll");
        let click = point(target.left() + px(25.), target.center().y);
        vcx.simulate_mouse_down(click, MouseButton::Left, Modifiers::none());
        let trigger = vcx.update(|window, cx| window.focused(cx));
        vcx.simulate_mouse_up(click, MouseButton::Left, Modifiers::none());
        draw(&mut vcx);
        host.read_with(&vcx, |h, _| {
            assert_eq!(
                h.stack().len(),
                3,
                "project details must not discard the profile"
            );
            assert!(matches!(
                h.stack().top().unwrap().spec,
                OpenModal::AppDetail { ref app_id, .. } if app_id == "alice/helper-lib"
            ));
        });
        press_card_key(&mut vcx, "escape");
        draw(&mut vcx);
        host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::DeveloperProfile(e) => assert_eq!(e.entity_id(), author.entity_id()),
            _ => panic!("closing a project must return to its author"),
        });
        assert!((f32::from(row(&mut vcx).top()) - f32::from(target.top())).abs() <= 1.);
        vcx.update(|window, cx| {
            let m = author.read(cx);
            assert_eq!(m.search_input.read(cx).value().as_ref(), "helper");
            assert!(m.filter_opts.exclude_archived);
            assert_eq!(m.filter_opts.sort_by, DeveloperRepoSort::Stars);
            let trigger = trigger.unwrap();
            assert!(m.focus_handle(cx).contains(&trigger, window));
            assert!(!m.focus_handle(cx).is_focused(window));
            assert!(trigger.is_focused(window));
        });

        // The restored row can activate again without mouse input.
        press_card_key(&mut vcx, "space");
        draw(&mut vcx);
        host.read_with(&vcx, |h, _| assert_eq!(h.stack().len(), 3));
        press_card_key(&mut vcx, "escape");
        draw(&mut vcx);
        press_card_key(&mut vcx, "escape");
        draw(&mut vcx);
        host.read_with(&vcx, |h, _| {
            assert_eq!(h.stack().len(), 1);
            assert!(matches!(h.stack().top().unwrap().spec,
                OpenModal::AppDetail { ref app_id, .. } if app_id == "acme/original"));
        });
    }

    #[gpui::test]
    fn developer_profile_modal_offline_state_filter_and_open_detail(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            crate::modals::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity: Option<Entity<DeveloperProfileModal>> = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let dev = cx.new(|cx| DeveloperProfileModal::new(st, "alice".into(), window, cx));
            modal_entity = Some(dev.clone());

            Root::new(dev, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // Feed offline cached profile and verify offline status, partition, and filter toggles
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.set_profile_for_test(sample_profile(true), cx);
                m.toggle_language_filter("Rust", cx);
                assert_eq!(m.filter_opts.language_filter.as_deref(), Some("Rust"));
                m.toggle_language_filter("Rust", cx);
                assert_eq!(m.filter_opts.language_filter, None);
                m.set_sort_by(DeveloperRepoSort::Stars, cx);
                assert_eq!(m.filter_opts.sort_by, DeveloperRepoSort::Stars);
                m.toggle_include_forks(cx);
                assert!(m.filter_opts.include_forks);
                m.toggle_exclude_archived(cx);
                assert!(m.filter_opts.exclude_archived);
                m.reset_filters(window, cx);
                assert!(!m.filter_opts.include_forks);
                assert!(!m.filter_opts.exclude_archived);

                assert!(m.profile.as_ref().unwrap().is_offline_fallback);

                // 点击收录仓库，在作者页上方打开 AppDetail。
                m.app_store.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::DeveloperProfile {
                            login: "alice".into(),
                        },
                        cx,
                    );
                });
                m.open_repo_detail("alice/yezi-app".to_string(), cx);
            });
        });
        vcx.run_until_parked();

        let top = vcx.update(|_, cx| store.read(cx).navigation.top_modal().cloned());
        assert_eq!(
            top,
            Some(OpenModal::AppDetail {
                app_id: "alice/yezi-app".to_string(),
                force_refresh: false,
            })
        );
        store.update(&mut vcx, |s, cx| {
            assert_eq!(s.navigation.modal_stack.len(), 2);
            s.close_top_modal(cx);
            assert_eq!(
                s.navigation.top_modal(),
                Some(&OpenModal::DeveloperProfile {
                    login: "alice".into()
                })
            );
        });
    }
}
