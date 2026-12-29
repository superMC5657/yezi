import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../../i18n';
import { AppWindow, ArrowBigUp, ExternalLink, LogIn, MessageSquare, RefreshCw, Reply, SmilePlus, X } from 'lucide-react';
import type {
  LaunchpadDiscussionComment,
  LaunchpadEntry,
  LaunchpadReactionContent,
  LaunchpadReactionGroup,
  OAuthUser,
} from '../../types';
import { tauriApi } from '../../services/api';
import { notifyToast } from '../../useToasts';
import { AppIconFrame } from '../../components/AppIconFrame';
import { CachedAvatar } from '../../components/CachedAvatar';
import { CountBadge } from '../../components/CountBadge';
import { ModalShell } from '../../components/ModalShell';
import { VerifiedBadge, resolveVerifiedBadgeVariant } from '../../components/VerifiedBadge';
import { getCategoryLabel } from '../../utils/appHelper';
import { LaunchpadStarButton, formatLaunchedLabel, makerNoteFor } from './LaunchpadCard';
import { DiscussionComposer } from './DiscussionComposer';
import { DiscussionMarkdown } from './DiscussionMarkdown';
import { DISCUSSION_REACTIONS, formatRelativeTime, reactionEmoji } from './discussionFormat';
import { scrollBehavior } from '../../lib/motion';
import { useLaunchpadDiscussion } from './useLaunchpadDiscussion';
import { discussionLink, hasDiscussion, type LaunchpadFeedActions } from './useLaunchpadFeed';
import { discussionKey } from './useDiscussionWrites';

interface LaunchpadDiscussionModalProps {
  entry: LaunchpadEntry;
  oauthUser: OAuthUser | null;
  /** 广场写动作（Star、顶帖与讨论状态写回）：与卡片共用同一入口。 */
  actions: LaunchpadFeedActions;
  onClose: () => void;
  /** 在讨论之上叠开应用详情弹窗；关闭详情即回到讨论。 */
  onOpenDetail: (id: string) => void;
  onOpenDeveloper: (login: string) => void;
  /** 作者主页：GitHub 作者打开应用内主页，其他托管源打开对应网页。 */
  onOpenMaker: (entry: LaunchpadEntry) => void;
  onOpenAccount: () => void;
}

export const LaunchpadDiscussionModal: React.FC<LaunchpadDiscussionModalProps> = (props) => {
  // 同一项目改绑时只保留草稿文本，回复目标、回执和确认状态全部归当前讨论。
  const [draft, setDraft] = useState('');
  return <DiscussionPanel key={discussionKey(props.entry)} {...props} draft={draft} setDraft={setDraft} />;
};

const DiscussionPanel: React.FC<LaunchpadDiscussionModalProps & {
  draft: string;
  setDraft: React.Dispatch<React.SetStateAction<string>>;
}> = ({
  draft,
  setDraft,
  entry,
  oauthUser,
  actions,
  onClose,
  onOpenDetail,
  onOpenDeveloper,
  onOpenMaker,
  onOpenAccount,
}) => {
  const { t, i18n } = useTranslation();
  const titleId = useId();
  const panelRef = useRef<HTMLDivElement | null>(null);
  const [openReactionFor, setOpenReactionFor] = useState<string | null>(null);
  const openReactionRef = useRef<string | null>(null);
  openReactionRef.current = openReactionFor;
  const [confirmDraft, setConfirmDraft] = useState(() => Boolean(draft.trim()));
  const [replyTo, setReplyTo] = useState<{ threadId: string; targetLogin: string; seq: number } | null>(null);
  const [loginNudge, setLoginNudge] = useState(false);

  const app = entry.summary;
  const makerLogin = entry.maker.login || app.owner;
  const loggedIn = Boolean(oauthUser && !oauthUser.is_expired);
  const viewerLogin = loggedIn ? oauthUser?.login : undefined;
  const authKey = loggedIn ? `1:${oauthUser?.login ?? ''}` : '0';
  const discussion = useLaunchpadDiscussion({ entry, loggedIn, authKey, actions });
  const {
    detail,
    loading,
    refreshing,
    error,
    loadingMore,
    upvoting,
    upvoteCount,
    upvoted,
    votingComments,
    reactingSubjects,
    sending,
  } = discussion;
  const bound = hasDiscussion(entry);
  const isStarring = actions.isStarring(app.id);
  const canWrite = loggedIn && detail !== null && !detail.auth_required_for_write;
  const canConfirmDraft = confirmDraft && canWrite && !detail?.locked;
  const webUrl = bound ? detail?.url || discussionLink(entry) : null;
  const commentsTotal = detail?.comments_total ?? null;
  const isGithub = (app.forge || 'github') === 'github';
  const badgeVariant = resolveVerifiedBadgeVariant(app as { is_verified?: unknown; source?: unknown; status?: unknown });
  const note = makerNoteFor(entry, i18n.language);
  const launchedText = formatLaunchedLabel(entry.launched_at, t);
  const canUpvoteComments = detail ? detail.viewer_can_upvote || detail.auth_required_for_write : false;

  // 应用详情 / 开发者画像叠在讨论之上时，Esc 归最上层弹窗；本层 Esc 先收起表情面板。
  const handleEscape = () => {
    if (openReactionRef.current) setOpenReactionFor(null);
    else onClose();
  };

  useEffect(() => {
    if (!openReactionFor) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest?.('[data-reaction-picker]') || target?.closest?.('[data-reaction-trigger]')) return;
      setOpenReactionFor(null);
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [openReactionFor]);

  const openWeb = () => {
    if (webUrl) void tauriApi.openUrl(webUrl);
  };

  const inviteButton = (url: string | null | undefined, label: string) =>
    url ? (
      <button
        type="button"
        className="btn-fluent btn-secondary btn-compact"
        title={url}
        onClick={() => {
          void tauriApi.openUrl(url).catch(() => notifyToast(t('launchpad.invite_open_failed'), 'error'));
        }}
      >
        <ExternalLink size={13} strokeWidth={1.5} aria-hidden="true" />
        <span>{label}</span>
      </button>
    ) : null;

  const nudgeLogin = () => {
    setLoginNudge(true);
    if (detail?.locked) notifyToast(t('launchpad.login_required'), 'info');
  };

  const handleUpvote = () => {
    if (!canWrite) {
      nudgeLogin();
      return;
    }
    void discussion.toggleUpvote();
  };

  const handleToggleReaction = (subjectId: string, content: LaunchpadReactionContent, currentlyReacted: boolean) => {
    if (!canWrite) {
      nudgeLogin();
      return;
    }
    if (detail?.locked) return;
    setOpenReactionFor(null);
    void discussion.toggleReaction(subjectId, content, currentlyReacted);
  };

  const handleCommentUpvote = (c: LaunchpadDiscussionComment) => {
    if (!canWrite) {
      nudgeLogin();
      return;
    }
    if (canUpvoteComments) void discussion.toggleCommentUpvote(c);
  };

  const { sendComment } = discussion;
  const handleSend = useCallback(async () => {
    if (confirmDraft) return;
    const created = await sendComment(draft.trim(), replyTo?.threadId);
    if (!created) return;
    setDraft('');
    setReplyTo(null);
    window.setTimeout(() => {
      const nodes = panelRef.current?.querySelectorAll<HTMLElement>('.launchpad-comment') ?? [];
      Array.from(nodes)
        .find((n) => n.dataset.testid === `launchpad-comment-${created.id}`)
        ?.scrollIntoView?.({ behavior: scrollBehavior(), block: 'nearest' });
    }, 30);
  }, [confirmDraft, draft, replyTo, sendComment, setDraft]);

  const goLogin = () => {
    onClose();
    onOpenAccount();
  };

  const timeLabel = (iso: string) => {
    const rel = formatRelativeTime(iso, i18n.language);
    if (!rel) return null;
    const full = new Date(iso).toLocaleString(i18n.language);
    return (
      <time className="launchpad-comment-time" dateTime={iso} title={full}>
        {rel}
      </time>
    );
  };

  const startReply = (threadId: string, target: LaunchpadDiscussionComment, isReply: boolean) => {
    if (confirmDraft || !canWrite || detail?.locked) return;
    const targetLogin = target.author?.login ?? '';
    setReplyTo((prev) => ({ threadId, targetLogin, seq: (prev?.seq ?? 0) + 1 }));
    if (isReply && targetLogin) {
      setDraft((prev) => {
        const trimmed = prev.trimStart();
        if (!trimmed) return `@${targetLogin} `;
        if (trimmed.toLowerCase().startsWith(`@${targetLogin.toLowerCase()} `)) return prev;
        return `@${targetLogin} ${trimmed}`;
      });
    }
  };

  const renderReactions = (subjectId: string, groups: LaunchpadReactionGroup[] | undefined) => {
    const visible = (groups ?? []).filter((g) => g.count > 0);
    const pickerOpen = openReactionFor === subjectId;
    const busy = reactingSubjects.has(subjectId) || (detail?.id === subjectId && upvoting);
    const locked = Boolean(detail?.locked);
    if (locked && visible.length === 0) return null;
    return (
      <>
        {!locked && (
          <div className="launchpad-reaction-wrap">
            <button
              type="button"
              className={`launchpad-reaction-trigger${pickerOpen ? ' active' : ''}`}
              data-reaction-trigger
              data-testid={`launchpad-reaction-trigger-${subjectId}`}
              aria-expanded={pickerOpen}
              disabled={busy}
              title={t('launchpad.add_reaction')}
              aria-label={t('launchpad.add_reaction')}
              onClick={() => {
                if (!canWrite) {
                  nudgeLogin();
                  return;
                }
                setOpenReactionFor((cur) => (cur === subjectId ? null : subjectId));
              }}
            >
              <SmilePlus size={14} strokeWidth={1.5} aria-hidden="true" />
            </button>
            {pickerOpen && (
              <div
                className="popover-surface launchpad-reaction-popover"
                data-reaction-picker
                role="menu"
                aria-label={t('launchpad.add_reaction')}
              >
                {DISCUSSION_REACTIONS.map((item) => {
                  const current = visible.find((g) => g.content === item.content);
                  const reacted = Boolean(current?.viewer_has_reacted);
                  const label = t(item.labelKey);
                  return (
                    <button
                      key={item.content}
                      type="button"
                      className={`launchpad-reaction-opt${reacted ? ' active' : ''}`}
                      data-testid={`launchpad-reaction-opt-${subjectId}-${item.content}`}
                      aria-pressed={reacted}
                      title={label}
                      aria-label={label}
                      onClick={() => handleToggleReaction(subjectId, item.content, reacted)}
                    >
                      {item.emoji}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}
        {visible.map((g) => {
          const meta = DISCUSSION_REACTIONS.find((r) => r.content === g.content);
          const label = meta ? t(meta.labelKey) : g.content;
          return (
            <button
              key={g.content}
              type="button"
              className={`launchpad-reaction-pill${g.viewer_has_reacted ? ' active' : ''}`}
              data-testid={`launchpad-reaction-${subjectId}-${g.content}`}
              aria-pressed={g.viewer_has_reacted}
              disabled={locked || busy}
              title={label}
              aria-label={`${label} ${g.count}`}
              onClick={() => handleToggleReaction(subjectId, g.content, g.viewer_has_reacted)}
            >
              <span>{reactionEmoji(g.content)}</span>
              <span>{g.count}</span>
            </button>
          );
        })}
      </>
    );
  };

  const renderComment = (c: LaunchpadDiscussionComment, isReply: boolean, parentId?: string) => {
    const author = c.author;
    const profileLabel = author ? t('launchpad.maker_profile', { login: author.login }) : '';
    const isMaker = Boolean(author && author.login.toLowerCase() === makerLogin.toLowerCase());
    const voting = votingComments.has(c.id);
    const voteLabel = c.viewer_has_upvoted ? t('launchpad.upvoted') : t('launchpad.upvote');
    const threadId = isReply && parentId ? parentId : c.id;
    return (
      <li
        key={c.id}
        className={`launchpad-comment${isReply ? ' launchpad-comment-reply' : ''}${isMaker ? ' is-maker' : ''}`}
        data-testid={`launchpad-comment-${c.id}`}
      >
        <div className="launchpad-comment-avatar">
          {author ? (
            <button
              type="button"
              className="launchpad-avatar-btn"
              title={profileLabel}
              aria-label={profileLabel}
              onClick={() => onOpenDeveloper(author.login)}
            >
              <CachedAvatar src={author.avatar_url} login={author.login} size={isReply ? 24 : 32} />
            </button>
          ) : (
            <span className="launchpad-avatar-ghost" style={{ width: isReply ? 24 : 32, height: isReply ? 24 : 32 }} />
          )}
        </div>
        <div className="launchpad-comment-main">
          <div className="launchpad-comment-head">
            {author ? (
              <button
                type="button"
                className="launchpad-comment-author"
                title={profileLabel}
                onClick={() => onOpenDeveloper(author.login)}
              >
                @{author.login}
              </button>
            ) : (
              <span className="launchpad-comment-author">{t('launchpad.ghost_user')}</span>
            )}
            {isMaker && <span className="status-tag">{t('launchpad.maker_tag')}</span>}
            {c.created_at && timeLabel(c.created_at)}
          </div>
          <DiscussionMarkdown body={c.body} className="launchpad-comment-body" />
          <div className="launchpad-comment-actions">
            {!isReply && canUpvoteComments && (
              <button
                type="button"
                className={`launchpad-comment-vote${c.viewer_has_upvoted ? ' active' : ''}`}
                data-testid={`launchpad-comment-vote-${c.id}`}
                aria-pressed={c.viewer_has_upvoted}
                disabled={voting}
                title={voteLabel}
                aria-label={voteLabel}
                onClick={() => handleCommentUpvote(c)}
              >
                <ArrowBigUp
                  size={14}
                  strokeWidth={1.5}
                  fill={c.viewer_has_upvoted ? 'currentColor' : 'none'}
                  aria-hidden="true"
                />
                <span>{c.upvote_count}</span>
              </button>
            )}
            {detail?.id && renderReactions(c.id, c.reaction_groups)}
            {canWrite && !detail?.locked && !confirmDraft && (
              <button
                type="button"
                className="launchpad-comment-reply-btn"
                data-testid={`launchpad-comment-reply-${c.id}`}
                onClick={() => startReply(threadId, c, isReply)}
                aria-label={t('launchpad.reply_to', { login: author?.login ?? '' })}
              >
                <Reply size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('launchpad.reply')}</span>
              </button>
            )}
          </div>
          {c.replies.length > 0 && (
            <ul className="launchpad-replies">{c.replies.map((r) => renderComment(r, true, c.id))}</ul>
          )}
        </div>
      </li>
    );
  };

  const upvoteLabel = upvoted ? t('launchpad.upvoted') : t('launchpad.upvote');
  const starLabel = entry.viewer_has_starred ? t('launchpad.unstar') : t('launchpad.star');

  // 讨论是父级弹窗（sub 层）：从中打开的应用详情 / 开发者主页叠在其上。
  return (
    <ModalShell
      layer="sub"
      onClose={onClose}
      onEscape={handleEscape}
      panelRef={panelRef}
      fillHeight
      panelClassName="launchpad-discussion-modal"
      ariaLabelledBy={titleId}
    >
      <header className="modal-header modal-header-hero launchpad-dm-header">
        <AppIconFrame size="lg" icon={app.icon} name={app.name} />
        <div className="launchpad-dm-heading">
          <div className="launchpad-dm-title">
            <h3 id={titleId} className="modal-hero-title">{app.name}</h3>
            {badgeVariant === 'verified' && <VerifiedBadge size="sm" variant="verified" />}
            {badgeVariant === 'local' && <VerifiedBadge size="sm" variant="local" />}
            {entry.is_pinned && <span className="status-tag">{t('launchpad.spotlight_tag')}</span>}
          </div>
          <div className="launchpad-dm-meta">
            <button
              type="button"
              className="launchpad-maker-link"
              title={t('launchpad.maker_profile', { login: makerLogin })}
              aria-label={t('launchpad.maker_profile', { login: makerLogin })}
              onClick={() => onOpenMaker(entry)}
            >
              <CachedAvatar src={entry.maker.avatar_url} login={makerLogin} size={18} />
              <span>@{makerLogin}</span>
            </button>
            {launchedText && <span>· {launchedText}</span>}
            <span>· {getCategoryLabel(app.category, app.category_name, t)}</span>
          </div>
          {note && (
            <p className="launchpad-dm-note" title={note}>
              {note}
            </p>
          )}
          <div className="launchpad-dm-actions">
            <button
              type="button"
              className="btn-fluent btn-secondary btn-compact"
              data-testid="launchpad-open-detail"
              onClick={() => onOpenDetail(app.id)}
            >
              <AppWindow size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>{t('launchpad.view_app_detail')}</span>
            </button>
            {isGithub && (
              <LaunchpadStarButton
                starred={entry.viewer_has_starred}
                stars={app.stars}
                disabled={isStarring}
                label={starLabel}
                onClick={() => void actions.toggleStar(entry)}
              />
            )}
            {webUrl && (
              <button
                type="button"
                className="btn-fluent btn-secondary btn-compact"
                title={t('launchpad.open_on_github')}
                onClick={openWeb}
              >
                <ExternalLink size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('launchpad.open_on_github')}</span>
              </button>
            )}
            {bound && inviteButton(entry.qq_group_url, t('launchpad.join_qq_group'))}
            {bound && inviteButton(entry.discord_invite_url, t('launchpad.join_discord'))}
          </div>
        </div>
        <div className="launchpad-dm-side">
          <div className="launchpad-dm-side-top">
            {bound && (
              <button
                type="button"
                className="modal-header-btn"
                data-testid="launchpad-discussion-refresh"
                title={t('launchpad.refresh')}
                aria-label={t('launchpad.refresh')}
                disabled={loading || refreshing}
                onClick={() => void discussion.refresh()}
              >
                <RefreshCw
                  size={14}
                  strokeWidth={1.5}
                  aria-hidden="true"
                  className={loading || refreshing ? 'icon-spin' : ''}
                />
              </button>
            )}
            <button
              type="button"
              className="modal-header-btn modal-close-btn"
              title={t('launchpad.close')}
              aria-label={t('launchpad.close')}
              onClick={onClose}
            >
              <X size={14} strokeWidth={1.5} aria-hidden="true" />
            </button>
          </div>
          {bound && (
            <button
              type="button"
              className={`launchpad-vote-box${upvoted ? ' active' : ''}`}
              data-testid="launchpad-discussion-upvote"
              aria-pressed={upvoted}
              disabled={loading || refreshing || upvoting}
              title={upvoteLabel}
              aria-label={upvoteLabel}
              onClick={handleUpvote}
            >
              <ArrowBigUp
                size={20}
                strokeWidth={1.5}
                fill={upvoted ? 'currentColor' : 'none'}
                aria-hidden="true"
              />
              <span>{upvoteCount}</span>
            </button>
          )}
        </div>
      </header>

      <div className="launchpad-dm-body">
        {confirmDraft && !canConfirmDraft && (
          <p className="launchpad-modal-muted" role="status">{t('launchpad.discussion_changed')}</p>
        )}
        {loading ? (
          <div className="launchpad-dm-skeleton" role="status" aria-label={t('launchpad.loading_discussion')}>
            <span />
            <span />
            <span />
          </div>
        ) : error ? (
          <div className="launchpad-modal-status">
            <p>{t('launchpad.load_failed', { error })}</p>
            <button type="button" className="btn-fluent btn-secondary btn-compact" onClick={openWeb}>
              {t('launchpad.open_on_github')}
            </button>
          </div>
        ) : detail ? (
          <>
            <article className="launchpad-dm-post">
              <div className="launchpad-dm-post-head">
                <MessageSquare size={14} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('launchpad.post_title')}</span>
                {detail.created_at && timeLabel(detail.created_at)}
              </div>
              {detail.body ? (
                <DiscussionMarkdown body={detail.body} className="launchpad-discussion-body" />
              ) : (
                <div className="launchpad-modal-status">
                  <p>{t('launchpad.read_on_github_hint')}</p>
                  <button type="button" className="btn-fluent btn-secondary btn-compact" onClick={openWeb}>
                    {t('launchpad.open_on_github')}
                  </button>
                </div>
              )}
              {detail.id && (
                <div className="launchpad-post-reactions">
                  {renderReactions(detail.id, detail.reaction_groups)}
                </div>
              )}
            </article>
            <h4 className="launchpad-comments-title">
              <span>{t('launchpad.comments_title')}</span>
              {commentsTotal !== null && <CountBadge value={commentsTotal} />}
            </h4>
            {detail.comments.length === 0 ? (
              <div className="launchpad-comments-empty">
                <MessageSquare size={22} strokeWidth={1.25} aria-hidden="true" />
                <p>{t('launchpad.no_comments')}</p>
              </div>
            ) : (
              <ul className="launchpad-comments">{detail.comments.map((c) => renderComment(c, false))}</ul>
            )}
            {detail.has_next_page && detail.end_cursor && (
              <button
                type="button"
                className="btn-fluent btn-secondary btn-compact launchpad-load-more"
                disabled={loadingMore}
                onClick={() => void discussion.loadMore()}
              >
                {t('launchpad.load_more_comments')}
              </button>
            )}
          </>
        ) : null}
      </div>

      {bound && (
        <footer className="launchpad-dm-footer">
          {canConfirmDraft ? (
            <div className="launchpad-login-bar" role="status">
              <span>{t('launchpad.discussion_changed')}</span>
              <button type="button" className="btn-fluent btn-secondary btn-compact" onClick={() => setConfirmDraft(false)}>
                {t('launchpad.discussion_use_draft')}
              </button>
            </div>
          ) : detail?.locked ? (
            <p className="launchpad-modal-muted">{t('launchpad.locked_notice')}</p>
          ) : loading && loggedIn ? null : canWrite ? (
            <DiscussionComposer
              draft={draft}
              onDraftChange={setDraft}
              sending={sending}
              onSend={() => void handleSend()}
              viewerLogin={viewerLogin}
              viewerAvatar={oauthUser?.avatar_url ?? undefined}
              replyToLogin={replyTo ? replyTo.targetLogin : null}
              replyKey={replyTo?.seq}
              onCancelReply={() => setReplyTo(null)}
            />
          ) : (
            <div className={`launchpad-login-bar${loginNudge ? ' nudged' : ''}`} data-testid="launchpad-login-bar">
              <span>{t('launchpad.login_bar')}</span>
              <button type="button" className="btn-fluent btn-primary btn-compact" onClick={goLogin}>
                <LogIn size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>{t('launchpad.go_login')}</span>
              </button>
              <button type="button" className="btn-fluent btn-secondary btn-compact" onClick={openWeb}>
                {t('launchpad.join_on_github')}
              </button>
            </div>
          )}
        </footer>
      )}
    </ModalShell>
  );
};
