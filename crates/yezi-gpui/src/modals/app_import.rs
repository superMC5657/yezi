//! 存量应用导入弹窗（`AppImportModal`，对标 `main:src/components/AppImportModal.tsx` & ADR-0028 / ADR-0033）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, AppIconFrame, AppIconFrameSize, CountBadge, EmptyState, InlineNotice,
    InlineNoticeSize, StatusBanner, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::strip_version_prefix;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::scanner::{
    scan_dirs::CustomScanDirEntry, types::TIER_HIGH_CONFIDENCE_THRESHOLD, AppMatchResult,
    ConfidenceTier, ImportAppRequest, MatchReason, MatchedSourceCandidate, SourceKind,
};

const MAX_REASON_TAGS: usize = 3;
/// 自定义扫描路径上限（与 `CONTEXT.md` 及设置页存储分组「至多 20 项」一致）。
const MAX_CUSTOM_SCAN_DIRS: usize = 20;

/// 判断扫描匹配项是否达到高置信默认勾选阈值。
pub fn is_high_confidence(item: &AppMatchResult) -> bool {
    item.confidence_tier == ConfidenceTier::High
        || item.confidence >= TIER_HIGH_CONFIDENCE_THRESHOLD
}

/// 归集条目全部候选来源：索引 `0` 为主来源，其后为次优候选列表。
pub fn candidates_of(item: &AppMatchResult) -> Vec<MatchedSourceCandidate> {
    let mut out = Vec::with_capacity(1 + item.alternative_sources.len());
    out.push(item.primary_candidate());
    out.extend(item.alternative_sources.iter().cloned());
    out
}

/// 返回条目当前激活候选（越界时回落主来源 `0`）。
pub fn active_candidate_of(
    item: &AppMatchResult,
    selected_idx: Option<usize>,
) -> (Vec<MatchedSourceCandidate>, usize, MatchedSourceCandidate) {
    let candidates = candidates_of(item);
    let idx = selected_idx
        .filter(|&i| i < candidates.length_safe())
        .unwrap_or(0);
    let active = candidates[idx].clone();
    (candidates, idx, active)
}

trait VecLenSafe {
    fn length_safe(&self) -> usize;
}
impl<T> VecLenSafe for Vec<T> {
    fn length_safe(&self) -> usize {
        self.len()
    }
}

/// 按所选来源构造纳管请求：Node 包以目录为路径并带 `install_method` + `package_name`，便携目录按 `portable_zip` 纳管。
pub fn import_request_of(
    item: &AppMatchResult,
    active: &MatchedSourceCandidate,
) -> ImportAppRequest {
    let kind = active.scanned.source_kind;
    let node_pm = kind.is_some_and(SourceKind::is_node_pm);
    let install_path = if node_pm {
        active
            .scanned
            .install_location
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| active.resolved_executable_path.clone())
    } else {
        active
            .resolved_executable_path
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| active.scanned.install_location.clone())
    };
    let install_method = match kind {
        Some(sk) if sk.is_node_pm() => Some(sk.to_method_str().to_string()),
        Some(SourceKind::PortableDir) => Some("portable_zip".to_string()),
        _ => None,
    };
    let package_name = if node_pm {
        active.scanned.package_name.clone()
    } else {
        None
    };

    ImportAppRequest {
        app_id: item.catalog_id.clone(),
        app_name: item.name.clone(),
        version: active.local_version.clone(),
        install_path,
        uninstall_command: active.scanned.uninstall_string.clone(),
        installed_at: active.scanned.installed_at,
        install_method,
        package_name,
    }
}

trait SourceKindStrExt {
    fn to_method_str(self) -> &'static str;
}
impl SourceKindStrExt for SourceKind {
    fn to_method_str(self) -> &'static str {
        match self {
            Self::Registry => "registry",
            Self::Scoop => "scoop",
            Self::Shortcut => "shortcut",
            Self::Desktop => "desktop",
            Self::Appimage => "appimage",
            Self::MacosApp => "macos_app",
            Self::PortableDir => "portable_dir",
            Self::CustomDir => "custom_dir",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }
}

pub fn source_kind_i18n_key(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Registry => "import_modal.sources.registry",
        SourceKind::Scoop => "import_modal.sources.scoop",
        SourceKind::Shortcut => "import_modal.sources.shortcut",
        SourceKind::Desktop => "import_modal.sources.desktop",
        SourceKind::Appimage => "import_modal.sources.appimage",
        SourceKind::MacosApp => "import_modal.sources.macos_app",
        SourceKind::PortableDir => "import_modal.sources.portable_dir",
        SourceKind::CustomDir => "import_modal.sources.custom_dir",
        SourceKind::Npm => "import_modal.sources.npm",
        SourceKind::Pnpm => "import_modal.sources.pnpm",
        SourceKind::Yarn => "import_modal.sources.yarn",
        SourceKind::Bun => "import_modal.sources.bun",
    }
}

pub fn match_reason_i18n_key(reason: MatchReason) -> &'static str {
    match reason {
        MatchReason::ExactName => "import_modal.reasons.exact_name",
        MatchReason::PrefixName => "import_modal.reasons.prefix_name",
        MatchReason::Alias => "import_modal.reasons.alias",
        MatchReason::Executable => "import_modal.reasons.executable",
        MatchReason::BundleId => "import_modal.reasons.bundle_id",
        MatchReason::InstallDir => "import_modal.reasons.install_dir",
        MatchReason::Publisher => "import_modal.reasons.publisher",
        MatchReason::Version => "import_modal.reasons.version",
        MatchReason::RepositoryCoord => "import_modal.reasons.repository_coord",
        MatchReason::PortableDirId => "import_modal.reasons.portable_dir_id",
    }
}

/// 本机检测名与收录名不同（忽略大小写与首尾空白）时返回本机名。
pub fn detected_name_of<'a>(
    candidate: &'a MatchedSourceCandidate,
    catalog_name: &str,
) -> Option<&'a str> {
    let local = candidate.scanned.display_name.trim();
    if local.is_empty() || local.eq_ignore_ascii_case(catalog_name.trim()) {
        None
    } else {
        Some(local)
    }
}

/// 从扫描结果中提取默认勾选集合（高置信度条目）。
pub fn default_selected_ids(matches: &[AppMatchResult]) -> BTreeSet<String> {
    matches
        .iter()
        .filter(|item| is_high_confidence(item))
        .map(|item| item.catalog_id.clone())
        .collect()
}

/// 按当前选中集合与每条激活候选生成批量导入请求。
pub fn build_import_requests(
    matches: &[AppMatchResult],
    selected_ids: &BTreeSet<String>,
    selected_source_by_id: &HashMap<String, usize>,
) -> Vec<ImportAppRequest> {
    matches
        .iter()
        .filter(|m| selected_ids.contains(&m.catalog_id))
        .map(|m| {
            let idx = selected_source_by_id.get(&m.catalog_id).copied();
            let (_, _, active) = active_candidate_of(m, idx);
            import_request_of(m, &active)
        })
        .collect()
}

pub struct AppImportModal {
    app_store: Entity<AppStore>,
    scan_seq: u64,
    is_loading: bool,
    matches: Vec<AppMatchResult>,
    selected_ids: BTreeSet<String>,
    selected_source_by_id: HashMap<String, usize>,
    custom_dirs: Vec<CustomScanDirEntry>,
    is_scope_expanded: bool,
    path_error: Option<String>,
    is_saving_paths: bool,
    is_importing: bool,
    error: Option<String>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for AppImportModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppImportModal {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let subs = app_store
            .read(cx)
            .icon_store()
            .map(|icon_store| cx.observe(&icon_store, |_, _, cx| cx.notify()))
            .into_iter()
            .collect();
        let mut modal = Self {
            app_store,
            scan_seq: 0,
            is_loading: false,
            matches: Vec::new(),
            selected_ids: BTreeSet::new(),
            selected_source_by_id: HashMap::new(),
            custom_dirs: Vec::new(),
            is_scope_expanded: false,
            path_error: None,
            is_saving_paths: false,
            is_importing: false,
            error: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.reload_custom_dirs(cx);
        modal.run_scan(cx);
        modal
    }

    pub fn is_importing(&self) -> bool {
        self.is_importing
    }

    pub fn reload_custom_dirs(&mut self, cx: &mut Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(entries) = global.core.scanner().list_custom_scan_dirs() {
                self.custom_dirs = entries;
            }
        }
    }

    pub fn run_scan(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.scan_seq += 1;
        let seq = self.scan_seq;
        self.is_loading = true;
        self.error = None;
        cx.notify();

        spawn_core(
            cx,
            async move { core.scanner().scan_and_match_local_apps().await },
            move |this, res, cx| {
                if this.scan_seq != seq {
                    return;
                }
                this.is_loading = false;
                match res {
                    Ok(results) => {
                        this.apply_scan_results(results, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    /// 注入扫描结果并重置勾选为高置信默认值（供异步结果与无头单测共用）。
    pub fn apply_scan_results(&mut self, results: Vec<AppMatchResult>, cx: &mut Context<Self>) {
        self.selected_ids = default_selected_ids(&results);
        self.selected_source_by_id.clear();
        self.matches = results;
        self.is_loading = false;
        self.error = None;
        cx.notify();
    }

    pub fn toggle_select(&mut self, catalog_id: &str, cx: &mut Context<Self>) {
        if self.selected_ids.contains(catalog_id) {
            self.selected_ids.remove(catalog_id);
        } else {
            self.selected_ids.insert(catalog_id.to_string());
        }
        cx.notify();
    }

    pub fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        if !self.matches.is_empty() && self.selected_ids.len() == self.matches.len() {
            self.selected_ids.clear();
        } else {
            self.selected_ids = self.matches.iter().map(|m| m.catalog_id.clone()).collect();
        }
        cx.notify();
    }

    pub fn select_high_confidence_only(&mut self, cx: &mut Context<Self>) {
        self.selected_ids = default_selected_ids(&self.matches);
        cx.notify();
    }

    pub fn select_source(&mut self, catalog_id: &str, index: usize, cx: &mut Context<Self>) {
        self.selected_source_by_id
            .insert(catalog_id.to_string(), index);
        cx.notify();
    }

    pub fn pick_add_custom_dir(&mut self, cx: &mut Context<Self>) {
        if self.is_loading || self.is_saving_paths || self.is_importing {
            return;
        }
        if self.custom_dirs.len() >= MAX_CUSTOM_SCAN_DIRS {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            if let Some(dir) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| {
                    this.is_scope_expanded = true;
                    let mut next: Vec<PathBuf> = this
                        .custom_dirs
                        .iter()
                        .map(|d| PathBuf::from(&d.path))
                        .collect();
                    if !next.contains(&dir) {
                        next.push(dir);
                        this.save_custom_dirs(next, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn remove_custom_dir(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.is_saving_paths || self.is_loading || self.is_importing {
            return;
        }
        let next: Vec<PathBuf> = self
            .custom_dirs
            .iter()
            .filter(|d| d.path != path)
            .map(|d| PathBuf::from(&d.path))
            .collect();
        self.save_custom_dirs(next, cx);
    }

    fn save_custom_dirs(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.is_saving_paths = true;
        self.path_error = None;
        cx.notify();
        spawn_core(
            cx,
            async move { core.scanner().save_custom_scan_dirs(&dirs) },
            |this, res, cx| {
                this.is_saving_paths = false;
                match res {
                    Ok(entries) => {
                        this.custom_dirs = entries;
                        this.run_scan(cx);
                    }
                    Err(err) => {
                        this.path_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn open_custom_scan_settings(&mut self, cx: &mut Context<Self>) {
        if self.is_importing {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
            s.navigate(ViewType::Settings, cx);
        });
    }

    pub fn start_import(&mut self, cx: &mut Context<Self>) {
        if self.is_importing || self.is_loading || self.selected_ids.is_empty() {
            return;
        }
        let requests = build_import_requests(
            &self.matches,
            &self.selected_ids,
            &self.selected_source_by_id,
        );
        if requests.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.is_importing = true;
        self.error = None;
        cx.notify();

        spawn_core(
            cx,
            async move { core.scanner().import_matched_apps(requests).await },
            |this, res, cx| {
                this.is_importing = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(imported_count) => {
                        this.app_store.update(cx, |s, cx| {
                            s.refresh_installed_apps(cx);
                            s.refresh_cached_updates(cx);
                            if imported_count > 0 {
                                let count_s = imported_count.to_string();
                                s.emit_toast(
                                    t_args(
                                        locale,
                                        "toast.batch_import_success",
                                        &[("count", count_s.as_str())],
                                    ),
                                    NoticeTone::Success,
                                    cx,
                                );
                            }
                            s.close_top_modal(cx);
                        });
                    }
                    Err(err) => {
                        let err_s = err.to_string();
                        this.error = Some(t_args(
                            locale,
                            "import_modal.import_failed",
                            &[("error", err_s.as_str())],
                        ));
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_importing {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}

impl Render for AppImportModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_store = self.app_store.read(cx).icon_store();
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::ScanLine)
                                    .size(px(18.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.lg)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t(locale, "import_modal.title")),
                            ),
                    )
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.sm)
                            .child(t(locale, "import_modal.description")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Button::new("import-rescan-btn")
                            .secondary()
                            .xsmall()
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                            .tooltip(SharedString::from(t(
                                locale,
                                if self.is_loading {
                                    "import_modal.scanning"
                                } else {
                                    "modal_copy.rescan"
                                },
                            )))
                            .disabled(self.is_loading || self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_scan(cx);
                            })),
                    )
                    .child(
                        Button::new("import-close-btn")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .disabled(self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let scope_bar = v_flex()
            .w_full()
            .px(px(24.0))
            .py(px(8.0))
            .gap(px(8.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_canvas)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .id("import-scope-toggle")
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.text_secondary)
                            .hover(|s| s.text_color(palette.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_scope_expanded = !this.is_scope_expanded;
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if self.is_scope_expanded {
                                    YeziIcon::ChevronDown
                                } else {
                                    YeziIcon::ChevronRight
                                })
                                .size(px(13.0)),
                            )
                            .child(t(locale, "import_modal.scan_scope_title"))
                            .child(CountBadge::new(self.custom_dirs.len()).hide_zero(true)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("import-open-settings-dirs")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::Settings).size(px(12.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        "settings.custom_scan_dirs",
                                    )))
                                    .disabled(self.is_importing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_custom_scan_settings(cx);
                                    })),
                            )
                            .child(
                                Button::new("import-add-custom-dir")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::FolderPlus).size(px(12.0)))
                                    .label(SharedString::from(t(locale, "custom_scan_dirs.add")))
                                    .disabled(
                                        self.is_loading
                                            || self.is_saving_paths
                                            || self.is_importing,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_add_custom_dir(cx);
                                    })),
                            ),
                    ),
            )
            .when(
                self.is_scope_expanded || self.path_error.is_some(),
                |this| {
                    this.child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "import_modal.scan_scope_builtin")),
                            )
                            .when_some(self.path_error.clone(), |col, err| {
                                col.child(
                                    InlineNotice::new(NoticeTone::Error, err)
                                        .size(InlineNoticeSize::Xs),
                                )
                            })
                            .when(!self.custom_dirs.is_empty(), |col| {
                                let chips: Vec<AnyElement> = self
                                    .custom_dirs
                                    .iter()
                                    .enumerate()
                                    .map(|(ix, entry)| {
                                        let path = entry.path.clone();
                                        h_flex()
                                            .id(("import-custom-dir-chip", ix))
                                            .items_center()
                                            .gap(px(6.0))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(theme.radii.xs)
                                            .border_1()
                                            .border_color(palette.border_subtle)
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_secondary)
                                            .child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .child(path.clone()),
                                            )
                                            .when(!entry.exists, |chip| {
                                                chip.child(
                                                    div().text_color(palette.text_tertiary).child(
                                                        format!(
                                                            "· {}",
                                                            t(locale, "custom_scan_dirs.missing")
                                                        ),
                                                    ),
                                                )
                                            })
                                            .child(
                                                Button::new(("import-rm-dir", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .compact()
                                                    .icon(
                                                        Icon::new(YeziIcon::Trash2).size(px(11.0)),
                                                    )
                                                    .disabled(
                                                        self.is_saving_paths || self.is_loading,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.remove_custom_dir(&path, cx);
                                                        },
                                                    )),
                                            )
                                            .into_any_element()
                                    })
                                    .collect();
                                col.child(
                                    h_flex().w_full().flex_wrap().gap(px(6.0)).children(chips),
                                )
                            }),
                    )
                },
            );

        let show_toolbar = !self.is_loading && self.error.is_none() && !self.matches.is_empty();
        let all_selected =
            !self.matches.is_empty() && self.selected_ids.len() == self.matches.len();
        let high_count = self
            .matches
            .iter()
            .filter(|m| is_high_confidence(m))
            .count();

        let total_s = self.matches.len().to_string();
        let selected_s = self.selected_ids.len().to_string();
        let summary_text = t_args(
            locale,
            "import_modal.summary",
            &[
                ("total", total_s.as_str()),
                ("selected", selected_s.as_str()),
            ],
        );

        let batch_toolbar = if show_toolbar {
            Some(
                h_flex()
                    .w_full()
                    .px(px(24.0))
                    .py(px(10.0))
                    .bg(palette.bg_canvas)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                h_flex()
                                    .id("import-select-all-toggle")
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_select_all(cx);
                                    }))
                                    .child(render_checkbox(all_selected, theme))
                                    .child(
                                        div()
                                            .text_size(theme.typography.sm)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(t(locale, "import_modal.select_all")),
                                    ),
                            )
                            .when(high_count > 0 && high_count < self.matches.len(), |row| {
                                row.child(
                                    Button::new("import-select-high-btn")
                                        .ghost()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            "import_modal.confidence_high",
                                        )))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select_high_confidence_only(cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(summary_text),
                    ),
            )
        } else {
            None
        };

        let list_body = if self.is_loading {
            v_flex()
                .w_full()
                .py(px(36.0))
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(skeleton_box(px(40.0).into(), px(40.0).into(), cx))
                .child(
                    div()
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(t(locale, "import_modal.scanning")),
                )
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_tertiary)
                        .child(t(locale, "import_modal.comparing")),
                )
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            StatusBanner::new(NoticeTone::Error, err).into_any_element()
        } else if self.matches.is_empty() {
            EmptyState::new()
                .icon(YeziIcon::CheckCircle2)
                .title(t(locale, "import_modal.empty_title"))
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = self
                .matches
                .iter()
                .enumerate()
                .map(|(row_ix, item)| {
                    let catalog_id = item.catalog_id.clone();
                    let is_selected = self.selected_ids.contains(&catalog_id);
                    let selected_src = self.selected_source_by_id.get(&catalog_id).copied();
                    let (candidates, selected_idx, active) =
                        active_candidate_of(item, selected_src);

                    let rate_s = format!("{}", (active.confidence * 100.0).round() as i64);
                    let rate_label = t_args(
                        locale,
                        "import_modal.match_rate",
                        &[("rate", rate_s.as_str())],
                    );
                    let tier_tone = match active.confidence_tier {
                        ConfidenceTier::High => NoticeTone::Success,
                        ConfidenceTier::Medium => NoticeTone::Info,
                        ConfidenceTier::Low => NoticeTone::Warning,
                    };

                    let detected_name = detected_name_of(&active, &item.name).map(str::to_string);
                    let publisher = active
                        .scanned
                        .publisher
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let pkg_name = active.scanned.package_name.clone();
                    let reasons: Vec<MatchReason> = active
                        .match_reasons
                        .iter()
                        .copied()
                        .take(MAX_REASON_TAGS)
                        .collect();

                    let version_label = if active.local_version.trim().is_empty() {
                        t(locale, "import_modal.local_version_unknown").to_string()
                    } else {
                        let stripped = strip_version_prefix(&active.local_version);
                        t_args(
                            locale,
                            "import_modal.local_version",
                            &[("version", stripped)],
                        )
                    };
                    let repo_label = t_args(
                        locale,
                        "import_modal.catalog_repo",
                        &[("repo", item.catalog_id.as_str())],
                    );
                    let catalog_version_label =
                        (!item.catalog_version.trim().is_empty()).then(|| {
                            t_args(
                                locale,
                                "modal_copy.catalog_version",
                                &[("version", strip_version_prefix(&item.catalog_version))],
                            )
                        });

                    let path_row = active
                        .resolved_executable_path
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|p| {
                            (
                                YeziIcon::Terminal,
                                t_args(locale, "import_modal.executable", &[("path", p)]),
                            )
                        })
                        .or_else(|| {
                            active
                                .scanned
                                .install_location
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .map(|p| {
                                    (
                                        YeziIcon::Folder,
                                        t_args(locale, "import_modal.location", &[("path", p)]),
                                    )
                                })
                        });

                    let toggle_id = catalog_id.clone();

                    h_flex()
                        .id(("import-match-row", row_ix))
                        .w_full()
                        .p(px(14.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(if is_selected {
                            palette.brand_primary
                        } else {
                            palette.border_subtle
                        })
                        .bg(if is_selected {
                            palette.brand_subtle
                        } else {
                            palette.bg_card
                        })
                        .cursor_pointer()
                        .hover(|s| {
                            if is_selected {
                                s
                            } else {
                                s.bg(palette.bg_hover)
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_select(&toggle_id, cx);
                        }))
                        .child(render_checkbox(is_selected, theme))
                        .child({
                            let frame = AppIconFrame::new(item.name.clone())
                                .app_id(item.catalog_id.clone())
                                .icon_bg(item.icon_bg.clone())
                                .remote_url_hint(item.icon.clone())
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
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(item.name.clone()),
                                        )
                                        .child(StatusTag::new(rate_label).tone(tier_tone))
                                        .when_some(active.scanned.source_kind, |row, sk| {
                                            row.child(StatusTag::new(t(
                                                locale,
                                                source_kind_i18n_key(sk),
                                            )))
                                        })
                                        .when(candidates.len() > 1, |row| {
                                            let pills: Vec<AnyElement> = candidates
                                                .iter()
                                                .enumerate()
                                                .map(|(c_ix, cand)| {
                                                    let sk = cand
                                                        .scanned
                                                        .source_kind
                                                        .unwrap_or(SourceKind::Registry);
                                                    let base_label =
                                                        t(locale, source_kind_i18n_key(sk));
                                                    let label = if let Some(pkg) =
                                                        cand.scanned.package_name.as_deref()
                                                    {
                                                        format!("{base_label} · {pkg}")
                                                    } else {
                                                        base_label.to_string()
                                                    };
                                                    let cid = item.catalog_id.clone();
                                                    let active_cand = c_ix == selected_idx;
                                                    Button::new(("import-src", row_ix * 16 + c_ix))
                                                        .when(active_cand, |b| b.primary())
                                                        .when(!active_cand, |b| b.secondary())
                                                        .xsmall()
                                                        .compact()
                                                        .label(SharedString::from(label))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.select_source(&cid, c_ix, cx);
                                                            },
                                                        ))
                                                        .into_any_element()
                                                })
                                                .collect();
                                            row.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .children(pills),
                                            )
                                        })
                                        .when(
                                            active.confidence_tier == ConfidenceTier::Low,
                                            |row| {
                                                row.child(
                                                    div()
                                                        .text_size(theme.typography.xs)
                                                        .text_color(palette.status_warning)
                                                        .child(t(
                                                            locale,
                                                            "import_modal.low_confidence_hint",
                                                        )),
                                                )
                                            },
                                        ),
                                )
                                .when(
                                    detected_name.is_some()
                                        || pkg_name.is_some()
                                        || publisher.is_some()
                                        || !reasons.is_empty(),
                                    |col| {
                                        col.child(
                                            h_flex()
                                                .w_full()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(8.0))
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_secondary)
                                                .when_some(detected_name, |r, dn| {
                                                    r.child(t_args(
                                                        locale,
                                                        "import_modal.detected_name",
                                                        &[("name", dn.as_str())],
                                                    ))
                                                })
                                                .when_some(pkg_name, |r, pkg| {
                                                    r.child(
                                                        div()
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .text_color(palette.text_tertiary)
                                                            .child(t_args(
                                                                locale,
                                                                "import_modal.package_name",
                                                                &[("pkg", pkg.as_str())],
                                                            )),
                                                    )
                                                })
                                                .when_some(publisher, |r, p| {
                                                    r.child(
                                                        div()
                                                            .text_color(palette.text_tertiary)
                                                            .child(t_args(
                                                                locale,
                                                                "import_modal.detected_publisher",
                                                                &[("publisher", p.as_str())],
                                                            )),
                                                    )
                                                })
                                                .children(reasons.into_iter().map(|reason| {
                                                    StatusTag::new(t(
                                                        locale,
                                                        match_reason_i18n_key(reason),
                                                    ))
                                                })),
                                        )
                                    },
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .text_size(theme.typography.sm)
                                        .text_color(palette.text_secondary)
                                        .child(version_label)
                                        .when_some(catalog_version_label, |row, label| {
                                            row.child("·").child(label)
                                        })
                                        .child("·")
                                        .child(repo_label),
                                )
                                .when_some(path_row, |col, (icon, label)| {
                                    col.child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .font_family(theme.mono_font_family.clone())
                                            .child(Icon::new(icon).size(px(11.0)))
                                            .child(div().truncate().child(label)),
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .gap(px(10.0))
                .children(rows)
                .into_any_element()
        };

        let body = v_flex()
            .w_full()
            .child(scope_bar)
            .when_some(batch_toolbar, |col, bar| col.child(bar))
            .child(div().w_full().p(px(20.0)).child(list_body))
            .into_any_element();

        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(
                        Icon::new(YeziIcon::Info)
                            .size(px(13.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(div().truncate().child(t(locale, "import_modal.hint"))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("import-cancel-btn")
                            .secondary()
                            .label(SharedString::from(t(locale, "import_modal.cancel")))
                            .disabled(self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    )
                    .child(
                        Button::new("import-confirm-btn")
                            .primary()
                            .label(SharedString::from(if self.is_importing {
                                t(locale, "import_modal.importing")
                            } else {
                                t(locale, "import_modal.import_btn")
                            }))
                            .disabled(
                                self.selected_ids.is_empty()
                                    || self.is_importing
                                    || self.is_loading,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_import(cx);
                            })),
                    ),
            )
            .into_any_element();

        ModalShell::new("yezi-app-import-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(740.0))
            .max_height(Some(px(700.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

fn render_checkbox(checked: bool, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .w(px(16.0))
        .h(px(16.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.radii.xs)
        .border_1()
        .border_color(if checked {
            palette.brand_primary
        } else {
            palette.border_default
        })
        .bg(if checked {
            palette.brand_primary
        } else {
            palette.bg_input
        })
        .when(checked, |b| {
            b.child(
                Icon::new(YeziIcon::Check)
                    .size(px(11.0))
                    .text_color(palette.btn_primary_text),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::scanner::ScannedRawApp;

    fn sample_candidate(
        kind: SourceKind,
        confidence: f32,
        pkg: Option<&str>,
        exe: Option<&str>,
        loc: Option<&str>,
    ) -> MatchedSourceCandidate {
        MatchedSourceCandidate {
            scanned: ScannedRawApp {
                display_name: "Demo App".to_string(),
                display_version: "1.2.3".to_string(),
                publisher: Some("Acme".to_string()),
                install_location: loc.map(str::to_string),
                display_icon: None,
                uninstall_string: None,
                installed_at: Some(1_700_000_000),
                registry_key: None,
                source_kind: Some(kind),
                repository_url: None,
                package_name: pkg.map(str::to_string),
                cli_command: None,
            },
            local_version: "1.2.3".to_string(),
            confidence,
            confidence_tier: ConfidenceTier::from_score(confidence),
            resolved_executable_path: exe.map(str::to_string),
            match_reasons: vec![MatchReason::ExactName, MatchReason::Executable],
        }
    }

    fn sample_match(
        id: &str,
        confidence: f32,
        primary: MatchedSourceCandidate,
        alternatives: Vec<MatchedSourceCandidate>,
    ) -> AppMatchResult {
        AppMatchResult {
            scanned: primary.scanned,
            catalog_id: id.to_string(),
            name: id.to_string(),
            owner: "acme".to_string(),
            repo: id.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "desc".to_string(),
            local_version: primary.local_version,
            catalog_version: "1.3.0".to_string(),
            confidence,
            confidence_tier: ConfidenceTier::from_score(confidence),
            resolved_executable_path: primary.resolved_executable_path,
            match_reasons: primary.match_reasons,
            alternative_sources: alternatives,
        }
    }

    #[gpui::test]
    fn app_import_defaults_to_high_confidence_and_switches_alternative_sources(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            crate::modals::init_keybindings(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            AppStore::init(cx)
        });

        let high = sample_match(
            "acme/cli-tool",
            0.85,
            sample_candidate(
                SourceKind::Registry,
                0.85,
                None,
                Some("C:/Program Files/CliTool/cli.exe"),
                Some("C:/Program Files/CliTool"),
            ),
            vec![
                sample_candidate(
                    SourceKind::Npm,
                    0.72,
                    Some("@acme/cli"),
                    None,
                    Some("C:/Users/me/npm/node_modules/@acme/cli"),
                ),
                sample_candidate(
                    SourceKind::PortableDir,
                    0.65,
                    None,
                    Some("D:/Portable/cli.exe"),
                    Some("D:/Portable"),
                ),
            ],
        );
        let medium = sample_match(
            "acme/mid-tool",
            0.60,
            sample_candidate(SourceKind::Scoop, 0.60, None, None, Some("C:/scoop/mid")),
            vec![],
        );
        let low = sample_match(
            "acme/low-tool",
            0.48,
            sample_candidate(SourceKind::Shortcut, 0.48, None, None, None),
            vec![],
        );

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| AppImportModal::new(st, cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        vcx.update(|_window, cx| {
            modal.update(cx, |m, cx| {
                m.apply_scan_results(vec![high, medium, low], cx);
                // 默认仅勾选 high 置信度条目（0.85），不自动勾选 medium / low
                assert_eq!(m.selected_ids.len(), 1);
                assert!(m.selected_ids.contains("acme/cli-tool"));

                // 切换至索引 1（Npm 备选来源）并验证生成的 ImportAppRequest
                m.select_source("acme/cli-tool", 1, cx);
                let reqs =
                    build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
                assert_eq!(reqs.len(), 1);
                assert_eq!(reqs[0].install_method.as_deref(), Some("npm"));
                assert_eq!(reqs[0].package_name.as_deref(), Some("@acme/cli"));
                assert_eq!(
                    reqs[0].install_path.as_deref(),
                    Some("C:/Users/me/npm/node_modules/@acme/cli")
                );

                // 切换至索引 2（PortableDir 备选来源）并验证 install_method = portable_zip
                m.select_source("acme/cli-tool", 2, cx);
                let reqs2 =
                    build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
                assert_eq!(reqs2[0].install_method.as_deref(), Some("portable_zip"));
                assert_eq!(reqs2[0].package_name, None);
                assert_eq!(
                    reqs2[0].install_path.as_deref(),
                    Some("D:/Portable/cli.exe")
                );
            });
        });
    }
}
