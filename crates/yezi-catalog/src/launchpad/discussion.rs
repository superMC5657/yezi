//! 广场讨论读写：已登录 GraphQL、未登录匿名 REST 只读降级；读写结果写透本地脉冲表，
//! 写操作成功后由本模块失效对应的匿名 REST `ETag Cache`。

use super::social::VerifiedTopic;
use super::{
    LaunchpadDiscussionComment, LaunchpadDiscussionDetail, LaunchpadReactionResult,
    LaunchpadUpvoteResult,
};
use crate::db::{Database, LaunchpadDiscussionUpsert};
use crate::github::discussions::{self as gd, AnonCacheScope};
use std::sync::Mutex;

/// 已校验的讨论坐标（双段 GitHub `owner/repo` + 正整数编号）。
#[derive(Debug, Clone)]
struct DiscussionTarget {
    owner: String,
    repo: String,
    number: u64,
}

impl DiscussionTarget {
    fn parse(discussion_repo: &str, discussion_number: u64) -> Result<Self, String> {
        let (owner, repo) = gd::validate_discussion_repo(discussion_repo)?;
        let number = gd::validate_discussion_number(discussion_number)?;
        Ok(Self {
            owner,
            repo,
            number,
        })
    }

    fn as_ref(&self) -> gd::DiscussionRef<'_> {
        gd::DiscussionRef {
            owner: &self.owner,
            repo: &self.repo,
            number: self.number,
        }
    }

    fn coord(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

/// 讨论读写上下文：数据库、HTTP Client、GitHub API 基址与当前登录令牌。
pub struct LaunchpadDiscussions<'a> {
    pub db: &'a Mutex<Database>,
    pub client: reqwest::Client,
    pub api_base: &'a str,
    pub request: super::social::SocialRequest<'a>,
}

enum Receipt<'a> {
    Read,
    TopicWrite(&'a str),
    CommentWrite,
}

impl LaunchpadDiscussions<'_> {
    fn authed(&self, login_hint: &str) -> Result<gd::DiscussionClient<'_>, String> {
        let token = self
            .request
            .token
            .as_deref()
            .ok_or_else(|| login_hint.to_string())?;
        Ok(gd::DiscussionClient {
            client: &self.client,
            api_base: self.api_base,
            token,
        })
    }

    fn with_db(&self, f: impl FnOnce(&Database)) {
        if let Ok(db) = self.db.lock() {
            f(&db);
        }
    }

    fn current(&self, target: &DiscussionTarget) -> bool {
        self.request
            .current(&super::social::thread_key(&target.coord(), target.number))
            && self
                .db
                .lock()
                .is_ok_and(|db| self.request.check(&db).is_ok())
    }

    fn check_topic(&self, key: &str, expected: &str) -> Result<(), String> {
        if self
            .request
            .verified_node(key)
            .is_none_or(|node| node.id != expected)
        {
            return Err("讨论已变化，请刷新后重试".into());
        }
        Ok(())
    }

    fn publish(
        &self,
        target: &DiscussionTarget,
        receipt: Receipt<'_>,
        update: impl FnOnce(&Database),
    ) -> Result<(), String> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        self.request.check(&db)?;
        let key = super::social::thread_key(&target.coord(), target.number);
        match receipt {
            Receipt::Read if !self.request.current(&key) => return Err("Discussion changed".into()),
            Receipt::TopicWrite(id) => self.check_topic(&key, id)?,
            Receipt::Read | Receipt::CommentWrite => {}
        }
        self.request.publish(key);
        update(&db);
        Ok(())
    }

    fn invalidate(&self, target: &DiscussionTarget, scope: AnonCacheScope) {
        self.with_db(|db| gd::invalidate_anonymous_cache(db, target.as_ref(), scope));
    }

    /// 清单与本地快照可能带有旧帖节点。冲突时等待用户刷新确认，不能把本次操作转给另一帖。
    async fn resolve_topic(
        &self,
        ctx: gd::DiscussionClient<'_>,
        target: &DiscussionTarget,
        hint: Option<&str>,
    ) -> Result<VerifiedTopic, String> {
        let key = super::social::thread_key(&target.coord(), target.number);
        let cached = {
            let db = self.db.lock().map_err(|e| e.to_string())?;
            self.request.check(&db)?;
            self.request.verified_node(&key)
        };
        let resolved = if let Some(topic) = cached {
            topic
        } else {
            let (id, locked, can_upvote) = gd::resolve_discussion_node(ctx, target.as_ref())
                .await
                .map_err(gd::GqlError::into_message)?;
            let db = self.db.lock().map_err(|e| e.to_string())?;
            self.request.check(&db)?;
            if !self.request.current(&key)
                || self
                    .request
                    .verified_node(&key)
                    .is_some_and(|topic| topic.id != id)
            {
                return Err("讨论已变化，请刷新后重试".into());
            }
            let topic = VerifiedTopic {
                id,
                locked,
                can_upvote,
            };
            self.request.remember_node(key, topic.clone());
            topic
        };
        if hint
            .map(str::trim)
            .is_some_and(|id| !id.is_empty() && id != resolved.id)
        {
            return Err("讨论已变化，请刷新后重试".into());
        }
        Ok(resolved)
    }

    /// 读取讨论：已登录 GraphQL（首页结果回写脉冲表）；未登录仅首页走匿名 REST，
    /// 回写后以库内合并值夹紧顶帖数，续页返回非 stale 的空壳（续页需登录）。
    pub async fn get(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        cursor: Option<&str>,
        force_refresh: bool,
    ) -> Result<LaunchpadDiscussionDetail, String> {
        let target = &DiscussionTarget::parse(discussion_repo, discussion_number)?;
        let cursor = cursor.filter(|c| !c.trim().is_empty());
        let is_first_page = cursor.is_none();
        if is_first_page {
            self.request
                .reserve_read(super::social::thread_key(&target.coord(), target.number));
        }
        if let Ok(ctx) = self.authed("") {
            let mut detail =
                gd::fetch_discussion_authed(ctx, target.as_ref(), cursor, || self.current(target))
                    .await
                    .map_err(gd::GqlError::into_message)?;
            if detail.number != target.number {
                return Err("讨论编号与请求不符".into());
            }
            if is_first_page {
                self.publish(target, Receipt::Read, |db| {
                    self.request.remember_node(
                        super::social::thread_key(&target.coord(), target.number),
                        VerifiedTopic {
                            id: detail.id.clone(),
                            locked: detail.locked,
                            can_upvote: detail.viewer_can_upvote,
                        },
                    );
                    let resolved = db.merge_launchpad_discussion_state(
                        &LaunchpadDiscussionUpsert {
                            discussion_repo: target.coord(),
                            discussion_number: target.number,
                            node_id: (!detail.id.is_empty()).then(|| detail.id.clone()),
                            upvote_count: detail.upvote_count,
                            authoritative_upvotes: true,
                            comments_count: detail.comments_total,
                            viewer_has_upvoted: Some(detail.viewer_has_upvoted),
                            stars: None,
                            forks: None,
                            latest_version: None,
                            synced_at: crate::now_secs(),
                        },
                        detail.comments_minimum,
                    );
                    if let Ok(total) = resolved {
                        detail.comments_total = total;
                    }
                })?;
            }
            return Ok(detail);
        }
        if !is_first_page {
            let mut shell = gd::degraded_shell(&target.owner, &target.repo, target.number);
            shell.is_stale = false;
            return Ok(shell);
        }
        let (mut detail, authoritative_upvotes) = gd::fetch_discussion_anonymous(
            self.db,
            &self.client,
            Some(self.api_base),
            &target.owner,
            &target.repo,
            target.number,
            force_refresh,
        )
        .await;
        if !detail.is_stale && !detail.id.is_empty() {
            self.publish(target, Receipt::Read, |db| {
                let resolved = db.merge_launchpad_discussion_state(
                    &LaunchpadDiscussionUpsert {
                        discussion_repo: target.coord(),
                        discussion_number: target.number,
                        node_id: Some(detail.id.clone()),
                        upvote_count: detail.upvote_count,
                        authoritative_upvotes,
                        comments_count: detail.comments_total,
                        viewer_has_upvoted: None,
                        stars: None,
                        forks: None,
                        latest_version: None,
                        synced_at: crate::now_secs(),
                    },
                    detail.comments_minimum,
                );
                if let Ok(total) = resolved {
                    detail.comments_total = total;
                }
                if let Ok(Some(st)) =
                    db.get_launchpad_discussion_state(&target.coord(), target.number)
                {
                    detail.upvote_count = st.upvote_count;
                }
            })?;
        }
        Ok(detail)
    }

    /// 发表评论或回复：评论数写透脉冲表，失效主帖与评论匿名缓存。
    pub async fn add_comment(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        discussion_id: Option<&str>,
        body: &str,
        reply_to_id: Option<&str>,
    ) -> Result<LaunchpadDiscussionComment, String> {
        let ctx = self.authed("请先登录 GitHub 账号后再发表评论")?;
        let target = &DiscussionTarget::parse(discussion_repo, discussion_number)?;
        gd::validate_comment_body(body)?;
        let topic = self.resolve_topic(ctx, target, discussion_id).await?;
        if topic.locked {
            return Err("该讨论已被维护者锁定，无法发表评论".into());
        }
        let discussion_id = Some(topic.id.as_str());
        let mut comment = gd::add_comment(
            ctx,
            target.as_ref(),
            discussion_id,
            body,
            reply_to_id,
            || self.current(target),
        )
        .await?;
        self.publish(target, Receipt::TopicWrite(&topic.id), |db| {
            comment.comments_total = comment
                .comments_total
                .filter(|&n| n >= comment.comments_minimum);
            if let Some(total) = comment.comments_total {
                let _ = db.upsert_launchpad_discussion_state(&LaunchpadDiscussionUpsert {
                    discussion_repo: target.coord(),
                    discussion_number: target.number,
                    node_id: discussion_id.map(str::to_string),
                    upvote_count: 0,
                    authoritative_upvotes: false,
                    comments_count: Some(total),
                    viewer_has_upvoted: None,
                    stars: None,
                    forks: None,
                    latest_version: None,
                    synced_at: crate::now_secs(),
                });
            } else {
                comment.comments_total = db
                    .record_launchpad_comment_with_minimum(
                        &target.coord(),
                        target.number,
                        discussion_id,
                        comment.comments_minimum,
                        crate::now_secs(),
                    )
                    .ok()
                    .flatten();
            }
        })?;
        self.invalidate(target, AnonCacheScope::All);
        Ok(comment)
    }

    /// 主帖顶帖 / 取消：原生 Upvote 优先、受限回退 👍 Reaction；结果写透脉冲表，失效主帖匿名缓存。
    pub async fn toggle_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        subject_id: Option<&str>,
        currently_upvoted: bool,
    ) -> Result<LaunchpadUpvoteResult, String> {
        let ctx = self.authed("请先登录 GitHub 账号后再顶帖")?;
        let target = &DiscussionTarget::parse(discussion_repo, discussion_number)?;
        let topic = self.resolve_topic(ctx, target, subject_id).await?;
        let result =
            gd::vote_on_resolved_topic(ctx, &topic.id, topic.can_upvote, currently_upvoted, || {
                let db = self.db.lock().map_err(|e| e.to_string())?;
                self.request.check(&db)?;
                let key = super::social::thread_key(&target.coord(), target.number);
                self.check_topic(&key, &topic.id)
            })
            .await?;
        self.publish(target, Receipt::TopicWrite(&topic.id), |db| {
            let _ = db.record_launchpad_upvote(
                &target.coord(),
                target.number,
                &result.subject_id,
                result.upvote_count,
                result.viewer_has_upvoted,
                crate::now_secs(),
            );
        })?;
        self.invalidate(target, AnonCacheScope::Discussion);
        Ok(result)
    }

    /// 一级评论顶帖 / 取消：不写脉冲表，仅失效评论匿名缓存。
    pub async fn toggle_comment_upvote(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        comment_id: &str,
        currently_upvoted: bool,
    ) -> Result<LaunchpadUpvoteResult, String> {
        let ctx = self.authed("请先登录 GitHub 账号后再顶帖")?;
        let target = &DiscussionTarget::parse(discussion_repo, discussion_number)?;
        let result = gd::toggle_comment_upvote(ctx, comment_id, currently_upvoted).await?;
        self.publish(target, Receipt::CommentWrite, |_| {})?;
        self.invalidate(target, AnonCacheScope::Comments);
        Ok(result)
    }

    /// 主帖 / 评论（含二级回复）Emoji Reaction 切换：失效主帖与评论匿名缓存。
    pub async fn toggle_reaction(
        &self,
        discussion_repo: &str,
        discussion_number: u64,
        subject_id: &str,
        content: &str,
        currently_reacted: bool,
    ) -> Result<LaunchpadReactionResult, String> {
        let ctx = self.authed("请先登录 GitHub 账号后再添加表情回应")?;
        let target = &DiscussionTarget::parse(discussion_repo, discussion_number)?;
        let write = if subject_id.trim().starts_with("D_") {
            gd::validate_discussion_subject_id(subject_id)?;
            gd::validate_reaction_content(content)?;
            self.resolve_topic(ctx, target, Some(subject_id)).await?;
            Receipt::TopicWrite(subject_id.trim())
        } else {
            Receipt::CommentWrite
        };
        let receipt = gd::toggle_reaction(ctx, subject_id, content, currently_reacted).await?;
        self.publish(target, write, |db| {
            if let Some(vote) = &receipt.topic_vote {
                let _ = db.record_launchpad_upvote(
                    &target.coord(),
                    target.number,
                    &vote.subject_id,
                    vote.upvote_count,
                    vote.viewer_has_upvoted,
                    crate::now_secs(),
                );
            }
        })?;
        self.invalidate(target, AnonCacheScope::All);
        Ok(receipt)
    }
}
