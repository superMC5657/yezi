use super::draft_model::make_blank_draft_item;
use super::*;
use crate::app_runtime::build_tokio_runtime;
use crate::modals::ModalHost;
use crate::stores::NavigationStore;
use crate::test_support::{wait_until, SELECT_ALL};
use gpui::{size, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

fn sample_entry(id: &str, status: &str, archived: bool, platforms: &[&str]) -> CustomAppEntry {
    let mut item = make_blank_draft_item();
    item.id = id.to_string();
    item.name = format!("App {id}");
    item.owner = "acme".to_string();
    item.repo = id.split('/').nth(1).unwrap_or("app").to_string();
    item.platforms = platforms.iter().map(|s| (*s).to_string()).collect();
    CustomAppEntry {
        can_delete_archive: false,
        version_token: "version".into(),
        id: id.to_string(),
        item,
        status: status.to_string(),
        pr_url: if status == "submitted" {
            Some("https://github.com/superMC5657/yezi-catalog/issues/1".to_string())
        } else {
            None
        },
        created_at: 100,
        updated_at: 100,
        archived,
    }
}

/// 收录页与弹窗宿主同处一个窗口，与主界面的叠放方式一致。
struct Page {
    view: Entity<PendingView>,
    host: Entity<ModalHost>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(self.view.clone())
            .child(div().absolute().inset_0().child(self.host.clone()))
    }
}

struct Fixture {
    store: Entity<AppStore>,
    view: Entity<PendingView>,
    window: VisualTestContext,
}

impl Fixture {
    fn open(entries: Vec<CustomAppEntry>, cx: &mut TestAppContext) -> Self {
        Self::open_with(cx, |cx| {
            let store = AppStore::init(cx);
            store.update(cx, |s, _| s.library.set_custom_app_entries(entries));
            store
        })
    }

    fn open_with(
        cx: &mut TestAppContext,
        init: impl FnOnce(&mut gpui::App) -> Entity<AppStore>,
    ) -> Self {
        let ((store, view), handle) =
            crate::window::test_window(cx, size(px(1280.), px(900.)), |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = init(cx);
                store.update(cx, |s, cx| {
                    s.navigation.current_view = ViewType::Pending;
                    s.reset_platform_filter(cx);
                });
                let view = cx.new(|cx| PendingView::new(store.clone(), window, cx));
                let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
                let page = cx.new(|_| Page {
                    view: view.clone(),
                    host,
                });
                ((store, view), Root::new(page, window, cx))
            });
        let window = VisualTestContext::from_window(handle.into(), cx);
        let mut fixture = Self {
            store,
            view,
            window,
        };
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        // 弹窗首帧之后才把焦点移到输入框，再画一帧才看得到。
        for _ in 0..2 {
            self.window.run_until_parked();
            self.window.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
        self.window.run_until_parked();
    }

    fn bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.window.debug_bounds(selector)
    }

    fn shown(&mut self, selector: &'static str) -> bool {
        self.bounds(selector).is_some()
    }

    #[track_caller]
    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"));
        self.window
            .simulate_click(bounds.center(), Modifiers::none());
        self.draw();
    }

    /// 点进输入框并换掉全部内容。
    #[track_caller]
    fn fill(&mut self, field: &'static str, text: &str) {
        let bounds = self
            .bounds(field)
            .unwrap_or_else(|| panic!("{field} is not on screen"));
        self.window
            .simulate_click(bounds.center(), Modifiers::none());
        self.window.simulate_keystrokes(SELECT_ALL);
        self.window.simulate_input(text);
        self.draw();
    }

    fn keys(&mut self, keys: &str) {
        self.window.simulate_keystrokes(keys);
        self.draw();
    }

    fn modal(&self) -> Option<OpenModal> {
        self.store
            .read_with(&self.window, |s, _| s.navigation.top_modal().cloned())
    }

    fn bucket(&self) -> PendingBucket {
        self.view.read_with(&self.window, |v, _| v.active_bucket())
    }

    fn select(&mut self, bucket: PendingBucket) {
        self.view
            .update(&mut self.window, |v, cx| v.select_bucket(bucket, cx));
        self.draw();
    }

    fn toast(&self) -> Option<(NoticeTone, String)> {
        self.store.read_with(&self.window, |s, cx| {
            let toast = s.toast_store()?.read(cx).current()?;
            Some((toast.tone, toast.text.to_string()))
        })
    }

    fn wait(&mut self, done: impl FnMut(&gpui::App) -> bool) {
        wait_until(&self.window, done);
        self.draw();
    }

    fn wait_for_modal(&mut self, expected: Option<OpenModal>) {
        let store = self.store.clone();
        self.wait(|cx| store.read(cx).navigation.top_modal() == expected.as_ref());
    }

    /// 等弹窗里出现操作结果。
    #[track_caller]
    fn wait_for_notice(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !self.shown("pending-dialog-notice") {
            assert!(std::time::Instant::now() < deadline, "no notice appeared");
            std::thread::sleep(Duration::from_millis(5));
            self.draw();
        }
    }

    /// 等正在进行的条目变更结束。
    fn wait_for_change(&mut self) {
        let store = self.store.clone();
        self.wait(|cx| store.read(cx).library.changing_custom_ids.is_empty());
    }
}

fn edit(id: &str, intro: DraftEditorIntro) -> OpenModal {
    let id = id.to_string();
    OpenModal::DraftEditor(DraftEditorTarget::Edit { id, intro })
}

fn test_core() -> (
    tempfile::TempDir,
    Arc<tokio::runtime::Runtime>,
    Arc<CoreRuntime>,
) {
    let dir = tempfile::tempdir().unwrap();
    let tokio = build_tokio_runtime().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
    (dir, tokio, core)
}

/// 在临时数据库上打开收录页，`acme/local` 是一条可以收录的草稿。
fn open_with_core(
    tokio: Arc<tokio::runtime::Runtime>,
    core: &Arc<CoreRuntime>,
    cx: &mut TestAppContext,
) -> Fixture {
    let mut item = sample_entry("acme/local", "draft", false, &["windows"]).item;
    item.name = "Original".into();
    item.description = "description".into();
    item.license = "MIT".into();
    item.homepage = Some("https://example.com".into());
    core.custom()
        .write_custom_draft(item, yezi_core::services::DraftWrite::Create)
        .unwrap();
    let entries = core.custom().list_custom_apps(true).unwrap();
    let core = Arc::clone(core);
    Fixture::open_with(cx, move |cx| {
        let store = AppStore::init(cx);
        YeziGlobal::init(cx, core, tokio);
        store.update(cx, |s, _| s.library.set_custom_app_entries(entries));
        store
    })
}

#[gpui::test]
fn pending_locks_survive_tab_changes_and_reserve_the_issue_dialog(cx: &mut TestAppContext) {
    let mut page = Fixture::open(
        vec![
            sample_entry("acme/d1", "draft", false, &["windows"]),
            sample_entry("acme/d2", "draft", false, &["windows"]),
            sample_entry("acme/c1", "collected", false, &["windows"]),
        ],
        cx,
    );
    page.store.update(&mut page.window, |store, cx| {
        store.library.changing_custom_ids.insert("acme/d1".into());
        cx.notify();
    });
    page.select(PendingBucket::ToSubmit);
    page.select(PendingBucket::Draft);
    page.click("pending-item-acme/d1");
    assert_eq!(page.modal(), None);
    page.click("pending-item-acme/d2");
    assert_eq!(page.modal(), Some(edit("acme/d2", DraftEditorIntro::None)));
    page.keys("escape");
    page.view.update(&mut page.window, |view, cx| {
        view.submitting = true;
        cx.notify();
    });
    page.select(PendingBucket::ToSubmit);
    page.click("pending-item-acme/c1");
    page.click("pending-new-draft");
    assert_eq!(page.modal(), None);
    page.view.update(&mut page.window, |view, cx| {
        assert!(view.is_entry_busy("acme/c1", cx));
        view.run_action(RowAction::Link, "acme/c1", cx);
        assert!(!view.app_store.read(cx).navigation.has_open_modal());
        view.submitting = false;
        view.run_action(RowAction::Link, "acme/c1", cx);
    });
    assert_eq!(
        page.modal(),
        Some(OpenModal::IssueLink {
            app_id: "acme/c1".into()
        })
    );
}

#[gpui::test]
fn rows_open_the_editor_or_the_detail_and_confirm_in_place(cx: &mut TestAppContext) {
    let mut page = Fixture::open(
        vec![
            sample_entry("acme/d1", "draft", false, &["windows"]),
            sample_entry("acme/c1", "collected", false, &["windows"]),
            sample_entry("acme/s1", "submitted", false, &["windows"]),
            sample_entry("acme/a1", "submitted", true, &["windows"]),
        ],
        cx,
    );
    // 列表占满整列，大窗口里动作仍在行尾。
    for width in [796., 1280., 1840.] {
        page.window.simulate_resize(size(px(width), px(900.)));
        page.draw();
        let row = page.bounds("pending-item-acme/d1").unwrap();
        let action = page.bounds("pending-primary-acme/d1").unwrap();
        assert_eq!(row.size.width, px(width));
        assert!(row.right() - action.right() < px(60.));
    }

    // 草稿：点击整行编辑；直接收录没通过校验时打开同一个弹窗并标出问题。
    page.click("pending-item-acme/d1");
    assert_eq!(page.modal(), Some(edit("acme/d1", DraftEditorIntro::None)));
    assert!(!page.shown("error:pending.fields.description"));
    page.keys("escape");
    assert_eq!(page.modal(), None);
    page.click("pending-primary-acme/d1");
    assert_eq!(
        page.modal(),
        Some(edit("acme/d1", DraftEditorIntro::FixErrors))
    );
    assert!(page.shown("error:pending.fields.description"));
    page.window.simulate_input("typed");
    page.draw();
    assert!(!page.shown("error:pending.fields.description"));
    assert!(page.shown("error:pending.fields.license"));
    page.store
        .update(&mut page.window, |s, cx| s.close_top_modal(cx));
    page.draw();

    // 退回要点两次；第一次只在原位换成确认按钮，不会打开详情。
    page.select(PendingBucket::ToSubmit);
    for confirm in ["pending-confirm-cancel-acme/c1", "pending-confirm-acme/c1"] {
        page.click("pending-more-acme/c1");
        page.click("flyout-item-1");
        assert!(page.shown("pending-confirm-acme/c1") && !page.shown("pending-primary-acme/c1"));
        page.click(confirm);
        assert!(!page.shown("pending-confirm-acme/c1") && page.shown("pending-primary-acme/c1"));
        assert_eq!(page.modal(), None);
    }
    page.click("pending-more-acme/c1");
    page.click("flyout-item-0");
    let app_id = "acme/c1".to_string();
    assert_eq!(page.modal(), Some(OpenModal::IssueLink { app_id }));
    page.keys("escape");

    page.select(PendingBucket::Submitted);
    page.click("pending-item-acme/s1");
    assert!(
        matches!(page.modal(), Some(OpenModal::AppDetail { app_id, .. }) if app_id == "acme/s1")
    );
    page.keys("escape");

    // 复制为新草稿：带上内容，仓库要重新填。
    page.select(PendingBucket::Archived);
    page.click("pending-more-acme/a1");
    page.click("flyout-item-0");
    assert!(page.shown("field:pending.fields.coords"));
    assert!(!page.shown("pending-collect-local") && !page.shown("pending-delete-draft"));
    page.keys("escape");

    // 全部清空后只剩空状态里的一个新建入口。
    assert!(page.shown("pending-new-draft"));
    page.store.update(&mut page.window, |s, cx| {
        s.library.set_custom_app_entries(Vec::new());
        cx.notify();
    });
    page.draw();
    assert!(!page.shown("pending-new-draft"));
    page.click("pending-empty-new-draft");
    assert_eq!(page.modal(), Some(OpenModal::DraftRepo));
}

#[gpui::test]
fn unfinished_identifiers_guard_closing_and_block_writes_until_corrected(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut page = open_with_core(tokio, &core, cx);
    page.window.simulate_resize(size(px(1280.), px(1350.)));
    page.draw();
    page.click("pending-item-acme/local");
    page.click("pending-toggle-sec-c");
    let field = "input:pending.fields.identifiers";
    for partial in ["linux", "linux:tool"] {
        page.fill(field, partial);
        page.keys("escape");
        assert!(page.shown("pending-dialog-notice"));
        assert!(page.shown(field));
    }
    page.click("pending-toggle-sec-c");
    page.fill("input:pending.fields.name", "Edited");
    for action in ["pending-save-draft", "pending-collect-local"] {
        page.click(action);
        assert!(page.shown("error:pending.fields.identifiers"));
        assert!(page.shown(field));
        let entry = core.custom().list_custom_apps(true).unwrap().remove(0);
        assert_eq!(entry.status, "draft");
        assert_eq!(entry.item.name, "Original");
    }
    page.fill(field, "Linux=Tool");
    assert!(!page.shown("error:pending.fields.identifiers"));
    page.click("pending-save-draft");
    page.wait_for_modal(None);
    let saved = core.custom().list_custom_apps(true).unwrap().remove(0);
    assert_eq!(saved.item.name, "Edited");
    assert_eq!(saved.item.identifiers["linux"], ["Tool"]);
}

#[gpui::test]
fn submitted_delete_requires_fresh_confirmation_after_version_conflict(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut page = open_with_core(tokio, &core, cx);
    let id = "acme/local";
    core.custom().collect_local_app(id).unwrap();
    let submit = |issue: u8| {
        core.custom()
            .mark_submitted(
                id,
                &format!("https://github.com/superMC5657/yezi-catalog/issues/{issue}"),
            )
            .unwrap()
    };
    let first = submit(1);
    page.store.update(&mut page.window, |s, cx| {
        s.library.set_custom_app_entries(vec![first]);
        cx.notify();
    });
    page.select(PendingBucket::Submitted);
    let confirm = |page: &mut Fixture| {
        page.view.update(&mut page.window, |v, cx| {
            let row = v.find_entry(id, cx).unwrap();
            v.choose_action(RowAction::Delete, id, &row.version_token, cx);
        });
        page.draw();
        page.click("pending-confirm-acme/local");
        page.wait_for_change();
    };
    core.custom().withdraw_submitted(id).unwrap();
    let replacement = submit(2);
    confirm(&mut page);
    let store = page.store.clone();
    page.wait(|cx| {
        store
            .read(cx)
            .library
            .custom_app_entries
            .as_ref()
            .is_some_and(|rows| {
                rows.iter()
                    .any(|row| row.id == id && row.version_token == replacement.version_token)
            })
    });
    assert_eq!(core.custom().list_custom_apps(true).unwrap().len(), 1);
    assert!(!page.shown("pending-confirm-acme/local"));
    assert_eq!(
        page.toast().unwrap().1,
        t(Locale::EnUs, "pending.entry_changed")
    );
    confirm(&mut page);
    assert!(core.custom().list_custom_apps(true).unwrap().is_empty());
}

#[gpui::test]
fn old_editor_cannot_modify_recreated_draft(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut page = open_with_core(tokio, &core, cx);
    let stored = || core.custom().list_custom_apps(true).unwrap().remove(0);
    page.click("pending-item-acme/local");
    let old = stored();
    assert!(core
        .custom()
        .delete_custom_app(&old.id, &old.version_token)
        .unwrap());
    let mut item = old.item;
    item.name = "Replacement".into();
    let next = core
        .custom()
        .write_custom_draft(item, yezi_core::services::DraftWrite::Create)
        .unwrap();
    page.store.update(&mut page.window, |store, cx| {
        store.library.set_custom_app_entries(vec![next]);
        cx.notify();
    });
    page.fill("input:pending.fields.name", "Stale");
    page.click("pending-save-draft");
    page.wait_for_notice();
    assert_eq!(stored().item.name, "Replacement");
    page.fill("input:pending.fields.name", "Stale again");
    page.click("pending-delete-draft");
    page.click("pending-delete-draft");
    page.wait_for_change();
    page.wait_for_notice();
    assert_eq!(stored().item.name, "Replacement");
}

#[gpui::test]
fn draft_editor_guards_unsaved_changes_and_stays_open_on_failure(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut page = open_with_core(tokio, &core, cx);
    let sql = |query: &str| {
        core.state.db().unwrap().exec_write(query, []).unwrap();
    };
    let stored = || core.custom().list_custom_apps(true).unwrap().remove(0);
    let row = "pending-item-acme/local";
    let editor = edit("acme/local", DraftEditorIntro::None);

    // 第一次关闭只提醒，继续编辑后重新提醒，再次关闭才放弃。
    page.click(row);
    page.fill("input:pending.fields.name", "Discarded");
    page.keys("escape");
    page.fill("input:pending.fields.name", "Discarded again");
    page.keys("escape");
    assert_eq!(page.modal(), Some(editor.clone()));
    page.keys("escape");
    assert_eq!(page.modal(), None);
    assert_eq!(stored().item.name, "Original");

    // 保存失败留在弹窗里，不弹轻提示；成功后关闭并告知。
    sql("CREATE TRIGGER refuse_save BEFORE UPDATE ON custom_apps BEGIN SELECT RAISE(ABORT, 'storage offline'); END");
    page.click(row);
    page.fill("input:pending.fields.name", "Edited");
    page.click("pending-save-draft");
    page.wait_for_notice();
    assert_eq!(page.modal(), Some(editor.clone()));
    assert_eq!(page.toast(), None);
    assert_eq!(stored().item.name, "Original");
    sql("DROP TRIGGER refuse_save");
    page.click("pending-save-draft");
    page.wait_for_modal(None);
    assert_eq!(page.toast().unwrap().0, NoticeTone::Success);
    assert_eq!(stored().item.name, "Edited");

    // 没通过收录校验时什么都不写入。
    page.click(row);
    page.fill("input:pending.fields.homepage", "HTTPS://example.com");
    page.click("pending-collect-local");
    assert!(page.shown("error:pending.fields.homepage"));
    page.fill("input:pending.fields.homepage", "https://example.com/new");

    // 有改动时先保存再收录；收录失败后草稿已保存，再次关闭不需要确认。
    sql("CREATE TRIGGER refuse_collect BEFORE UPDATE OF status ON custom_apps WHEN NEW.status = 'collected' BEGIN SELECT RAISE(ABORT, 'cannot collect'); END");
    page.click("pending-collect-local");
    page.wait_for_notice();
    assert_eq!(page.modal(), Some(editor));
    let saved = stored();
    assert_eq!(saved.status, "draft");
    assert_eq!(
        saved.item.homepage.as_deref(),
        Some("https://example.com/new")
    );
    page.keys("escape");
    assert_eq!(page.modal(), None);

    // 列表刷新失败不影响已经完成的收录，只在提示里说明。
    sql("DROP TRIGGER refuse_collect");
    sql("INSERT INTO custom_apps (id,payload_json,status,created_at,updated_at,archived) VALUES ('other/broken','bad','draft',1,1,0)");
    page.click("pending-primary-acme/local");
    page.wait_for_change();
    let (tone, text) = page.toast().unwrap();
    assert_eq!(tone, NoticeTone::Warning);
    assert!(text.contains("Collected locally") && text.contains("refresh"));
    let row = core.state.db().unwrap().get_custom_app("acme/local");
    assert_eq!(row.unwrap().unwrap().status, "collected");
    // 收录后停在当前标签页。
    assert_eq!(page.bucket(), PendingBucket::Draft);
    assert!(!page.shown("pending-item-acme/local"));
}

#[gpui::test]
fn repo_and_issue_dialogs_report_problems_inline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut page = open_with_core(tokio, &core, cx);
    core.custom().collect_local_app("acme/local").unwrap();
    page.store
        .update(&mut page.window, |s, cx| s.reload_custom_apps(cx));
    let store = page.store.clone();
    let status = |cx: &gpui::App| {
        let entries = store.read(cx).library.custom_app_entries.as_deref();
        let local = entries.unwrap().iter().find(|e| e.id == "acme/local");
        local.unwrap().status.clone()
    };
    page.wait(|cx| status(cx) == "collected");
    page.select(PendingBucket::ToSubmit);

    // 打开后可以直接输入，回车提交；已有的仓库只在弹窗里提示。
    page.click("pending-new-draft");
    page.window.simulate_input("acme/local");
    page.keys("enter");
    page.wait_for_notice();
    assert_eq!(page.modal(), Some(OpenModal::DraftRepo));
    assert_eq!(page.toast(), None);
    // 手动填写会带上已经识别出的仓库，直接就能保存。
    page.fill("input:pending.fields.coords", "github.com/Acme/Manual");
    assert!(!page.shown("pending-dialog-notice"));
    page.click("pending-repo-manual");
    let target = DraftEditorTarget::Blank {
        owner: "Acme".into(),
        repo: "Manual".into(),
    };
    assert_eq!(page.modal(), Some(OpenModal::DraftEditor(target)));
    page.click("pending-save-draft");
    page.wait_for_modal(None);
    // 新建的草稿在「草稿」里，页面切过去。
    assert_eq!(page.bucket(), PendingBucket::Draft);
    assert!(page.shown("pending-item-acme/manual"));
    let manual = core
        .state
        .db()
        .unwrap()
        .get_custom_app("acme/manual")
        .unwrap()
        .unwrap();
    assert_eq!(manual.item.owner, "Acme");
    assert_eq!(manual.item.repo, "Manual");

    // Issue 链接要以 https:// 开头；填好后转入「提交」，页面停在原处。
    page.select(PendingBucket::ToSubmit);
    page.click("pending-more-acme/local");
    page.click("flyout-item-0");
    page.window.simulate_input("github.com/acme/1");
    page.keys("enter");
    assert!(page.shown("pending-dialog-notice"));
    assert_eq!(status(&page.window.app.borrow()), "collected");
    page.fill("input:pending.issue_link", "https://github.com/acme/1");
    page.click("pending-mark-submitted");
    page.wait_for_modal(None);
    assert_eq!(page.toast().unwrap().0, NoticeTone::Success);
    assert_eq!(page.bucket(), PendingBucket::ToSubmit);
    let saved = core.custom().list_custom_apps(true).unwrap();
    let saved = saved.iter().find(|e| e.id == "acme/local").unwrap();
    assert_eq!(saved.pr_url.as_deref(), Some("https://github.com/acme/1"));
    assert_eq!(saved.status, "submitted");
}

#[gpui::test]
fn initial_bucket_waits_for_loaded_entries_before_locking(cx: &mut TestAppContext) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    store.update(cx, |s, cx| {
        s.navigation.current_view = ViewType::Pending;
        cx.notify();
    });
    let window = cx.add_window(|window, cx| PendingView::new(store.clone(), window, cx));
    let view = window.root(cx).unwrap();
    view.read_with(cx, |v, _| {
        assert!(!v.initial_bucket_picked);
        assert_eq!(v.active_bucket(), PendingBucket::Draft);
    });

    store.update(cx, |s, cx| {
        s.library.set_custom_app_entries(vec![sample_entry(
            "acme/c1",
            "collected",
            false,
            &["windows"],
        )]);
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.initial_bucket_picked);
        assert_eq!(v.active_bucket(), PendingBucket::ToSubmit);
    });
}

#[gpui::test]
fn pending_tab_counts_match_buckets_and_sidebar_pending_count(cx: &mut TestAppContext) {
    let store = cx.new(|cx| AppStore::new(cx));
    let entries = vec![
        sample_entry("acme/d1", "draft", false, &["windows"]),
        sample_entry("acme/c1", "collected", false, &["windows", "linux"]),
        sample_entry("acme/s1", "submitted", false, &["windows"]),
        sample_entry("acme/a1", "submitted", true, &["windows"]),
    ];

    store.update(cx, |s, cx| {
        s.library.set_custom_app_entries(entries.clone());
        s.navigation = NavigationStore::new();
        s.navigation.current_view = ViewType::Pending;
        cx.notify();
    });

    store.read_with(cx, |s, _| {
        let buckets = partition_pending_entries(&entries, &s.platform_filter.selected_platforms);
        assert_eq!(buckets.draft.len(), buckets.filtered_counts.draft);
        assert_eq!(buckets.to_submit.len(), buckets.filtered_counts.to_submit);
        assert_eq!(buckets.submitted.len(), buckets.filtered_counts.submitted);
        assert_eq!(buckets.archived.len(), buckets.filtered_counts.archived);
        assert_eq!(
            buckets.filtered_counts.unarchived_total(),
            s.sidebar_pending_count()
        );
    });
}

#[gpui::test]
fn split_draft_field_reports_invalid_coordinates_and_submission_keeps_source_id(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let (_dir, tokio, core) = test_core();
    let mut item: yezi_core::github::models::CatalogItem = serde_json::from_str(include_str!(
        "../../../../../tests/fixtures/split_release.json"
    ))
    .unwrap();
    let id = "yetone/cumora";
    let target = "yetone/cumora-releases";
    let server = tokio.block_on(core.custom().serve_draft_releases(id, target, "v0.21.1"));
    item.release_repo = None;
    item.default_version = "v0".into();
    item.aliases = (0..18)
        .map(|n| format!("{}{}", "跨平台桌面应用".repeat(6), n))
        .collect();
    core.custom()
        .write_custom_draft(item, yezi_core::services::DraftWrite::Create)
        .unwrap();
    let mut page = open_with_core(tokio, &core, cx);
    page.window.simulate_resize(size(px(1280.), px(1350.)));
    page.draw();
    page.click("pending-item-yetone/cumora");
    page.fill("input:pending.fields.release_repo", "other/..");
    page.click("pending-save-draft");
    assert!(page.shown("error:pending.fields.release_repo"));
    for (text, expected, version) in [(target, Some(target), "v0.21.1"), (" ", None, "v1-source")] {
        page.fill("input:pending.fields.release_repo", text);
        page.click("pending-save-draft");
        page.wait_for_modal(None);
        let saved = core
            .custom()
            .list_custom_apps(false)
            .unwrap()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap();
        assert_eq!(saved.item.release_repo.as_deref(), expected);
        assert_eq!(saved.item.default_version, version);
        page.click("pending-item-yetone/cumora");
    }
    page.fill("input:pending.fields.release_repo", target);
    page.click("pending-collect-local");
    page.wait_for_modal(None);
    assert_eq!(server.hits(), 3);
    let payload = core.custom().get_custom_app_pr_payload(id).unwrap();
    let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(value["id"], id);
    assert_eq!(value["release_repo"], "yetone/cumora-releases");
    let url = core.custom().get_custom_app_pr_url(id).unwrap();
    assert!(url.contains("cumora-releases") && url.len() > 8000);
    let mut copied = String::new();
    let result = run_submit_prefill_with_effects(
        Locale::EnUs,
        &url,
        Some(&payload),
        |text| {
            copied = text.to_owned();
            Ok(())
        },
        |actual| {
            assert_eq!(actual, url);
            Ok(())
        },
    );
    assert!(result.opened_url);
    assert_eq!(copied, payload);
    if let Ok(dir) = std::env::var("YEZI_052_FIXTURE_DIR") {
        std::fs::write(std::path::Path::new(&dir).join("gpui.url"), url).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("gpui.copy"), copied).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("gpui.json"), payload).unwrap();
    }
}
