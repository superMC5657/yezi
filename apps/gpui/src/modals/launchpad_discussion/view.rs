//! `LaunchpadDiscussionModal` 的渲染层。

use super::*;

/// 评论卡片渲染上下文（层级、写权限与 Markdown 资源）。
pub struct CommentCardContext<'a> {
    pub is_reply: bool,
    pub can_write: bool,
    pub locked: bool,
    pub repo_ctx: &'a MarkdownRepoContext,
    pub asset_cache: Option<&'a Entity<AssetImageCache>>,
}

impl LaunchpadDiscussionModal {
    fn render_reaction_strip(
        &self,
        subject_id: &str,
        groups: &[LaunchpadReactionGroup],
        can_write: bool,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = &YeziTheme::global(cx).palette;
        let picker_open = self.open_reaction_for.as_deref() == Some(subject_id);
        let busy = self.reacting_subjects.contains(subject_id);
        let sid_trigger = subject_id.to_string();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .when(!locked, |row| {
                row.child(
                    Button::new(SharedString::from(format!("lp-react-trig-{subject_id}")))
                        .secondary()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::SmilePlus).size(px(13.0)))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !can_write {
                                this.nudge_login(cx);
                                return;
                            }
                            this.open_reaction_for =
                                if this.open_reaction_for.as_deref() == Some(&sid_trigger) {
                                    None
                                } else {
                                    Some(sid_trigger.clone())
                                };
                            cx.notify();
                        })),
                )
            })
            .when(picker_open && !locked, |row| {
                let opts: Vec<AnyElement> = REACTIONS
                    .iter()
                    .enumerate()
                    .map(|(rix, (_, name, emoji))| {
                        let reacted = groups
                            .iter()
                            .find(|g| g.content == *name)
                            .is_some_and(|g| g.viewer_has_reacted);
                        let sid_opt = subject_id.to_string();
                        let name_s = *name;
                        Button::new(SharedString::from(format!("lp-ropt-{subject_id}-{rix}")))
                            .when(reacted, |b| b.primary())
                            .when(!reacted, |b| b.ghost())
                            .xsmall()
                            .compact()
                            .label(*emoji)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction(sid_opt.clone(), name_s, reacted, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                row.child(
                    h_flex()
                        .p(px(4.0))
                        .gap(px(2.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border_default)
                        .bg(palette.bg_card)
                        .children(opts),
                )
            })
            .children(groups.iter().filter(|g| g.count > 0).map(|g| {
                let sid_pill = subject_id.to_string();
                let content_s = g.content.clone();
                let reacted = g.viewer_has_reacted;
                Button::new(SharedString::from(format!(
                    "lp-rpill-{subject_id}-{}",
                    g.content
                )))
                .when(reacted, |b| b.primary())
                .when(!reacted, |b| b.secondary())
                .xsmall()
                .compact()
                .disabled(locked || busy)
                .label(SharedString::from(format!(
                    "{} {}",
                    reaction_emoji(&g.content),
                    g.count
                )))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_reaction(sid_pill.clone(), &content_s, reacted, cx);
                }))
            }))
            .into_any_element()
    }

    fn render_comment_card(
        &self,
        comment: &LaunchpadDiscussionComment,
        thread_id: &str,
        state: CommentCardContext<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let CommentCardContext {
            is_reply,
            can_write,
            locked,
            repo_ctx,
            asset_cache,
        } = state;
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let login = comment
            .author
            .as_ref()
            .map(|a| a.login.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ghost".to_string());
        let avatar_url = comment
            .author
            .as_ref()
            .map(|a| a.avatar_url.clone())
            .unwrap_or_default();
        let login_open = login.clone();
        let cid_vote = comment.id.clone();
        let voting = self.voting_comments.contains(&comment.id);
        let upvoted = comment.viewer_has_upvoted;
        let thread_owned = thread_id.to_string();
        let reply_login = login.clone();

        let md = MarkdownView::new(
            SharedString::from(format!("lp-cmt-md-{}", comment.id)),
            self.documents[&comment.id].clone(),
        )
        .repo_context(repo_ctx.clone())
        .when_some(asset_cache.cloned(), |v, cache| v.asset_cache(cache))
        .scrollable(false);

        let reactions_strip = self.render_reaction_strip(
            &comment.id,
            &comment.reaction_groups,
            can_write,
            locked,
            cx,
        );
        let nested_ui: Vec<AnyElement> = comment
            .replies
            .iter()
            .map(|rep| {
                self.render_comment_card(
                    rep,
                    thread_id,
                    CommentCardContext {
                        is_reply: true,
                        can_write,
                        locked,
                        repo_ctx,
                        asset_cache,
                    },
                    cx,
                )
            })
            .collect();

        v_flex()
            .w_full()
            .p(px(12.0))
            .gap(px(8.0))
            .rounded(theme.radii.md)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(if is_reply {
                palette.bg_canvas
            } else {
                palette.bg_card
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(CachedAvatar::new(login.clone(), px(22.0)).maybe_src_url(
                                (!avatar_url.is_empty()).then_some(avatar_url.as_str()),
                            ))
                            .child(
                                Button::new(SharedString::from(format!(
                                    "lp-cmt-author-{}",
                                    comment.id
                                )))
                                .ghost()
                                .xsmall()
                                .compact()
                                .label(SharedString::from(format!("@{login}")))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_developer(login_open.clone(), cx);
                                    },
                                )),
                            )
                            .when(!comment.author_association.is_empty(), |r| {
                                r.child(StatusTag::new(comment.author_association.clone()))
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(comment.created_at.chars().take(10).collect::<String>()),
                    ),
            )
            .child(md)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new(SharedString::from(format!("lp-cmt-up-{}", comment.id)))
                            .when(upvoted, |b| b.primary())
                            .when(!upvoted, |b| b.secondary())
                            .xsmall()
                            .compact()
                            .disabled(voting)
                            .icon(Icon::new(YeziIcon::ArrowBigUp).size(px(13.0)))
                            .label(SharedString::from(comment.upvote_count.to_string()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_comment_upvote(cid_vote.clone(), cx);
                            })),
                    )
                    .when(can_write && !locked, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("lp-cmt-reply-{}", comment.id)))
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::Reply).size(px(12.0)))
                                .label(SharedString::from(t(locale, "launchpad.reply")))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reply_to = Some(ReplyTarget {
                                        thread_id: thread_owned.clone(),
                                        target_login: reply_login.clone(),
                                    });
                                    if is_reply && !reply_login.is_empty() {
                                        let prefix = format!("@{reply_login} ");
                                        if this.draft_text.trim().is_empty() {
                                            this.draft_text = prefix.clone();
                                            this.composer_input.update(cx, |st, cx| {
                                                st.set_value(prefix, window, cx);
                                            });
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(reactions_strip),
            )
            .when(!nested_ui.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .pl(px(16.0))
                        .border_l_2()
                        .border_color(palette.border_subtle)
                        .gap(px(8.0))
                        .children(nested_ui),
                )
            })
            .into_any_element()
    }
}

impl Render for LaunchpadDiscussionModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let logged_in = oauth.as_ref().is_some_and(|u| !u.is_expired);
        let can_write = self.can_write(cx);
        let readonly_anon = !logged_in
            || self
                .detail
                .as_ref()
                .is_some_and(|d| d.auth_required_for_write);
        let asset_cache = AssetImageCache::try_global(cx);
        let repo_ctx = self.markdown_repo_context();

        let title_str = self
            .detail
            .as_ref()
            .map(|d| d.title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{} #{}", self.discussion_repo, self.discussion_number));
        let web_url = self
            .detail
            .as_ref()
            .map(|d| d.url.clone())
            .filter(|s| !s.is_empty());

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .border_b_1()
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
                    .gap(px(8.0))
                    .child(
                        Icon::new(YeziIcon::MessageSquare)
                            .size(px(18.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .truncate()
                            .child(title_str),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(self.app_id.is_some(), |r| {
                        r.child(
                            Button::new("lp-disc-open-detail")
                                .secondary()
                                .xsmall()
                                .icon(Icon::new(YeziIcon::AppWindow).size(px(12.0)))
                                .label(SharedString::from(t(locale, "app.view_details")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_app_detail(cx);
                                })),
                        )
                    })
                    .when_some(web_url.clone(), |r, url| {
                        r.child(
                            Button::new("lp-disc-open-web")
                                .secondary()
                                .xsmall()
                                .icon(Icon::new(YeziIcon::ExternalLink).size(px(12.0)))
                                .label(SharedString::from(t(locale, "launchpad.open_on_github")))
                                .on_click(move |_, _, cx| {
                                    crate::utils::external::open_external_url(&url, cx);
                                }),
                        )
                    })
                    .child(
                        Button::new("lp-disc-refresh")
                            .ghost()
                            .xsmall()
                            .compact()
                            .disabled(self.loading || self.refreshing)
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_discussion(true, cx);
                            })),
                    )
                    .child(
                        Button::new("lp-disc-close")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let body = if self.loading && self.detail.is_none() {
            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(12.0))
                .child(skeleton_box(px(320.0).into(), px(22.0).into(), cx))
                .child(skeleton_box(px(520.0).into(), px(100.0).into(), cx))
                .child(skeleton_box(px(520.0).into(), px(80.0).into(), cx))
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            div()
                .w_full()
                .p(px(20.0))
                .child(StatusBanner::new(NoticeTone::Error, err))
                .into_any_element()
        } else if let Some(detail) = self.detail.as_ref() {
            let topic_upvoted = detail.viewer_has_upvoted;
            let locked = detail.locked;
            let topic_md = MarkdownView::new("lp-topic-body", self.documents[&detail.id].clone())
                .repo_context(repo_ctx.clone())
                .when_some(asset_cache.clone(), |v, c| v.asset_cache(c))
                .scrollable(false);

            let comments_ui: Vec<AnyElement> = detail
                .comments
                .iter()
                .map(|c| {
                    self.render_comment_card(
                        c,
                        &c.id,
                        CommentCardContext {
                            is_reply: false,
                            can_write,
                            locked,
                            repo_ctx: &repo_ctx,
                            asset_cache: asset_cache.as_ref(),
                        },
                        cx,
                    )
                })
                .collect();

            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(16.0))
                .when(readonly_anon, |col| {
                    col.child(
                        StatusBanner::new(NoticeTone::Info, t(locale, "launchpad.login_bar"))
                            .action(
                                Button::new("lp-disc-login-cta")
                                    .primary()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::LogIn).size(px(12.0)))
                                    .label(SharedString::from(t(locale, "launchpad.go_login")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_account_settings(cx);
                                    })),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .w_full()
                        .p(px(14.0))
                        .gap(px(10.0))
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child(topic_md)
                        .child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("lp-topic-upvote-btn")
                                        .when(topic_upvoted, |b| b.primary())
                                        .when(!topic_upvoted, |b| b.secondary())
                                        .small()
                                        .compact()
                                        .disabled(self.upvoting_topic)
                                        .icon(Icon::new(YeziIcon::ArrowBigUp).size(px(14.0)))
                                        .label(SharedString::from(detail.upvote_count.to_string()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_topic_upvote(cx);
                                        })),
                                )
                                .child(self.render_reaction_strip(
                                    &detail.id,
                                    &detail.reaction_groups,
                                    can_write,
                                    locked,
                                    cx,
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(t(locale, "launchpad.comments_title")),
                        )
                        .child(CountBadge::new(detail.comments_total as usize)),
                )
                .child(if comments_ui.is_empty() {
                    EmptyState::new()
                        .icon(YeziIcon::MessageSquare)
                        .title(t(locale, "launchpad.no_comments"))
                        .into_any_element()
                } else {
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .children(comments_ui)
                        .into_any_element()
                })
                .when(detail.has_next_page, |col| {
                    col.child(
                        Button::new("lp-disc-load-more")
                            .secondary()
                            .small()
                            .disabled(self.loading_more)
                            .label(SharedString::from(t(
                                locale,
                                "launchpad.load_more_comments",
                            )))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_more_comments(cx);
                            })),
                    )
                })
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // 匿名只读或锁定态隐藏可编辑发布框，仅展示只读提示或锁帖标签
        let footer = if can_write {
            let reply_label = self.reply_to.as_ref().map(|r| {
                t_args(
                    locale,
                    "launchpad.replying_to",
                    &[("login", r.target_login.as_str())],
                )
            });
            v_flex()
                .w_full()
                .px(px(20.0))
                .py(px(12.0))
                .gap(px(8.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .when_some(reply_label, |col, lbl| {
                    col.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.brand_primary)
                                    .child(lbl),
                            )
                            .child(
                                Button::new("lp-disc-cancel-reply")
                                    .ghost()
                                    .xsmall()
                                    .label(SharedString::from(t(locale, "launchpad.cancel_reply")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reply_to = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .gap(px(8.0))
                        .child(div().flex_1().child(Input::new(&self.composer_input)))
                        .child(
                            Button::new("lp-disc-send-btn")
                                .primary()
                                .icon(Icon::new(YeziIcon::Send).size(px(13.0)))
                                .label(SharedString::from(t(locale, "launchpad.send_comment")))
                                .disabled(self.sending_comment || self.draft_text.trim().is_empty())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_comment(window, cx);
                                })),
                        ),
                )
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .px(px(20.0))
                .py(px(10.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(if self.detail.as_ref().is_some_and(|d| d.locked) {
                            t(locale, "launchpad.locked_notice")
                        } else {
                            t(locale, "launchpad.login_bar")
                        }),
                )
                .child(
                    Button::new("lp-disc-footer-close")
                        .secondary()
                        .xsmall()
                        .label(SharedString::from(t(locale, "launchpad.close")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close(cx);
                        })),
                )
                .into_any_element()
        };

        ModalShell::new("yezi-launchpad-discussion-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(760.0))
            .max_height(Some(px(740.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}
