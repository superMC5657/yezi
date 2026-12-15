use super::*;
use crate::modals::init_keybindings;
use crate::theme;
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::launchpad::LaunchpadDiscussionAuthor;
use yezi_core::oauth::OAuthUser;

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
        comments_total: 1,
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
    let handle = cx.update(|cx| {
        cx.open_window(Default::default(), |window, cx| {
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
            cx.new(|cx| Root::new(m, window, cx))
        })
        .unwrap()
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
        assert!(m.draft_text.is_empty() && m.reply_to.is_none());
        assert!(!m.upvoting_topic && !m.sending_comment);
        assert!(m.voting_comments.is_empty() && m.reacting_subjects.is_empty());
        assert!(m.open_reaction_for.is_none() && m.detail.is_none() && m.documents.is_empty());
    });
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
            ..template.clone()
        },
    );
    assert_eq!(d.comments.len(), 1);
    assert_eq!(d.comments[0].replies.len(), 1);
    assert_eq!(d.comments_total, 2);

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
