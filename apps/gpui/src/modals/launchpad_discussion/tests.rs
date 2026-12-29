use super::*;
use crate::modals::init_keybindings;
use crate::theme;
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::launchpad::LaunchpadDiscussionAuthor;
use yezi_core::oauth::OAuthUser;

#[gpui::test]
fn issue28_composer_preparation_reuses_same_draft(cx: &mut TestAppContext) {
    use crate::frame_trace as trace;
    let (modal, handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "alice".into(),
                    avatar_url: String::new(),
                    has_list_scope: false,
                    has_org_scope: true,
                    is_expired: false,
                })
            });
            let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
            let modal = cx.new(|cx| {
                LaunchpadDiscussionModal::new(
                    store,
                    source.downgrade(),
                    "org/lp".into(),
                    12,
                    Some("acme/demo".into()),
                    window,
                    cx,
                )
            });
            modal.update(cx, |m, cx| m.apply_detail(sample_discussion(false), cx));
            ((modal.clone(), source), Root::new(modal, window, cx))
        });
    let (modal, _source) = modal;
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(gpui::size(gpui::px(1050.), gpui::px(820.)));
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
    modal.update(&mut vcx, |m, cx| {
        m.draft_text = "> [!NOTE]\n> First **draft**".into();
        m.composer_preview = true;
        cx.notify();
    });
    for _ in 0..6 {
        draw(&mut vcx);
    }
    let same = trace::value("28.markdown.prepare");
    modal.update(&mut vcx, |m, cx| {
        m.draft_text.push_str("\nSecond line");
        cx.notify();
    });
    for _ in 0..3 {
        draw(&mut vcx);
    }
    let changed = trace::value("28.markdown.prepare") - same;
    eprintln!("28 discussion same_draft_draws=6 prep={same} edited_draws=3 prep={changed}");
    assert!(same > 0 && changed > 0);
    assert_eq!((same, changed), (1, 1));
}

pub(crate) fn sample_discussion(auth_required: bool) -> LaunchpadDiscussionDetail {
    LaunchpadDiscussionDetail {
        id: "D_1".into(),
        number: 12,
        title: "Show Demo".into(),
        body: "Hello **world**".into(),
        url: "https://github.com/org/lp/discussions/12".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        locked: false,
        closed: false,
        author: Some(LaunchpadDiscussionAuthor {
            login: "maker".into(),
            avatar_url: String::new(),
            html_url: "https://github.com/maker".into(),
        }),
        category_name: "Show".into(),
        upvote_count: 7,
        viewer_has_upvoted: false,
        viewer_can_upvote: !auth_required,
        viewer_can_comment: !auth_required,
        auth_required_for_write: auth_required,
        comments_total: Some(1),
        comments_minimum: 0,
        has_next_page: false,
        end_cursor: None,
        reaction_groups: vec![LaunchpadReactionGroup {
            content: "ROCKET".into(),
            count: 3,
            viewer_has_reacted: false,
        }],
        comments: vec![LaunchpadDiscussionComment {
            id: "C_1".into(),
            comments_total: None,
            comments_minimum: 0,
            body: "Nice release!".into(),
            created_at: "2026-01-02T00:00:00Z".into(),
            author_association: "OWNER".into(),
            author: None,
            upvote_count: 2,
            viewer_has_upvoted: false,
            reaction_groups: vec![],
            replies: vec![],
        }],
        is_stale: false,
    }
}

#[gpui::test]
fn discussion_modal_enforces_anonymous_readonly_and_logged_in_write_gate(cx: &mut TestAppContext) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        init_keybindings(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        AppStore::init(cx)
    });

    let mut modal_entity = None;
    let st = store.clone();
    let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        let m = cx.new(|cx| {
            LaunchpadDiscussionModal::new(
                st,
                source.downgrade(),
                "superMC5657/yezi-launchpad".into(),
                12,
                Some("acme/demo".into()),
                window,
                cx,
            )
        });
        modal_entity = Some(m.clone());

        Root::new(m, window, cx)
    });
    let modal = modal_entity.unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);

    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| {
            m.composer_input.update(cx, |input, cx| {
                input.set_value("前🌱后", window, cx);
                input.set_selected_range(3..7, cx);
            });
            m.edit_composer(ComposerEdit::Bold, window, cx);
            assert_eq!(m.draft_text, "前**🌱**后");
            assert_eq!(m.composer_input.read(cx).selected_range(), 5..9);
            m.edit_composer(ComposerEdit::Emoji("🎉"), window, cx);
            assert_eq!(m.draft_text, "前**🎉**后");
            assert_eq!(m.composer_input.read(cx).selected_range(), 9..9);
        });
    });

    // 1. 匿名态禁止写操作
    vcx.update(|_window, cx| {
        modal.update(cx, |m, cx| {
            m.apply_detail(sample_discussion(true), cx);
            assert!(!m.can_write(cx));
            m.nudge_login(cx);
            assert!(m.login_nudged);
        });
    });

    // 2. 登录且解锁后允许提交评论/顶帖
    vcx.update(|_window, cx| {
        store.update(cx, |s, _| {
            s.library.oauth_user = Some(OAuthUser {
                login: "alice".into(),
                avatar_url: String::new(),
                has_list_scope: false,
                has_org_scope: true,
                is_expired: false,
            });
        });
        modal.update(cx, |m, cx| {
            m.apply_detail(sample_discussion(false), cx);
            assert!(m.can_write(cx));
            let mut page = sample_discussion(false);
            let comment = |id: &str| LaunchpadDiscussionComment {
                id: id.into(),
                body: format!("body {id}"),
                ..page.comments[0].clone()
            };
            let mut next = comment("C_2");
            let mut reply = comment("R_1");
            reply.replies.push(comment("R_2"));
            next.replies.push(reply);
            let created = comment("R_3");
            page.comments = vec![next];
            m.update_content(DiscussionUpdate::Append(page), cx);
            m.update_content(DiscussionUpdate::Created(Some("C_2".into()), created), cx);
            for id in ["C_2", "R_1", "R_2", "R_3"] {
                assert!(m.documents[id].matches(&format!("body {id}")));
            }
            assert_eq!(m.detail.as_ref().unwrap().comments[1].replies.len(), 2);
            let mut later = sample_discussion(false);
            let mut local = later.comments[0].clone();
            local.id = "C_new".into();
            local.body = "confirmed".into();
            m.update_content(DiscussionUpdate::Created(None, local.clone()), cx);
            local.body = "older".into();
            later.comments = vec![local];
            m.update_content(DiscussionUpdate::Append(later), cx);
            assert_eq!(m.detail.as_ref().unwrap().comments.len(), 3);
            assert!(m.documents["C_new"].matches("confirmed"));
        });
    });
    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| {
            m.composer_input
                .update(cx, |input, cx| input.set_value("private draft", window, cx));
            m.draft_text = "private draft".into();
            m.reply_to = Some(ReplyTarget {
                thread_id: "C_1".into(),
                target_login: "maker".into(),
            });
            m.upvoting_topic = true;
            m.sending_comment = true;
            m.voting_comments.insert("C_1".into());
            m.reacting_subjects.insert("D_1".into());
            m.open_reaction_for = Some("C_1".into());
            m.sync_write_lifetime(cx);
        });
        store.update(cx, |s, cx| {
            s.library.oauth_user.as_mut().unwrap().login = "bob".into();
            cx.emit(crate::stores::AppEvent::OAuthChanged);
        });
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let m = modal.read(cx);
        assert!(m.composer_input.read(cx).value().is_empty());
        assert!(!m.login_nudged);
        assert!(source
            .read(cx)
            .writing_discussion("superMC5657/yezi-launchpad", 12, Some("acme/demo"))
            .is_none());
        assert!(m.draft_text.is_empty() && m.reply_to.is_none());
        assert!(!m.upvoting_topic && !m.sending_comment);
        assert!(m.voting_comments.is_empty() && m.reacting_subjects.is_empty());
        assert!(m.open_reaction_for.is_none() && m.detail.is_none() && m.documents.is_empty());
    });
    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| {
            assert!(m.draft_text.is_empty());
            fill_pending_image(m, window, cx);
        });
        store.update(cx, |s, cx| {
            s.library.oauth_user.as_mut().unwrap().login = "carol".into();
            cx.emit(crate::stores::AppEvent::OAuthChanged);
        });
    });
    vcx.run_until_parked();
    modal.read_with(&vcx, assert_no_pending_image);
}

fn fill_pending_image(
    m: &mut LaunchpadDiscussionModal,
    window: &mut Window,
    cx: &mut Context<LaunchpadDiscussionModal>,
) {
    m.composer_popover = Some(ComposerPopover::Image);
    m.image_url_input
        .update(cx, |st, cx| st.set_value("private-url", window, cx));
    m.image_alt_input
        .update(cx, |st, cx| st.set_value("private-alt", window, cx));
    m.insert_image_from_popover(window, cx);
    assert!(m.image_url_error.is_some());
}

fn assert_no_pending_image(m: &LaunchpadDiscussionModal, cx: &App) {
    assert!(m.image_url_input.read(cx).value().is_empty());
    assert!(m.image_alt_input.read(cx).value().is_empty());
    assert!(m.image_url_error.is_none() && m.composer_popover.is_none());
}

#[test]
fn a_partial_post_receipt_cannot_invent_a_total_from_a_stale_zero() {
    let mut d = sample_discussion(false);
    let template = d.comments[0].clone();
    d.comments_total = Some(0);
    d.comments = (0..30)
        .map(|i| LaunchpadDiscussionComment {
            id: format!("C_{i}"),
            ..template.clone()
        })
        .collect();
    insert_created_comment(
        &mut d,
        None,
        LaunchpadDiscussionComment {
            id: "C_30".into(),
            comments_total: None,
            ..template
        },
    );
    assert_eq!(d.comments.len(), 31);
    assert_eq!(d.comments_total, None);
}

#[test]
fn comment_helpers_apply_upvotes_reactions_and_replies_in_place() {
    let mut d = sample_discussion(false);
    let template = d.comments[0].clone();
    insert_created_comment(
        &mut d,
        Some("C_1"),
        LaunchpadDiscussionComment {
            id: "R_1".into(),
            comments_total: Some(2),
            ..template.clone()
        },
    );
    assert_eq!(d.comments.len(), 1);
    assert_eq!(d.comments[0].replies.len(), 1);
    assert_eq!(d.comments_total, Some(2));

    insert_created_comment(
        &mut d,
        Some("missing"),
        LaunchpadDiscussionComment {
            id: "C_2".into(),
            ..template.clone()
        },
    );
    assert_eq!(d.comments.len(), 2);

    apply_comment_upvote(&mut d, "R_1", true, 9);
    assert!(d.comments[0].replies[0].viewer_has_upvoted);
    assert_eq!(d.comments[0].replies[0].upvote_count, 9);
    assert!(!d.comments[0].viewer_has_upvoted);

    let groups = vec![LaunchpadReactionGroup {
        content: "HEART".into(),
        count: 1,
        viewer_has_reacted: true,
    }];
    apply_reaction_groups(&mut d, "D_1", groups.clone());
    assert_eq!(d.reaction_groups, groups);
    apply_reaction_groups(&mut d, "C_1", groups.clone());
    assert_eq!(d.comments[0].reaction_groups, groups);
}

#[test]
fn markdown_context_resolves_against_github_host() {
    assert_eq!(LAUNCHPAD_FORGE_HOST, "github.com");
}

#[test]
fn composer_formats_selections_and_preserves_unicode_offsets() {
    let value = "前🌱后";
    let edit = ComposerEdit::Bold.change(value, 3..7, Locale::ZhCn);
    assert_eq!(edit.text, "**🌱**");
    assert_eq!(edit.selection, 5..9);
    let link = ComposerEdit::Link.change(value, 3..3, Locale::EnUs);
    assert_eq!(
        &link.text[link.selection.start - 3..link.selection.end - 3],
        t(Locale::EnUs, "launchpad.md_link_text")
    );
    let lines = "abc\n中文";
    let quote = ComposerEdit::Quote.change(lines, 1..lines.len(), Locale::EnUs);
    assert_eq!(quote.text, "> abc\n> 中文");
    assert_eq!(quote.range, 0..lines.len());
    let code = ComposerEdit::Code.change(lines, 0..lines.len(), Locale::EnUs);
    assert_eq!(code.text, "```\nabc\n中文\n```");
    let image = ComposerEdit::Image("![a](https://x)\n").change(lines, 4..4, Locale::EnUs);
    assert!(!image.text.starts_with('\n'));
    assert_eq!(image.selection.start, 4 + image.text.len());
    let emoji = ComposerEdit::Emoji("🎉").change(value, 3..7, Locale::EnUs);
    assert_eq!(emoji.selection, 7..7);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn batched_rebind_rejects_old_details_before_the_view_observer_runs(cx: &mut TestAppContext) {
    use crate::stores::AppEvent;
    use crate::views::launchpad::tests::{make_entry, make_feed};

    let ((store, source, modal), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
            let modal = cx.new(|cx| {
                LaunchpadDiscussionModal::new(
                    store.clone(),
                    source.downgrade(),
                    "yezi/discussions".into(),
                    5,
                    Some("acme/demo".into()),
                    window,
                    cx,
                )
            });
            ((store, source, modal.clone()), Root::new(modal, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let first = make_entry("acme/demo", false, &["windows"]);
    let mut next = first.clone();
    next.discussion_repo = "acme/new".into();
    next.discussion_number = 22;
    next.discussion_upvotes = 0;
    next.discussion_comments_count = None;
    source.update(&mut vcx, |v, cx| {
        v.set_test_feed(make_feed(vec![first.clone()]), cx)
    });
    let old = modal.update(&mut vcx, |m, _| {
        m.draft_text = "only for A".into();
        (m.req_seq, m.read_epoch)
    });
    let stale = || {
        let mut d = sample_discussion(false);
        d.number = 5;
        d.viewer_has_upvoted = true;
        d.upvote_count = 89;
        d
    };
    // 同一批回调先改清单，再交付原请求。观察器尚未收到通知。
    vcx.update(|_, cx| {
        source.update(cx, |v, cx| {
            v.set_test_feed(make_feed(vec![next.clone()]), cx)
        });
        modal.update(cx, |m, cx| {
            m.finish_discussion_read(old.0, old.1, Ok(stale()), cx);
            assert!(m.detail.is_none() && m.comment_target().is_none());
        });
    });
    vcx.run_until_parked();
    let middle = modal.update(&mut vcx, |m, cx| {
        assert!(m.same_discussion(&next) && m.draft_needs_confirmation);
        m.finish_discussion_read(
            m.req_seq,
            m.read_epoch,
            Err(yezi_core::AppError::new("offline")),
            cx,
        );
        assert!(m.error.as_ref().is_some_and(|e| e.contains("offline")));
        (m.req_seq, m.read_epoch)
    });
    source.read_with(&vcx, |v, _| {
        let row = v.discussion_entry("acme/demo").unwrap();
        assert_eq!((row.discussion_upvotes, row.viewer_has_upvoted), (0, false));
        assert!(row.discussion_node_id.is_none() && row.discussion_comments_count.is_none());
    });
    source.update(&mut vcx, |v, cx| {
        v.set_test_feed(make_feed(vec![first.clone()]), cx)
    });
    vcx.run_until_parked();
    let previous_viewer = modal.update(&mut vcx, |m, cx| {
        assert!(m.same_discussion(&first));
        m.finish_discussion_read(old.0, old.1, Ok(stale()), cx);
        m.finish_discussion_read(
            middle.0,
            middle.1,
            Err(yezi_core::AppError::new("late")),
            cx,
        );
        assert!(m.error.is_none() && m.detail.is_none());
        assert!(m.draft_needs_confirmation && m.comment_target().is_none());
        (m.req_seq, m.read_epoch)
    });
    store.update(&mut vcx, |_, cx| cx.emit(AppEvent::OAuthChanged));
    vcx.run_until_parked();
    modal.update(&mut vcx, |m, cx| {
        m.finish_discussion_read(previous_viewer.0, previous_viewer.1, Ok(stale()), cx);
        assert!(m.detail.is_none() && m.draft_text.is_empty());
        let mut current = sample_discussion(false);
        current.number = 5;
        current.id = "D_current".into();
        m.finish_discussion_read(m.req_seq, m.read_epoch, Ok(current), cx);
        let target = m.comment_target().unwrap();
        assert_eq!(
            (target.repo.as_str(), target.number),
            ("yezi/discussions", 5)
        );
        assert_eq!(target.discussion_id.as_deref(), Some("D_current"));
        assert!(target.reply_to_id.is_none());
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn individual_rebindings_clear_images_and_require_confirmation_before_reply(
    cx: &mut TestAppContext,
) {
    use crate::views::launchpad::tests::{make_entry, make_feed};
    let ((source, modal), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "viewer".into(),
                    avatar_url: String::new(),
                    has_list_scope: true,
                    has_org_scope: true,
                    is_expired: false,
                })
            });
            let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
            let modal = cx.new(|cx| {
                LaunchpadDiscussionModal::new(
                    store,
                    source.downgrade(),
                    "a/forum".into(),
                    1,
                    Some("acme/demo".into()),
                    window,
                    cx,
                )
            });
            ((source, modal.clone()), Root::new(modal, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(gpui::size(px(1280.), px(1160.)));
    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    };
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let point = vcx.debug_bounds(id).unwrap().center();
        vcx.simulate_click(point, gpui::Modifiers::none());
        draw(vcx);
    };
    for (repo, number, draft) in [
        ("a/forum", 2, ""),
        ("a/forum", 3, "number draft"),
        ("b/forum", 3, "repo draft"),
    ] {
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                fill_pending_image(m, window, cx);
                m.composer_input
                    .update(cx, |input, cx| input.replace_all(draft, window, cx));
            })
        });
        draw(&mut vcx);
        let mut entry = make_entry("acme/demo", false, &["windows"]);
        entry.discussion_repo = repo.into();
        entry.discussion_number = number;
        source.update(&mut vcx, |v, cx| {
            v.set_test_feed(make_feed(vec![entry]), cx)
        });
        draw(&mut vcx);
        modal.read_with(&vcx, assert_no_pending_image);
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.draft_needs_confirmation, !draft.is_empty());
            assert!(m.reply_to.is_none());
            let mut detail = sample_discussion(false);
            detail.number = number;
            let child = LaunchpadDiscussionComment {
                id: "R_1".into(),
                author: detail.author.clone(),
                ..detail.comments[0].clone()
            };
            detail.comments[0].replies.push(child);
            m.apply_detail(detail, cx);
        });
        draw(&mut vcx);
        if draft.is_empty() {
            continue;
        }
        assert!(vcx.debug_bounds("lp-cmt-reply-C_1").is_none());
        assert!(vcx.debug_bounds("lp-cmt-reply-R_1").is_none());
        modal.read_with(&vcx, |m, _| assert!(m.comment_target().is_none()));
        click(&mut vcx, "lp-disc-use-draft");
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.draft_text, draft);
            assert!(!m.sending_comment && m.reply_to.is_none());
        });
        click(&mut vcx, "lp-cmt-reply-C_1");
        modal.read_with(&vcx, |m, _| {
            assert_eq!(
                m.comment_target().unwrap().reply_to_id.as_deref(),
                Some("C_1")
            )
        });
        click(&mut vcx, "lp-cmt-reply-R_1");
        modal.read_with(&vcx, |m, _| {
            let target = m.comment_target().unwrap();
            assert_eq!(
                (
                    target.repo.as_str(),
                    target.number,
                    target.reply_to_id.as_deref()
                ),
                (repo, number, Some("C_1"))
            );
            assert_eq!(m.draft_text, format!("@maker {draft}"));
        });
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn community_invites_follow_the_bound_entry_even_when_discussion_is_unavailable(
    cx: &mut TestAppContext,
) {
    use crate::stores::AppEvent;
    use crate::views::launchpad::tests::make_entry;
    use gpui::{size, Modifiers};
    use std::cell::Cell;
    use std::rc::Rc;
    use yezi_core::launchpad::LaunchpadFeedResponse;

    let failed = Rc::new(Cell::new(false));
    let ((source, modal), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let observed = failed.clone();
            cx.subscribe(&store, move |_, _, event: &AppEvent, _| {
                if let AppEvent::Toast(toast) = event {
                    observed.set(
                        toast.text.as_ref() == t(Locale::EnUs, "launchpad.invite_open_failed"),
                    );
                }
            })
            .detach();
            let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));

            let modal = cx.new(|cx| {
                LaunchpadDiscussionModal::new(
                    store,
                    source.downgrade(),
                    "yezi/discussions".into(),
                    5,
                    Some("acme/demo".into()),
                    window,
                    cx,
                )
            });

            ((source, modal.clone()), Root::new(modal, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1080.), px(760.)));
    let mut entry = make_entry("acme/demo", false, &["windows"]);
    let show = |entry, vcx: &mut VisualTestContext| {
        source.update(vcx, |view, cx| {
            view.set_test_feed(
                LaunchpadFeedResponse {
                    spotlight: vec![],
                    items: vec![entry],
                    discussions_repo: "yezi/discussions".into(),
                    submit_issue_url: String::new(),
                    submit_web_url: String::new(),
                    generated_at: None,
                    cached_at: None,
                    is_stale: false,
                },
                cx,
            )
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    };

    show(entry.clone(), &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-open-detail").is_some());
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_none());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_none());
    entry.qq_group_url = Some("https://qm.qq.com/q/Test_1".into());
    show(entry.clone(), &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_none());
    let qq = vcx.debug_bounds("lp-disc-join-qq").unwrap().center();
    // 未初始化桌面运行时，点击触发失败反馈，不会启动真实浏览器。
    vcx.simulate_click(qq, Modifiers::none());
    vcx.run_until_parked();
    assert!(failed.get());
    entry.discord_invite_url = Some("https://discord.gg/Test-2".into());
    show(entry.clone(), &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_some());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_some());
    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| {
            fill_pending_image(m, window, cx);
            m.composer_popover = None;
            m.composer_input.update(cx, |st, cx| {
                st.set_value("draft for old thread", window, cx)
            });
        });
    });
    show(entry.clone(), &mut vcx);
    let old = modal.update(&mut vcx, |m, cx| {
        m.composer_popover = Some(ComposerPopover::Image);
        assert_eq!(m.image_url_input.read(cx).value().as_str(), "private-url");
        assert_eq!(m.image_alt_input.read(cx).value().as_str(), "private-alt");
        m.app_store.update(cx, |store, _| {
            store.library.oauth_user = Some(OAuthUser {
                login: "alice".into(),
                avatar_url: String::new(),
                has_list_scope: false,
                has_org_scope: true,
                is_expired: false,
            });
        });
        let mut initial = sample_discussion(false);
        initial.number = 5;
        m.apply_detail(initial, cx);
        m.draft_text = "draft for old thread".into();
        let target = m.comment_target().unwrap();
        assert_eq!(
            (target.repo.as_str(), target.number),
            ("yezi/discussions", 5)
        );
        m.sending_comment = true;
        m.sync_write_lifetime(cx);
        (m.req_seq, m.read_epoch)
    });
    let mut rebound = entry.clone();
    rebound.discussion_number = 6;
    show(rebound.clone(), &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_some());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_some());
    assert!(source.read_with(&vcx, |view, _| view
        .writing_discussion("yezi/discussions", 5, Some("acme/demo"))
        .is_none()));
    modal.read_with(&vcx, assert_no_pending_image);
    let pending_read = modal.read_with(&vcx, |m, _| {
        assert!(m.draft_needs_confirmation);
        assert!(m.same_discussion(&rebound));
        assert!(m.detail.is_none() && !m.sending_comment);
        assert_ne!(m.req_seq, old.0);
        assert_ne!(m.read_epoch, old.1);
        (m.req_seq, m.read_epoch)
    });
    modal.update(&mut vcx, |m, cx| {
        m.apply_detail(sample_discussion(true), cx)
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds("lp-disc-go-login").is_some());
    assert!(vcx.debug_bounds("lp-disc-use-draft").is_none());
    rebound.discussion_repo = "other/repo".into();
    show(rebound.clone(), &mut vcx);
    modal.update(&mut vcx, |m, cx| {
        assert!(m.same_discussion(&rebound));
        let mut current = sample_discussion(false);
        current.number = 6;
        current.id = "D_6".into();
        let reply = LaunchpadDiscussionComment {
            id: "R_1".into(),
            author: current.author.clone(),
            ..current.comments[0].clone()
        };
        current.comments[0].replies.push(reply);
        m.finish_discussion_read(m.req_seq, m.read_epoch, Ok(current), cx);
        let stale = sample_discussion(false);
        m.finish_discussion_read(pending_read.0, pending_read.1, Ok(stale.clone()), cx);
        m.finish_comment(
            old.0,
            None,
            handle.into(),
            Ok(stale.comments[0].clone()),
            cx,
        );
        assert_eq!(m.detail.as_ref().unwrap().id, "D_6");
        assert_eq!(m.detail.as_ref().unwrap().comments.len(), 1);
        assert!(m.comment_target().is_none());
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx.debug_bounds("lp-cmt-reply-C_1").is_none());
    assert!(vcx.debug_bounds("lp-cmt-reply-R_1").is_none());
    let confirm = vcx.debug_bounds("lp-disc-use-draft").unwrap().center();
    vcx.simulate_click(confirm, Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("lp-disc-use-draft").is_none());
    modal.read_with(&vcx, |m, cx| {
        assert_eq!(m.draft_text, "draft for old thread");
        assert_eq!(m.composer_input.read(cx).value().as_str(), m.draft_text);
        let target = m.comment_target().unwrap();
        assert_eq!((target.repo.as_str(), target.number), ("other/repo", 6));
        assert_eq!(target.discussion_id.as_deref(), Some("D_6"));
        assert!(target.reply_to_id.is_none());
    });
    assert!(vcx.debug_bounds("lp-cmt-reply-C_1").is_some());
    assert!(vcx.debug_bounds("lp-cmt-reply-R_1").is_some());
    rebound.discussion_number = 0;
    rebound.discussion_repo.clear();
    show(rebound, &mut vcx);
    modal.read_with(&vcx, |m, cx| {
        assert!(!m.has_discussion() && m.detail.is_none() && !m.can_write(cx));
    });
    assert!(vcx.debug_bounds("lp-disc-use-draft").is_none());
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_none());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_none());
    entry.qq_group_url = None;
    show(entry.clone(), &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_none());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_some());
    entry.discord_invite_url = None;
    show(entry, &mut vcx);
    assert!(vcx.debug_bounds("lp-disc-join-qq").is_none());
    assert!(vcx.debug_bounds("lp-disc-join-discord").is_none());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn plaza_reactions_reply_and_draft_share_the_modal_navigation_context(cx: &mut TestAppContext) {
    use crate::modals::{ModalHost, ModalViewInstance};
    use crate::views::launchpad::tests::make_entry;
    use gpui::{size, Modifiers};
    use yezi_core::launchpad::LaunchpadFeedResponse;

    let ((store, source, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let source = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
            source.update(cx, |view, cx| {
                view.set_test_feed(
                    LaunchpadFeedResponse {
                        spotlight: vec![make_entry("acme/demo", true, &["windows"])],
                        items: vec![],
                        discussions_repo: "yezi/discussions".into(),
                        submit_issue_url: String::new(),
                        submit_web_url: String::new(),
                        generated_at: None,
                        cached_at: None,
                        is_stale: false,
                    },
                    cx,
                )
            });

            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));

            ((store, source, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1280.), px(1160.)));
    let draw = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    };
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let point = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        vcx.simulate_click(point, Modifiers::none());
        draw(vcx);
    };
    store.update(&mut vcx, |s, cx| {
        s.library.oauth_user = Some(OAuthUser {
            login: "tester".into(),
            avatar_url: String::new(),
            has_list_scope: false,
            has_org_scope: true,
            is_expired: false,
        });
        s.open_modal(
            OpenModal::LaunchpadDiscussion {
                source: source.downgrade(),
                discussion_repo: "yezi/discussions".into(),
                discussion_number: 5,
                app_id: Some("acme/demo".into()),
            },
            cx,
        );
    });
    draw(&mut vcx);
    let modal = host.read_with(&vcx, |host, _| match &host.stack().top().unwrap().view {
        ModalViewInstance::LaunchpadDiscussion(m) => m.clone(),
        _ => panic!("discussion expected"),
    });
    let mut data = sample_discussion(false);
    data.number = 5;
    data.comments_total = Some(102);
    modal.update(&mut vcx, |m, cx| m.apply_detail(data.clone(), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("lp-disc-comments-102").is_some());
    data.comments_total = None;
    modal.update(&mut vcx, |m, cx| m.apply_detail(data.clone(), cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("lp-disc-comments").is_some());
    assert_eq!(
        source.read_with(&vcx, |v, _| v
            .discussion_entry("acme/demo")
            .unwrap()
            .discussion_comments_count),
        None
    );
    data.comments_total = Some(2);
    let reply = LaunchpadDiscussionComment {
        id: "R_1".into(),
        author: data.author.clone(),
        ..data.comments[0].clone()
    };
    data.comments[0].replies.push(reply);
    modal.update(&mut vcx, |m, cx| m.apply_detail(data.clone(), cx));
    draw(&mut vcx);
    for id in [
        "lp-disc-stars-25",
        "lp-disc-upvotes-7",
        "lp-disc-comments-2",
        "lp-cmt-up-C_1",
    ] {
        assert!(vcx.debug_bounds(id).is_some(), "missing {id}");
    }
    assert!(vcx.debug_bounds("lp-cmt-up-R_1").is_none());
    click(&mut vcx, "lp-react-trig-C_1");
    assert!(vcx.debug_bounds("lp-ropt-C_1-HEART").is_some());
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("lp-ropt-C_1-HEART").is_none());
    assert!(host.read_with(&vcx, |h, _| h.is_open()));
    click(&mut vcx, "lp-react-trig-D_1");
    assert!(vcx.debug_bounds("lp-ropt-D_1-THUMBS_UP").is_some());
    click(&mut vcx, "lp-disc-comments-2");
    draw(&mut vcx);
    assert!(vcx.debug_bounds("lp-ropt-D_1-THUMBS_UP").is_none());
    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| {
            m.composer_input
                .update(cx, |input, cx| input.set_value("已有草稿", window, cx));
            m.composer_preview = true;
            cx.notify();
        });
    });
    draw(&mut vcx);
    click(&mut vcx, "lp-cmt-reply-R_1");
    click(&mut vcx, "lp-cmt-reply-R_1");
    vcx.update(|window, cx| {
        let m = modal.read(cx);
        assert!(m
            .composer_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window));
        assert!(!m.composer_preview);
        assert_eq!(m.draft_text, "@maker 已有草稿");
        assert_eq!(m.reply_to.as_ref().unwrap().thread_id, "C_1");
    });
    modal.update(&mut vcx, |m, cx| {
        let range = "@maker ".len()..m.draft_text.len();
        m.composer_input
            .update(cx, |input, cx| input.set_selected_range(range, cx));
    });
    vcx.simulate_keystrokes("secondary-b");
    draw(&mut vcx);
    modal.read_with(&vcx, |m, _| assert_eq!(m.draft_text, "@maker **已有草稿**"));
    click(&mut vcx, "lp-disc-open-detail");
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    modal.read_with(&vcx, |m, _| {
        assert_eq!(m.draft_text, "@maker **已有草稿**");
        assert_eq!(m.reply_to.as_ref().unwrap().target_login, "maker");
    });
    // Simulate two in-flight Core writes, then close using the actual host binding.
    modal.update(&mut vcx, |m, cx| {
        m.sending_comment = true;
        m.reacting_subjects.insert("D_1".into());
        m.sync_write_lifetime(cx);
    });
    let original = modal.downgrade();
    drop(modal);
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(!host.read_with(&vcx, |h, _| h.is_open()));
    assert!(source.read_with(&vcx, |v, _| v.upvote_busy("acme/demo")));
    assert!(source.read_with(&vcx, |v, _| v
        .writing_discussion("yezi/discussions", 6, Some("acme/demo"))
        .is_none()));
    original.upgrade().unwrap().update(&mut vcx, |m, cx| {
        m.sending_comment = false;
        m.publish_summary(None, Some(Some(3)), cx);
        m.sync_write_lifetime(cx);
    });
    source.read_with(&vcx, |v, _| {
        assert_eq!(
            v.discussion_entry("acme/demo")
                .unwrap()
                .discussion_comments_count,
            Some(3)
        );
        assert!(v.upvote_busy("acme/demo"));
    });
    store.update(&mut vcx, |s, cx| {
        s.open_modal(
            OpenModal::LaunchpadDiscussion {
                source: source.downgrade(),
                discussion_repo: "yezi/discussions".into(),
                discussion_number: 5,
                app_id: Some("acme/demo".into()),
            },
            cx,
        );
    });
    draw(&mut vcx);
    let modal = host.read_with(&vcx, |host, _| match &host.stack().top().unwrap().view {
        ModalViewInstance::LaunchpadDiscussion(m) => m.clone(),
        _ => panic!("discussion expected"),
    });
    assert_eq!(original.upgrade().unwrap(), modal);
    modal.update(&mut vcx, |m, cx| {
        assert!(m.reacting_subjects.remove("D_1"));
        m.publish_summary(Some((true, 8)), None, cx);
        m.sync_write_lifetime(cx);
    });
    draw(&mut vcx);
    source.read_with(&vcx, |v, _| {
        assert!(!v.upvote_busy("acme/demo"));
        let entry = v.discussion_entry("acme/demo").unwrap();
        assert!(entry.viewer_has_upvoted);
        assert_eq!(
            (entry.discussion_upvotes, entry.discussion_comments_count),
            (8, Some(3))
        );
    });
    assert!(vcx.debug_bounds("lp-disc-upvotes-8").is_some());
    data.locked = true;
    data.viewer_can_upvote = false;
    modal.update(&mut vcx, |m, cx| m.apply_detail(data, cx));
    draw(&mut vcx);
    for id in ["lp-react-trig-C_1", "lp-cmt-reply-C_1", "lp-cmt-up-C_1"] {
        assert!(vcx.debug_bounds(id).is_none(), "locked discussion: {id}");
    }
}

#[test]
fn only_confirmed_topic_vote_changes_vote_even_when_detail_capability_is_stale() {
    use yezi_core::launchpad::{LaunchpadUpvoteResult, LaunchpadVoteMode};
    let mut detail = sample_discussion(false);
    let mut result = LaunchpadReactionResult {
        reaction_groups: vec![LaunchpadReactionGroup {
            content: "THUMBS_UP".into(),
            count: 19,
            viewer_has_reacted: true,
        }],
        topic_vote: Some(LaunchpadUpvoteResult {
            subject_id: "D_1".into(),
            upvote_count: 19,
            viewer_has_upvoted: true,
            mode: LaunchpadVoteMode::Reaction,
        }),
    };
    assert!(detail.viewer_can_upvote);
    assert_eq!(
        apply_reaction_result(&mut detail, "D_1", result.clone()),
        Some((true, 19))
    );
    assert!(!detail.viewer_can_upvote);
    result.topic_vote = None;
    result.reaction_groups.clear();
    assert_eq!(apply_reaction_result(&mut detail, "D_1", result), None);
    assert_eq!((detail.viewer_has_upvoted, detail.upvote_count), (true, 19));
    assert!(detail.reaction_groups.is_empty());
}
