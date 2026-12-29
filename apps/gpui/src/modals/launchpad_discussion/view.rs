//! `LaunchpadDiscussionModal` 的渲染层（1:1 对齐 Tauri `LaunchpadDiscussionModal.tsx` 与 `DiscussionComposer.tsx`）。

use super::*;
use crate::components::app_card::CardFocus as _;
use crate::components::{format_stars, ActionButton, FloatingSurface as _, RevealOnFocus as _};
use crate::theme::motion::{EnterExt as _, ENTER_MENU};
use crate::views::launchpad::launchpad_card::format_launched_label;
use gpui_component::scroll::ScrollableElement as _;

fn reaction_label(name: &str, locale: Locale) -> SharedString {
    if reaction_from_name(name).is_some() {
        t(
            locale,
            &format!("launchpad.reaction_{}", name.to_ascii_lowercase()),
        )
        .to_owned()
        .into()
    } else {
        name.to_owned().into()
    }
}

/// 评论渲染上下文（层级、写权限、Maker 标识与 Markdown 资源）。
pub struct CommentCardContext<'a> {
    pub is_reply: bool,
    pub can_write: bool,
    pub locked: bool,
    pub maker_login: Option<&'a str>,
    pub now_secs: i64,
    pub repo_ctx: &'a MarkdownRepoContext,
    pub asset_cache: Option<&'a Entity<AssetImageCache>>,
}

impl LaunchpadDiscussionModal {
    fn composer_shortcut(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if !(mods.control || mods.platform) || mods.alt || mods.shift || event.is_held {
            return;
        }
        match key.key.as_str() {
            "b" => self.edit_composer(ComposerEdit::Bold, window, cx),
            "i" => self.edit_composer(ComposerEdit::Italic, window, cx),
            "enter" if !self.refreshing => self.send_comment(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn render_reaction_strip(
        &self,
        subject_id: &str,
        groups: &[LaunchpadReactionGroup],
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let picker_open = self.open_reaction_for.as_deref() == Some(subject_id);
        let busy = self.refreshing
            || self.reacting_subjects.contains(subject_id)
            || (self.detail.as_ref().is_some_and(|d| d.id == subject_id)
                && (self.upvoting_topic || self.card_vote_pending(cx)));
        let sid_trigger = subject_id.to_string();

        h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .when(!locked, |row| {
                let label = t(locale, "launchpad.add_reaction");
                let trigger =
                    Button::new(SharedString::from(format!("lp-react-trig-{subject_id}")))
                        .debug_selector(|| format!("lp-react-trig-{subject_id}"))
                        .small()
                        .size(px(24.0))
                        .rounded(px(12.0))
                        .secondary()
                        .icon(Icon::new(YeziIcon::SmilePlus).size(px(14.0)))
                        .aria_expanded(picker_open)
                        .disabled(busy)
                        .tooltip(label)
                        .accessibility_label(label);
                let picker = gpui_component::popover::Popover::new(SharedString::from(format!(
                    "lp-react-popup-{subject_id}"
                )))
                .appearance(false)
                .offset(px(6.0))
                .trigger(trigger)
                .open(picker_open)
                .on_open_change(cx.listener(move |this, &open, _, cx| {
                    if open {
                        if busy || !this.can_write(cx) {
                            if !busy {
                                this.nudge_login(cx);
                            }
                            return;
                        }
                        this.open_reaction_for = Some(sid_trigger.clone());
                    } else if this.open_reaction_for.as_ref() == Some(&sid_trigger) {
                        this.open_reaction_for = None;
                    }
                    cx.notify();
                }));
                row.child(picker.when(picker_open, |popover| {
                    let opts = REACTIONS.iter().map(|(_, name, emoji)| {
                        let reacted = groups
                            .iter()
                            .find(|g| g.content == *name)
                            .is_some_and(|g| g.viewer_has_reacted);
                        let sid = subject_id.to_owned();
                        let name = *name;
                        let label = reaction_label(name, locale);
                        h_flex()
                            .debug_selector(|| format!("lp-ropt-{subject_id}-{name}"))
                            .id(SharedString::from(format!("lp-ropt-{subject_id}-{name}")))
                            .card_focus(palette.focus_ring, label.clone())
                            .size(px(26.0))
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.lg)
                            .when(reacted, |d| d.bg(palette.brand_subtle))
                            .cursor_pointer()
                            .hover(|h| h.bg(palette.bg_fill_control_hover))
                            .tooltip(move |window, cx| {
                                Tooltip::new(label.clone()).build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_reaction_for = None;
                                this.toggle_reaction(sid.clone(), name, reacted, cx);
                                cx.notify();
                            }))
                            .child(*emoji)
                    });
                    popover.child(
                        h_flex()
                            .floating_surface(theme)
                            .p(px(4.0))
                            .gap(px(2.0))
                            .children(opts)
                            .slide_in("lp-react-enter", ENTER_MENU, px(-4.0)),
                    )
                }))
            })
            .children(groups.iter().filter(|g| g.count > 0).map(|g| {
                let sid_pill = subject_id.to_string();
                let content_s = g.content.clone();
                let reacted = g.viewer_has_reacted;
                let disabled = locked || busy;
                let label = reaction_label(&g.content, locale);
                h_flex()
                    .id(SharedString::from(format!(
                        "lp-rpill-{subject_id}-{}",
                        g.content
                    )))
                    .card_focus(palette.focus_ring, format!("{label} {}", g.count))
                    .tab_stop(!disabled)
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                    .h(px(24.0))
                    .px(px(8.0))
                    .gap(px(4.0))
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .border_color(if reacted {
                        palette.border_nav_active
                    } else {
                        palette.border_subtle
                    })
                    .bg(if reacted {
                        palette.brand_subtle
                    } else {
                        transparent_black()
                    })
                    .text_size(theme.typography.xs)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .text_color(if reacted {
                        palette.brand_primary
                    } else {
                        palette.text_secondary
                    })
                    .font_features(crate::components::count_badge::tabular_nums())
                    .when(disabled, |d| d.opacity(0.55).cursor_default())
                    .when(!disabled, |d| {
                        d.cursor_pointer()
                            .hover(|h| h.bg(palette.bg_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_reaction(sid_pill.clone(), &content_s, reacted, cx);
                            }))
                    })
                    .child(reaction_emoji(&g.content))
                    .child(g.count.to_string())
            }))
            .into_any_element()
    }

    fn render_comment_row(
        &self,
        comment: &LaunchpadDiscussionComment,
        thread_id: &str,
        is_first: bool,
        state: CommentCardContext<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let CommentCardContext {
            is_reply,
            can_write,
            locked,
            maker_login,
            now_secs,
            repo_ctx,
            asset_cache,
        } = state;
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let can_reply = can_write && !locked && !self.draft_needs_confirmation;
        let login = comment
            .author
            .as_ref()
            .map(|a| a.login.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t(locale, "launchpad.ghost_user").to_string());
        let raw_login = comment
            .author
            .as_ref()
            .map(|a| a.login.clone())
            .filter(|s| !s.is_empty());
        let author_label = if raw_login.is_some() {
            format!("@{login}")
        } else {
            login.clone()
        };
        let is_maker = raw_login
            .as_deref()
            .zip(maker_login)
            .is_some_and(|(a, m)| a.eq_ignore_ascii_case(m));
        let avatar_url = comment
            .author
            .as_ref()
            .map(|a| a.avatar_url.clone())
            .unwrap_or_default();
        let avatar_size = if is_reply { px(24.0) } else { px(32.0) };

        let cid_vote = comment.id.clone();
        let show_vote = !is_reply
            && self
                .detail
                .as_ref()
                .is_some_and(|d| d.viewer_can_upvote || d.auth_required_for_write);
        let voting = locked || self.refreshing || self.voting_comments.contains(&comment.id);
        let upvoted = comment.viewer_has_upvoted;
        let vote_label = t(
            locale,
            if upvoted {
                "launchpad.upvoted"
            } else {
                "launchpad.upvote"
            },
        );
        let thread_owned = thread_id.to_string();
        let reply_login = raw_login.clone().unwrap_or_default();
        let rel_time = format_relative_push_time(Some(&comment.created_at), locale, now_secs)
            .unwrap_or_else(|| comment.created_at.chars().take(10).collect());

        let md = MarkdownView::new(
            SharedString::from(format!("lp-cmt-md-{}", comment.id)),
            self.documents[&comment.id].clone(),
        )
        .repo_context(repo_ctx.clone())
        .compact(true)
        .when_some(asset_cache.cloned(), |v, cache| v.asset_cache(cache))
        .scrollable(false);

        let reactions_strip =
            self.render_reaction_strip(&comment.id, &comment.reaction_groups, locked, cx);
        let nested_ui: Vec<AnyElement> = comment
            .replies
            .iter()
            .enumerate()
            .map(|(rix, rep)| {
                self.render_comment_row(
                    rep,
                    thread_id,
                    rix == 0,
                    CommentCardContext {
                        is_reply: true,
                        can_write,
                        locked,
                        maker_login,
                        now_secs,
                        repo_ctx,
                        asset_cache,
                    },
                    cx,
                )
            })
            .collect();

        let avatar_login = raw_login.clone();
        let author_login = raw_login.clone();
        let avatar_el = div()
            .id(SharedString::from(format!("lp-cmt-av-{}", comment.id)))
            .flex_shrink_0()
            .when_some(avatar_login, |d, l| {
                d.card_focus(
                    palette.focus_ring,
                    t_args(locale, "launchpad.maker_profile", &[("login", &l)]),
                )
                .rounded_full()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    MakerHome::Profile(l.clone()).open(&this.app_store, cx);
                }))
            })
            .child(if raw_login.is_some() {
                CachedAvatar::new(login.clone(), avatar_size)
                    .maybe_src_url((!avatar_url.is_empty()).then_some(avatar_url.as_str()))
                    .into_any_element()
            } else {
                div()
                    .size(avatar_size)
                    .rounded_full()
                    .bg(palette.border_subtle)
                    .into_any_element()
            })
            .reveal_on_focus();

        h_flex()
            .w_full()
            .items_start()
            .gap(px(8.0))
            .when(is_reply, |d| d.pt(px(8.0)).pb(px(4.0)).px(px(4.0)))
            .when(!is_reply, |d| d.p(px(8.0)))
            .when(!is_reply && !is_first, |d| {
                d.border_t_1().border_color(palette.border_subtle)
            })
            .child(avatar_el)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(6.0))
                            .mb(px(2.0))
                            .text_size(theme.typography.xs)
                            .child(
                                div()
                                    .id(SharedString::from(format!("lp-cmt-author-{}", comment.id)))
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .when_some(author_login, |d, l| {
                                        d.text_focus(palette.focus_ring, author_label.clone())
                                            .rounded(theme.radii.xs)
                                            .cursor_pointer()
                                            .hover(|h| h.underline())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                MakerHome::Profile(l.clone())
                                                    .open(&this.app_store, cx);
                                            }))
                                    })
                                    .child(author_label),
                            )
                            .when(is_maker, |r| {
                                r.child(
                                    StatusTag::new(t(locale, "launchpad.maker_tag")).brand_accent(),
                                )
                            })
                            .child(div().text_color(palette.text_tertiary).child(rel_time))
                            .reveal_on_focus(),
                    )
                    .child(md)
                    .child(
                        // 操作顺序（对齐 Tauri）：顶层 Upvote → Reactions → Reply
                        h_flex()
                            .w_full()
                            .mt(px(6.0))
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .when(show_vote, |row| {
                                row.child(
                                    h_flex()
                                        .id(SharedString::from(format!("lp-cmt-up-{}", comment.id)))
                                        .debug_selector(|| format!("lp-cmt-up-{}", comment.id))
                                        .card_focus(palette.focus_ring, vote_label)
                                        .tab_stop(!voting)
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(vote_label).build(window, cx)
                                        })
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .gap(px(4.0))
                                        .items_center()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .bg(transparent_black())
                                        .text_size(theme.typography.xs)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .text_color(if upvoted {
                                            palette.brand_primary
                                        } else {
                                            palette.text_tertiary
                                        })
                                        .font_features(
                                            crate::components::count_badge::tabular_nums(),
                                        )
                                        .when(voting, |d| d.opacity(0.5).cursor_default())
                                        .when(!voting, |d| {
                                            d.cursor_pointer()
                                                .hover(|h| {
                                                    h.bg(palette.bg_hover)
                                                        .border_color(palette.border_subtle)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.toggle_comment_upvote(
                                                        cid_vote.clone(),
                                                        cx,
                                                    );
                                                }))
                                        })
                                        .child(Icon::new(YeziIcon::upvote(upvoted)).size(px(14.0)))
                                        .child(comment.upvote_count.to_string()),
                                )
                            })
                            .when(
                                self.detail.as_ref().is_some_and(|d| !d.id.is_empty()),
                                |row| row.child(reactions_strip),
                            )
                            .when(can_reply, |row| {
                                row.child(
                                    h_flex()
                                        .id(SharedString::from(format!(
                                            "lp-cmt-reply-{}",
                                            comment.id
                                        )))
                                        .debug_selector(|| format!("lp-cmt-reply-{}", comment.id))
                                        .card_focus(
                                            palette.focus_ring,
                                            t_args(
                                                locale,
                                                "launchpad.reply_to",
                                                &[("login", &reply_login)],
                                            ),
                                        )
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .gap(px(4.0))
                                        .items_center()
                                        .rounded_full()
                                        .text_size(theme.typography.xs)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .text_color(palette.text_tertiary)
                                        .cursor_pointer()
                                        .hover(|h| {
                                            h.bg(palette.bg_hover).text_color(palette.text_primary)
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if this.draft_needs_confirmation || !this.can_write(cx)
                                            {
                                                return;
                                            }
                                            this.reply_to = Some(ReplyTarget {
                                                thread_id: thread_owned.clone(),
                                                target_login: reply_login.clone(),
                                            });
                                            this.composer_preview = false;
                                            this.composer_popover = None;
                                            let input = this.composer_input.clone();
                                            input.update(cx, |st, cx| {
                                                if is_reply && !reply_login.is_empty() {
                                                    let prefix = format!("@{reply_login} ");
                                                    let current = st.value();
                                                    let draft = current.trim_start();
                                                    if !draft.get(..prefix.len()).is_some_and(|s| {
                                                        s.eq_ignore_ascii_case(&prefix)
                                                    }) {
                                                        this.draft_text =
                                                            format!("{prefix}{draft}");
                                                        st.set_value(
                                                            this.draft_text.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }
                                                st.focus(window, cx);
                                            });
                                            cx.notify();
                                        }))
                                        .child(Icon::new(YeziIcon::Reply).size(px(13.0)))
                                        .child(t(locale, "launchpad.reply")),
                                )
                            })
                            .reveal_on_focus(),
                    )
                    .when(!nested_ui.is_empty(), |col| {
                        col.child(
                            v_flex()
                                .w_full()
                                .mt(px(6.0))
                                .pl(px(12.0))
                                .border_l_2()
                                .border_color(palette.border_subtle)
                                .gap(px(2.0))
                                .children(nested_ui),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for LaunchpadDiscussionModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let store_snap = self.app_store.read(cx);
        let oauth = store_snap.library.oauth_user.clone();
        let icon_store = store_snap.icon_store();
        let catalog_summary = self
            .app_id
            .as_deref()
            .and_then(|id| store_snap.catalog.find_by_id(id))
            .cloned();
        let can_write = self.can_write(cx);
        let preview_doc = can_write.then(|| self.preview_document()).flatten();
        let asset_cache = AssetImageCache::try_global(cx);
        let repo_ctx = self.markdown_repo_context();
        let now_secs = crate::utils::time::now_epoch_secs();

        let fallback_web_url = format!(
            "https://github.com/{}/discussions/{}",
            self.discussion_repo, self.discussion_number
        );
        let web_url = self
            .detail
            .as_ref()
            .map(|d| d.url.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_web_url);

        // Hero 元数据解析：优先 LaunchpadEntry，其次 catalog_summary / detail
        let source = self.source.upgrade();
        let view = source.as_ref().map(|source| source.read(cx));
        let entry = view.and_then(|v| v.discussion_entry(self.app_id.as_deref()?));
        let is_starred = entry.is_some_and(|e| e.viewer_has_starred);
        let star_label = t(
            locale,
            if is_starred {
                "launchpad.unstar"
            } else {
                "launchpad.star"
            },
        );
        let star_count = entry.map(|e| format_stars(e.summary.core.stars));
        let star_busy = view
            .zip(entry)
            .is_none_or(|(v, e)| v.star_busy(&e.summary.core.id, cx));
        let display_name = entry
            .map(|e| e.summary.core.name.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| catalog_summary.as_ref().map(|s| s.core.name.clone()))
            .or_else(|| {
                self.detail
                    .as_ref()
                    .map(|d| d.title.clone())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| format!("{} #{}", self.discussion_repo, self.discussion_number));

        let badge_variant = entry
            .and_then(|e| {
                resolve_verified_badge_variant(
                    e.summary.core.is_verified,
                    e.summary.core.source.as_deref(),
                    e.summary.core.status.as_deref(),
                )
            })
            .or_else(|| {
                catalog_summary.as_ref().and_then(|s| {
                    resolve_verified_badge_variant(
                        s.core.is_verified,
                        s.core.source.as_deref(),
                        s.core.status.as_deref(),
                    )
                })
            });

        let bound = self.has_discussion();
        let is_spotlight = entry.is_some_and(|e| e.is_pinned);
        let maker_login = entry
            .map(|e| {
                if e.maker.login.trim().is_empty() {
                    e.summary.core.owner.clone()
                } else {
                    e.maker.login.clone()
                }
            })
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.detail
                    .as_ref()
                    .and_then(|d| d.author.as_ref().map(|a| a.login.clone()))
                    .filter(|s| !s.trim().is_empty())
            });
        // 清单作者按来源平台打开；只剩讨论信息时发帖人一定是 GitHub 用户。
        let maker_home = entry
            .map(MakerHome::of)
            .or_else(|| maker_login.clone().map(MakerHome::Profile));
        let maker_avatar = entry
            .map(|e| e.maker.avatar_url.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.detail
                    .as_ref()
                    .and_then(|d| d.author.as_ref().map(|a| a.avatar_url.clone()))
                    .filter(|s| !s.trim().is_empty())
            });
        let launched_label = entry
            .map(|e| format_launched_label(&e.launched_at, (now_secs * 1000) as f64, locale))
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.detail
                    .as_ref()
                    .and_then(|d| format_relative_push_time(Some(&d.created_at), locale, now_secs))
            });
        let category_label = entry
            .filter(|e| !e.summary.core.category.trim().is_empty())
            .map(|e| {
                localized_category_label(
                    &e.summary.core.category,
                    &e.summary.core.category_name,
                    locale,
                )
            })
            .or_else(|| {
                catalog_summary
                    .as_ref()
                    .filter(|s| !s.core.category.trim().is_empty())
                    .map(|s| {
                        localized_category_label(&s.core.category, &s.core.category_name, locale)
                    })
            });
        let maker_note = entry
            .map(|e| resolve_maker_note(e, locale))
            .filter(|s| !s.trim().is_empty());

        let is_github_app = entry
            .map(|e| {
                e.summary
                    .core
                    .forge
                    .as_deref()
                    .unwrap_or("github")
                    .eq_ignore_ascii_case("github")
            })
            .unwrap_or(true)
            && self.app_id.is_some();

        let topic_upvoted = self.detail.as_ref().map_or_else(
            || entry.is_some_and(|e| e.viewer_has_upvoted),
            |d| d.viewer_has_upvoted,
        );
        let vote_label = t(
            locale,
            if topic_upvoted {
                "launchpad.upvoted"
            } else {
                "launchpad.upvote"
            },
        );
        // 不支持原生顶帖的讨论仍可由 Core 以 👍 回应。两种入口共用同一忙态。
        let vote_disabled = self.card_vote_pending(cx)
            || self.refreshing
            || self.upvoting_topic
            || self
                .detail
                .as_ref()
                .is_none_or(|d| d.locked || self.reacting_subjects.contains(&d.id));
        let refresh_disabled = self.loading
            || self.refreshing
            || self.upvoting_topic
            || self.sending_comment
            || !self.voting_comments.is_empty()
            || !self.reacting_subjects.is_empty();
        let topic_upvote_count = self
            .detail
            .as_ref()
            .map(|d| d.upvote_count)
            .or_else(|| entry.map(|e| e.discussion_upvotes))
            .unwrap_or(0);

        let mut hero_icon = AppIconFrame::new(display_name.clone())
            .id("lp-disc-hero-icon")
            .size(AppIconFrameSize::Lg);
        if let Some(store) = icon_store {
            hero_icon = hero_icon.icon_store(store);
        }
        if let Some(entry) = entry {
            hero_icon = hero_icon.icon_source(&entry.summary.core.icon);
        }

        let invites = entry.filter(|e| bound && e.has_discussion() && self.same_discussion(e));
        let invite_button = |id: &'static str, label: &'static str, url: &str| {
            let url = url.to_owned();
            ActionButton::new(id, t(locale, label))
                .icon(YeziIcon::ExternalLink)
                .tooltip(url.clone())
                .on_click(cx.listener(move |_this, _, _, cx| {
                    let opened = crate::utils::external::try_open_external_url(&url, cx);
                    cx.spawn(async move |modal, cx| {
                        if !opened.await {
                            let _ = modal.update(cx, |modal, cx| {
                                modal.toast_error(
                                    t(locale, "launchpad.invite_open_failed").into(),
                                    cx,
                                );
                            });
                        }
                    })
                    .detach();
                }))
        };
        let web_url_hdr = web_url.clone();
        // 3 列 Hero 顶栏（对齐 Tauri .launchpad-dm-header）
        let header = h_flex()
            .w_full()
            .px(px(20.0))
            .py(px(16.0))
            .gap(px(16.0))
            .items_start()
            .child(hero_icon)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme.typography.xl)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(display_name),
                            )
                            .when_some(badge_variant, |r, v| {
                                r.child(VerifiedBadge::new(v).size(VerifiedBadgeSize::Sm))
                            })
                            .when(is_spotlight, |r| {
                                r.child(StatusTag::new(t(locale, "launchpad.spotlight_tag")))
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(4.0))
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .when_some(maker_login.clone(), |r, login| {
                                let av = maker_avatar.clone();
                                let home = maker_home.clone();
                                r.child(
                                    h_flex()
                                        .id("lp-disc-maker-link")
                                        .max_w_full()
                                        .min_w_0()
                                        .card_focus(
                                            palette.focus_ring,
                                            t_args(
                                                locale,
                                                "launchpad.maker_profile",
                                                &[("login", &login)],
                                            ),
                                        )
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_color(palette.text_secondary)
                                        .cursor_pointer()
                                        .hover(|h| h.text_color(palette.text_primary).underline())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(home) = &home {
                                                home.open(&this.app_store, cx);
                                            }
                                        }))
                                        .child(
                                            CachedAvatar::new(login.clone(), px(18.0))
                                                .maybe_src_url(av.as_deref()),
                                        )
                                        .child(
                                            div().min_w_0().truncate().child(format!("@{login}")),
                                        ),
                                )
                            })
                            .when_some(launched_label, |r, ts| r.child("·").child(ts))
                            .when_some(category_label, |r, cat| r.child("·").child(cat)),
                    )
                    .when_some(maker_note, |col, note| {
                        col.child(
                            div()
                                .mt(px(4.0))
                                .text_size(theme.typography.sm)
                                .line_height(relative(1.5))
                                .line_clamp(2)
                                .text_ellipsis()
                                .overflow_hidden()
                                .text_color(palette.text_secondary)
                                .child(note),
                        )
                    })
                    .child(
                        h_flex()
                            .mt(px(8.0))
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .when(self.app_id.is_some(), |r| {
                                r.child(
                                    ActionButton::new(
                                        "lp-disc-open-detail",
                                        t(locale, "launchpad.view_app_detail"),
                                    )
                                    .icon(YeziIcon::AppWindow)
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.open_app_detail(cx);
                                        },
                                    )),
                                )
                            })
                            .when_some(star_count.filter(|_| is_github_app), |r, count| {
                                let selector = format!("lp-disc-stars-{count}");
                                let star_accessible = format!("{star_label} {count}");
                                r.child(
                                    div().debug_selector(move || selector).child(
                                        ActionButton::new("lp-disc-star-btn", count)
                                            .disabled(star_busy)
                                            .icon(if is_starred {
                                                YeziIcon::StarFill
                                            } else {
                                                YeziIcon::Star
                                            })
                                            .icon_color(if is_starred {
                                                palette.accent_star
                                            } else {
                                                palette.text_secondary
                                            })
                                            .tooltip(star_label)
                                            .accessibility_label(star_accessible)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_app_star(cx);
                                            })),
                                    ),
                                )
                            })
                            .when(bound, |r| {
                                r.child(
                                    ActionButton::new(
                                        "lp-disc-open-web",
                                        t(locale, "launchpad.open_on_github"),
                                    )
                                    .icon(YeziIcon::ExternalLink)
                                    .on_click(
                                        move |_, _, cx| {
                                            crate::utils::external::open_external_url(
                                                &web_url_hdr,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                            })
                            .when_some(
                                invites.and_then(|e| e.qq_group_url.as_deref()),
                                |row, url| {
                                    row.child(invite_button(
                                        "lp-disc-join-qq",
                                        "launchpad.join_qq_group",
                                        url,
                                    ))
                                },
                            )
                            .when_some(
                                invites.and_then(|e| e.discord_invite_url.as_deref()),
                                |row, url| {
                                    row.child(invite_button(
                                        "lp-disc-join-discord",
                                        "launchpad.join_discord",
                                        url,
                                    ))
                                },
                            ),
                    ),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .when(bound, |row| {
                                row.child(
                                    modal_icon_button(
                                        "lp-disc-refresh",
                                        t(locale, "launchpad.refresh"),
                                        if self.refreshing {
                                            YeziIcon::LoaderCircle
                                        } else {
                                            YeziIcon::RefreshCw
                                        },
                                        palette.text_secondary,
                                        refresh_disabled,
                                        &theme,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !refresh_disabled {
                                                this.load_discussion(true, cx);
                                            }
                                        },
                                    )),
                                )
                            })
                            .child(
                                modal_icon_button(
                                    "lp-disc-close",
                                    t(locale, "launchpad.close"),
                                    YeziIcon::X,
                                    palette.text_secondary,
                                    false,
                                    &theme,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.close(cx);
                                    },
                                )),
                            ),
                    )
                    .when(bound, |side| {
                        side.child(
                            // 竖向顶帖按钮
                            v_flex()
                                .id("lp-topic-upvote-btn")
                                .debug_selector(|| format!("lp-disc-upvotes-{topic_upvote_count}"))
                                .card_focus(
                                    palette.focus_ring,
                                    format!("{vote_label} {topic_upvote_count}"),
                                )
                                .tab_stop(!vote_disabled)
                                .tooltip(move |window, cx| {
                                    Tooltip::new(vote_label).build(window, cx)
                                })
                                .w(px(56.0))
                                .h(px(58.0))
                                .items_center()
                                .justify_center()
                                .gap(px(2.0))
                                .rounded(theme.radii.lg)
                                .bg(palette.bg_fill_control)
                                .text_color(if topic_upvoted {
                                    palette.brand_primary
                                } else {
                                    palette.text_secondary
                                })
                                .when(vote_disabled, |d| d.opacity(0.55).cursor_default())
                                .when(!vote_disabled, |d| {
                                    d.cursor_pointer()
                                        .hover(|h| {
                                            h.bg(palette.bg_fill_control_hover)
                                                .text_color(palette.text_primary)
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_topic_upvote(cx);
                                        }))
                                })
                                .child(Icon::new(YeziIcon::upvote(topic_upvoted)).size(px(20.0)))
                                .child(
                                    div()
                                        .text_size(theme.typography.md)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .font_features(
                                            crate::components::count_badge::tabular_nums(),
                                        )
                                        .child(topic_upvote_count.to_string()),
                                ),
                        )
                    }),
            )
            .into_any_element();

        let body = if self.loading && self.detail.is_none() {
            v_flex()
                .w_full()
                .p(px(20.0))
                .gap(px(12.0))
                .child(skeleton_box(px(320.0).into(), px(22.0).into(), cx))
                .child(skeleton_box(relative(1.0).into(), px(100.0).into(), cx))
                .child(skeleton_box(relative(1.0).into(), px(80.0).into(), cx))
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            let err_url = web_url.clone();
            div()
                .w_full()
                .p(px(20.0))
                .child(
                    StatusBanner::new(NoticeTone::Error, err).action(
                        ActionButton::new(
                            "lp-disc-err-github",
                            t(locale, "launchpad.open_on_github"),
                        )
                        .icon(YeziIcon::ExternalLink)
                        .on_click(move |_, _, cx| {
                            crate::utils::external::open_external_url(&err_url, cx);
                        }),
                    ),
                )
                .into_any_element()
        } else if let Some(detail) = self.detail.as_ref() {
            let comments_total = detail.comments_total;
            let locked = detail.locked;
            let post_has_body = !detail.body.trim().is_empty();
            let post_time = format_relative_push_time(Some(&detail.created_at), locale, now_secs)
                .unwrap_or_else(|| detail.created_at.chars().take(10).collect());
            let topic_md = MarkdownView::new("lp-topic-body", self.documents[&detail.id].clone())
                .repo_context(repo_ctx.clone())
                .compact(true)
                .when_some(asset_cache.clone(), |v, c| v.asset_cache(c))
                .scrollable(false);

            let comments_ui: Vec<AnyElement> = detail
                .comments
                .iter()
                .enumerate()
                .map(|(ix, c)| {
                    self.render_comment_row(
                        c,
                        &c.id,
                        ix == 0,
                        CommentCardContext {
                            is_reply: false,
                            can_write,
                            locked,
                            maker_login: maker_login.as_deref(),
                            now_secs,
                            repo_ctx: &repo_ctx,
                            asset_cache: asset_cache.as_ref(),
                        },
                        cx,
                    )
                })
                .collect();

            let post_url = web_url.clone();
            v_flex()
                .debug_selector(|| "lp-disc-post".into())
                .w_full()
                .p(px(20.0))
                .gap(px(20.0))
                .child(
                    v_flex()
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .mb(px(8.0))
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(Icon::new(YeziIcon::MessageSquare).size(px(14.0)))
                                        .child(
                                            div()
                                                .font_weight(FONT_WEIGHT_MEDIUM)
                                                .text_color(palette.text_secondary)
                                                .child(t(locale, "launchpad.post_title")),
                                        ),
                                )
                                .child(post_time),
                        )
                        .child(if post_has_body {
                            topic_md.into_any_element()
                        } else {
                            h_flex()
                                .w_full()
                                .py(px(8.0))
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(theme.typography.sm)
                                        .text_color(palette.text_tertiary)
                                        .child(t(locale, "launchpad.read_on_github_hint")),
                                )
                                .child(
                                    ActionButton::new(
                                        "lp-post-empty-github",
                                        t(locale, "launchpad.open_on_github"),
                                    )
                                    .icon(YeziIcon::ExternalLink)
                                    .on_click(
                                        move |_, _, cx| {
                                            crate::utils::external::open_external_url(
                                                &post_url, cx,
                                            );
                                        },
                                    ),
                                )
                                .into_any_element()
                        })
                        .when(
                            !detail.id.is_empty()
                                && (!locked || detail.reaction_groups.iter().any(|g| g.count > 0)),
                            |post| {
                                post.child(div().w_full().mt(px(12.0)).child(
                                    self.render_reaction_strip(
                                        &detail.id,
                                        &detail.reaction_groups,
                                        locked,
                                        cx,
                                    ),
                                ))
                            },
                        ),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(12.0))
                        .child(
                            h_flex()
                                .debug_selector(|| {
                                    comments_total.map_or_else(
                                        || "lp-disc-comments".to_string(),
                                        |n| format!("lp-disc-comments-{n}"),
                                    )
                                })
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
                                .when_some(comments_total, |row, total| {
                                    row.child(CountBadge::new(total as usize))
                                }),
                        )
                        .child(if comments_ui.is_empty() {
                            v_flex()
                                .w_full()
                                .py(px(24.0))
                                .px(px(12.0))
                                .items_center()
                                .justify_center()
                                .gap(px(8.0))
                                .text_color(palette.text_tertiary)
                                .child(Icon::new(YeziIcon::MessageSquare).size(px(22.0)))
                                .child(
                                    div()
                                        .text_size(theme.typography.sm)
                                        .child(t(locale, "launchpad.no_comments")),
                                )
                                .into_any_element()
                        } else {
                            v_flex()
                                .w_full()
                                .gap(px(4.0))
                                .children(comments_ui)
                                .into_any_element()
                        })
                        .when(
                            detail.has_next_page
                                && detail.end_cursor.as_ref().is_some_and(|s| !s.is_empty()),
                            |col| {
                                col.child(
                                    h_flex().w_full().mt(px(12.0)).justify_center().child(
                                        ActionButton::new(
                                            "lp-disc-load-more",
                                            t(locale, "launchpad.load_more_comments"),
                                        )
                                        .disabled(self.loading_more)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.load_more_comments(cx);
                                            }),
                                        ),
                                    ),
                                )
                            },
                        ),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };

        // Footer: DiscussionComposer（Write/Preview + 8 工具栏 + 多行输入框）或匿名登录条
        let show_composer = can_write
            || (self.refreshing
                && oauth.as_ref().is_some_and(|u| !u.is_expired)
                && self
                    .detail
                    .as_ref()
                    .is_some_and(|d| !d.locked && !d.auth_required_for_write));
        let draft_notice = || {
            div()
                .text_size(theme.typography.sm)
                .text_color(palette.text_secondary)
                .child(t(locale, "launchpad.discussion_changed"))
        };
        let footer = if self.draft_needs_confirmation && show_composer {
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(draft_notice())
                .when(can_write, |row| {
                    row.child(
                        ActionButton::new(
                            "lp-disc-use-draft",
                            t(locale, "launchpad.discussion_use_draft"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.can_write(cx) {
                                return;
                            }
                            this.draft_needs_confirmation = false;
                            cx.notify();
                        })),
                    )
                })
                .into_any_element()
        } else if show_composer {
            let reply_label = self.reply_to.as_ref().map(|r| {
                t_args(
                    locale,
                    "launchpad.replying_to",
                    &[("login", r.target_login.as_str())],
                )
            });
            let is_replying = self.reply_to.is_some();
            let viewer_login = oauth.as_ref().map(|u| u.login.clone()).unwrap_or_default();
            let viewer_avatar = oauth
                .as_ref()
                .map(|u| u.avatar_url.clone())
                .filter(|s| !s.trim().is_empty());

            let tool_btn =
                |id: &'static str, icon: YeziIcon, tip_key: &'static str, active: bool| {
                    h_flex()
                        .id(id)
                        .card_focus(palette.focus_ring, t(locale, tip_key))
                        .aria_toggled(active.into())
                        .size(px(26.0))
                        .items_center()
                        .justify_center()
                        .rounded(theme.radii.xs)
                        .bg(if active {
                            palette.bg_fill_control
                        } else {
                            transparent_black()
                        })
                        .text_color(if active {
                            palette.text_primary
                        } else {
                            palette.text_secondary
                        })
                        .cursor_pointer()
                        .hover(|h| h.bg(palette.bg_hover).text_color(palette.text_primary))
                        .tooltip(move |window, cx| {
                            Tooltip::new(SharedString::from(t(locale, tip_key))).build(window, cx)
                        })
                        .child(Icon::new(icon).size(px(13.0)))
                };

            let format_buttons = [
                (
                    "lp-md-bold",
                    YeziIcon::Bold,
                    "launchpad.md_bold",
                    ComposerEdit::Bold,
                ),
                (
                    "lp-md-italic",
                    YeziIcon::Italic,
                    "launchpad.md_italic",
                    ComposerEdit::Italic,
                ),
                (
                    "lp-md-code",
                    YeziIcon::Code,
                    "launchpad.md_code",
                    ComposerEdit::Code,
                ),
                (
                    "lp-md-link",
                    YeziIcon::Link,
                    "launchpad.md_link",
                    ComposerEdit::Link,
                ),
                (
                    "lp-md-quote",
                    YeziIcon::Quote,
                    "launchpad.md_quote",
                    ComposerEdit::Quote,
                ),
                (
                    "lp-md-list",
                    YeziIcon::List,
                    "launchpad.md_list",
                    ComposerEdit::List,
                ),
            ]
            .into_iter()
            .map(|(id, icon, tip, edit)| {
                tool_btn(id, icon, tip, false).on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_composer(edit, window, cx);
                }))
            })
            .collect::<Vec<_>>();

            v_flex()
                .w_full()
                .gap(px(6.0))
                .when_some(reply_label, |col, lbl| {
                    col.child(
                        h_flex()
                            .w_full()
                            .pl(px(8.0))
                            .pr(px(4.0))
                            .py(px(2.0))
                            .rounded(theme.radii.xs)
                            .bg(palette.brand_subtle)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.brand_primary)
                                    .child(lbl),
                            )
                            .child(
                                h_flex()
                                    .id("lp-disc-cancel-reply")
                                    .card_focus(palette.focus_ring, t(locale, "launchpad.cancel_reply"))
                                    .size(px(20.0))
                                    .items_center()
                                    .justify_center()
                                    .rounded(theme.radii.xs)
                                    .text_color(palette.brand_primary)
                                    .cursor_pointer()
                                    .hover(|h| h.bg(palette.bg_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reply_to = None;
                                        cx.notify();
                                    }))
                                    .child(Icon::new(YeziIcon::X).size(px(12.0))),
                            ),
                    )
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(px(10.0))
                        .child(
                            CachedAvatar::new(viewer_login, px(28.0))
                                .maybe_src_url(viewer_avatar.as_deref()),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(6.0))
                                .child(
                                    v_flex()
                                        .w_full()
                                        .rounded(theme.radii.md)
                                        .border_1()
                                        .border_color(palette.border_default)
                                        .bg(palette.bg_input)
                                        .overflow_hidden()
                                        .child(
                                            // Write / Preview Tabs + 8 Markdown 工具按钮
                                            h_flex()
                                                .w_full()
                                                .px(px(6.0))
                                                .py(px(4.0))
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .border_b_1()
                                                .border_color(palette.border_subtle)
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .child(
                                                            h_flex()
                                                                .id("lp-composer-tab-write")
                                                                .card_focus(
                                                                    palette.focus_ring,
                                                                    t(locale, "launchpad.composer_write"),
                                                                )
                                                                .aria_toggled((!self.composer_preview).into())
                                                                .h(px(24.0))
                                                                .px(px(8.0))
                                                                .items_center()
                                                                .rounded(theme.radii.xs)
                                                                .bg(if !self.composer_preview {
                                                                    palette.bg_fill_control
                                                                } else {
                                                                    transparent_black()
                                                                })
                                                                .text_size(theme.typography.xs)
                                                                .font_weight(FONT_WEIGHT_MEDIUM)
                                                                .text_color(if !self.composer_preview {
                                                                    palette.text_primary
                                                                } else {
                                                                    palette.text_secondary
                                                                })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.composer_preview =
                                                                            false;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(t(
                                                                    locale,
                                                                    "launchpad.composer_write",
                                                                )),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .id("lp-composer-tab-preview")
                                                                .card_focus(
                                                                    palette.focus_ring,
                                                                    t(locale, "launchpad.composer_preview"),
                                                                )
                                                                .aria_toggled(self.composer_preview.into())
                                                                .h(px(24.0))
                                                                .px(px(8.0))
                                                                .items_center()
                                                                .rounded(theme.radii.xs)
                                                                .bg(if self.composer_preview {
                                                                    palette.bg_fill_control
                                                                } else {
                                                                    transparent_black()
                                                                })
                                                                .text_size(theme.typography.xs)
                                                                .font_weight(FONT_WEIGHT_MEDIUM)
                                                                .text_color(if self.composer_preview {
                                                                    palette.text_primary
                                                                } else {
                                                                    palette.text_secondary
                                                                })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.composer_preview =
                                                                            true;
                                                                        this.composer_popover =
                                                                            None;
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(t(
                                                                    locale,
                                                                    "launchpad.composer_preview",
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .children(format_buttons)
                                                        .child(
                                                            div()
                                                                .w(px(1.0))
                                                                .h(px(14.0))
                                                                .mx(px(3.0))
                                                                .bg(palette.border_subtle),
                                                        )
                                                        .child(
                                                            tool_btn(
                                                                "lp-md-image",
                                                                YeziIcon::Image,
                                                                "launchpad.md_image",
                                                                self.composer_popover
                                                                    == Some(ComposerPopover::Image),
                                                            )
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.composer_popover =
                                                                        if this.composer_popover
                                                                            == Some(
                                                                                ComposerPopover::Image,
                                                                            )
                                                                        {
                                                                            None
                                                                        } else {
                                                                            Some(
                                                                                ComposerPopover::Image,
                                                                            )
                                                                        };
                                                                    this.image_url_error = None;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                        )
                                                        .child(
                                                            tool_btn(
                                                                "lp-md-emoji",
                                                                YeziIcon::Smile,
                                                                "launchpad.md_emoji",
                                                                self.composer_popover
                                                                    == Some(ComposerPopover::Emoji),
                                                            )
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.composer_popover =
                                                                        if this.composer_popover
                                                                            == Some(
                                                                                ComposerPopover::Emoji,
                                                                            )
                                                                        {
                                                                            None
                                                                        } else {
                                                                            Some(
                                                                                ComposerPopover::Emoji,
                                                                            )
                                                                        };
                                                                    cx.notify();
                                                                },
                                                            )),
                                                        ),
                                                ),
                                        )
                                        .when(
                                            self.composer_popover == Some(ComposerPopover::Image),
                                            |box_el| {
                                                box_el.child(
                                                    v_flex()
                                                        .w_full()
                                                        .p(px(10.0))
                                                        .gap(px(6.0))
                                                        .bg(palette.bg_card)
                                                        .border_b_1()
                                                        .border_color(palette.border_subtle)
                                                        .child(
                                                            h_flex()
                                                                .w_full()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    div().flex_1().child(
                                                                        Input::new(
                                                                            &self.image_url_input,
                                                                        )
                                                                        .small(),
                                                                    ),
                                                                )
                                                                .child(
                                                                    div().w(px(160.0)).child(
                                                                        Input::new(
                                                                            &self.image_alt_input,
                                                                        )
                                                                        .small(),
                                                                    ),
                                                                )
                                                                .child(
                                                                    Button::new("lp-img-insert")
                                                                        .primary()
                                                                        .small()
                                                                        .label(SharedString::from(
                                                                            t(
                                                                                locale,
                                                                                "launchpad.image_insert",
                                                                            ),
                                                                        ))
                                                                        .on_click(cx.listener(
                                                                            |this, _, window, cx| {
                                                                                this.insert_image_from_popover(window, cx);
                                                                            },
                                                                        )),
                                                                ),
                                                        )
                                                        .when_some(
                                                            self.image_url_error.clone(),
                                                            |c, e| {
                                                                c.child(
                                                                    div()
                                                                        .text_size(
                                                                            theme.typography.xs,
                                                                        )
                                                                        .text_color(
                                                                            palette.status_danger,
                                                                        )
                                                                        .child(e),
                                                                )
                                                            },
                                                        ),
                                                )
                                            },
                                        )
                                        .when(
                                            self.composer_popover == Some(ComposerPopover::Emoji),
                                            |box_el| {
                                                box_el.child(
                                                    h_flex()
                                                        .w_full()
                                                        .flex_wrap()
                                                        .p(px(6.0))
                                                        .gap(px(2.0))
                                                        .bg(palette.bg_card)
                                                        .border_b_1()
                                                        .border_color(palette.border_subtle)
                                                        .children(
                                                            COMPOSER_EMOJIS.iter().enumerate().map(
                                                                |(eix, &em)| {
                                                                    h_flex()
                                                                        .id(("lp-comp-em", eix))
                                                                        .card_focus(palette.focus_ring, em)
                                                                        .size(px(26.0))
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .rounded(theme.radii.xs)
                                                                        .cursor_pointer()
                                                                        .hover(|h| {
                                                                            h.bg(palette.bg_hover)
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this,
                                                                                  _,
                                                                                  window,
                                                                                  cx| {
                                                                                this.edit_composer(ComposerEdit::Emoji(em), window, cx);
                                                                            },
                                                                        ))
                                                                        .child(em)
                                                                },
                                                            ),
                                                        ),
                                                )
                                            },
                                        )
                                        .child(if self.composer_preview {
                                            div()
                                                .w_full()
                                                .min_h(px(76.0))
                                                .max_h(px(220.0))
                                                .overflow_y_scrollbar()
                                                .id("lp-composer-preview-scroll")
                                                .p(px(10.0))
                                                .child(match preview_doc {
                                                    Some(doc) => MarkdownView::new("lp-composer-preview-md", doc)
                                                        .repo_context(repo_ctx.clone())
                                                        .compact(true)
                                                        .when_some(asset_cache.clone(), |v,c| v.asset_cache(c))
                                                        .scrollable(false)
                                                        .into_any_element(),
                                                    None => div()
                                                        .text_size(theme.typography.sm)
                                                        .text_color(palette.text_tertiary)
                                                        .child(t(locale, "launchpad.preview_empty"))
                                                        .into_any_element(),
                                                })
                                                .into_any_element()
                                        } else {
                                            div()
                                                .w_full()
                                                .min_h(px(76.0))
                                                .max_h(px(220.0))
                                                .capture_key_down(cx.listener(Self::composer_shortcut))
                                                .child(
                                                    Textarea::new(&self.composer_input)
                                                        .appearance(false),
                                                )
                                                .into_any_element()
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(t(locale, "launchpad.composer_hint")),
                                        )
                                        .child(
                                            ActionButton::new("lp-disc-send-btn", t(locale, if is_replying { "launchpad.send_reply" } else { "launchpad.send_comment" })).icon(YeziIcon::Send).primary()
                                                .disabled(
                                                    !can_write || self.sending_comment
                                                        || self.draft_text.trim().is_empty(),
                                                )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.send_comment(window, cx);
                                                })),
                                        ),
                                ),
                        ),
                )
                .into_any_element()
        } else {
            let is_locked = self.detail.as_ref().is_some_and(|d| d.locked);
            let join_url = web_url.clone();
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(if self.login_nudged && !is_locked {
                            palette.brand_primary
                        } else {
                            palette.text_tertiary
                        })
                        .child(if is_locked {
                            t(locale, "launchpad.locked_notice")
                        } else {
                            t(locale, "launchpad.login_bar")
                        }),
                )
                .when(!is_locked, |row| {
                    row.child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                ActionButton::new(
                                    "lp-disc-go-login",
                                    t(locale, "launchpad.go_login"),
                                )
                                .icon(YeziIcon::LogIn)
                                .primary()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.open_account_settings(cx);
                                    },
                                )),
                            )
                            .child(
                                ActionButton::new(
                                    "lp-disc-join-github",
                                    t(locale, "launchpad.join_on_github"),
                                )
                                .icon(YeziIcon::ExternalLink)
                                .on_click(move |_, _, cx| {
                                    crate::utils::external::open_external_url(&join_url, cx);
                                }),
                            ),
                    )
                })
                .into_any_element()
        };

        let body = v_flex()
            .w_full()
            .when(self.draft_needs_confirmation && !show_composer, |col| {
                col.child(draft_notice().px(px(20.0)).pt(px(20.0)))
            })
            .child(body);

        ModalShell::new("yezi-launchpad-discussion-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Lg)
            .fill_height()
            .flush()
            .custom_header(header)
            .body(body)
            .when(bound, |shell| shell.footer(footer))
    }
}
