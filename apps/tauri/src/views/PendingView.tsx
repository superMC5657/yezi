import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { CountLabel } from '../components/CountBadge';
import { EmptyState } from '../components/EmptyState';
import { PageHeader } from '../components/PageHeader';
import type { FeedbackEntry } from '../components/useFeedbackState';
import { useReportPlatformCounts } from '../app/hooks/useReportPlatformCounts';
import { useTranslation } from 'react-i18next';
import '../i18n';
import '../styles/components-manage.css';
import '../styles/components-pending.css';
import { Inbox, Plus } from 'lucide-react';
import { ViewShell, resolvePlatformReset } from './ViewShell';
import { libraryFields, useAppContextProps, type AppContextProps } from '../app/AppContext';
import type { CustomAppsStore } from '../app/hooks/useCustomApps';
import { PLATFORM_IDS, matchPlatformSet, type PlatformId } from '../lib/platformFilter';
import {
  PENDING_EMPTY_DRAFT,
  PENDING_GROUP_ORDER,
  entryGroup,
  type CustomDraftEntry,
  type PendingDraftErrors,
  type PendingDraftItem,
  type PendingGroupId,
} from './pending/draftModel';
import { runSubmitPrefillFlow } from './pending/submitPrefillFlow';
import { errorMessage, reportCommitted } from './pending/reportCommitted';
import { validateDraft } from './pending/usePendingDraftEditor';
import type { ShowToast } from '../types';
import { PendingDraftDialog } from './pending/PendingDraftDialog';
import { PendingIssueDialog } from './pending/PendingIssueDialog';
import { PendingRepoDialog } from './pending/PendingRepoDialog';
import { PendingRow, type PendingRowAction } from './pending/PendingRow';

/** 收录页：四个状态分组的条目列表，新建、编辑与填写 Issue 链接在弹窗里完成；草稿状态与写入全部经 `useCustomApps`。 */

/** 视图依赖的草稿域接口（`useCustomApps` 返回值的子集）。 */
type PendingCustomApps = Pick<
  CustomAppsStore,
  | 'customAppEntries'
  | 'handleSaveCustomApp'
  | 'handleDraftFromRepo'
  | 'handleDeleteCustomApp'
  | 'handleMarkCustomSubmitted'
  | 'handleCollectLocalApp'
  | 'handleRevertCollectedApp'
  | 'handleWithdrawSubmitted'
  | 'getPrUrl'
  | 'getPrPayload'
>;

interface PendingViewProps extends AppContextProps {
  active?: boolean;
  onRetainChange?: (retained: boolean) => void;
  customApps: PendingCustomApps;
  /** 轻提示通道（缺席时静默）。 */
  onNotify?: ShowToast;
  /** 全局设备平台筛选（缺席时视为全选，独立渲染/单测不受过滤）。 */
  selectedPlatforms?: ReadonlySet<string>;
  /** 「显示全部平台」重置（缺席时走广播兜底）。 */
  onResetPlatformFilter?: () => void;
  /** 向侧栏上报当前分组 Tab 条目的平台分布。 */
  onDisplayPlatformCounts?: (counts: Record<PlatformId, number>) => void;
}

/** 当前打开的弹窗，同一时间只有一个。 */
type PendingDialog =
  | { kind: 'prefill' }
  | { kind: 'opening' }
  | { kind: 'repo' }
  | {
    kind: 'draft';
    sourceId: string | null;
    versionToken?: string;
    item: PendingDraftItem;
    errors?: PendingDraftErrors;
    notice?: FeedbackEntry;
  }
  | { kind: 'issue'; entry: CustomDraftEntry };

const ALL_PLATFORMS: ReadonlySet<string> = new Set<string>(PLATFORM_IDS);
const NO_ENTRIES: CustomDraftEntry[] = [];

function emptyGroupCounts(): Record<PendingGroupId, number> {
  return { draft: 0, to_submit: 0, submitted: 0, archived: 0 };
}

function entryMatchesPlatforms(e: CustomDraftEntry, selected: ReadonlySet<string>): boolean {
  return matchPlatformSet({ platforms: [...(e.item.platforms ?? [])] }, selected);
}

const viewFields = libraryFields('selectedPlatforms');

export const PendingView: React.FC<PendingViewProps> = (props) => {
  const {
    customApps,
    onNotify,
    onOpenDetail,
    selectedPlatforms = ALL_PLATFORMS,
    onResetPlatformFilter,
    onDisplayPlatformCounts,
  } = useAppContextProps(props, viewFields);
  const { t } = useTranslation();
  const entries = customApps.customAppEntries ?? NO_ENTRIES;
  const [activeGroup, setActiveGroupState] = useState<PendingGroupId>('draft');
  // 智能默认落点只在首次拿到非空条目且用户/操作流尚未定过 Tab 时生效一次。
  const userPickedGroupRef = useRef(false);
  const didAutoSelectGroupRef = useRef(false);
  const setActiveGroup = useCallback((group: PendingGroupId) => {
    userPickedGroupRef.current = true;
    setActiveGroupState(group);
  }, []);
  const [dialog, setDialog] = useState<PendingDialog | null>(null);
  const { active = true, onRetainChange } = props;
  const retained = dialog?.kind === 'draft' || dialog?.kind === 'opening' || dialog?.kind === 'issue';
  React.useLayoutEffect(() => { onRetainChange?.(retained); }, [retained, onRetainChange]);
  const prefill = useRef<{ request: AbortController; fallback: AbortController } | null>(null);
  React.useLayoutEffect(() => {
    if (!active) prefill.current?.fallback.abort();
  }, [active]);
  React.useLayoutEffect(() => () => {
    prefill.current?.request.abort();
    prefill.current?.fallback.abort();
  }, []);
  // 切换标签或筛选会卸载行，正在写入的条目仍不能重新打开。
  const [busyIds, setBusyIds] = useState<ReadonlySet<string>>(() => new Set());
  const preparingIssue = dialog?.kind === 'prefill' || dialog?.kind === 'opening';
  const closeDialog = useCallback(() => setDialog(null), []);
  // 等待结果期间用户可能已经打开了别的弹窗，此时不顶掉它。
  const openIfIdle = (next: PendingDialog) => setDialog((current) => current ?? next);

  // rawCounts：不看平台筛选的分组条数（判定「被平台筛空」与兜底落点）；
  // counts：按全局设备平台筛选后的条数，即 Tab 角标，等于切入该 Tab 后的行数。
  const { rawCounts, counts } = useMemo(() => {
    const raw = emptyGroupCounts();
    const filtered = emptyGroupCounts();
    for (const e of entries) {
      const g = entryGroup(e);
      raw[g] += 1;
      if (entryMatchesPlatforms(e, selectedPlatforms)) filtered[g] += 1;
    }
    return { rawCounts: raw, counts: filtered };
  }, [entries, selectedPlatforms]);

  const visibleEntries = useMemo(
    () =>
      entries.filter((e) => entryGroup(e) === activeGroup && entryMatchesPlatforms(e, selectedPlatforms)),
    [entries, activeGroup, selectedPlatforms],
  );

  // 首次拿到非空条目：当前 Tab 筛后为空则落到首个筛后非空 Tab（全空则首个原始非空 Tab，展示重置引导）。
  useEffect(() => {
    if (didAutoSelectGroupRef.current || userPickedGroupRef.current) return;
    if (entries.length === 0) return;
    didAutoSelectGroupRef.current = true;
    if (counts[activeGroup] > 0) return;
    const target =
      PENDING_GROUP_ORDER.find((g) => counts[g] > 0) ?? PENDING_GROUP_ORDER.find((g) => rawCounts[g] > 0);
    if (target && target !== activeGroup) setActiveGroupState(target);
  }, [entries.length, counts, rawCounts, activeGroup]);

  // 侧栏平台面板：只统计当前 Tab 的条目（各 Tab 独立分布，不随平台勾选变化）。
  const displayPlatformCounts = useMemo<Record<PlatformId, number>>(() => {
    const out = {} as Record<PlatformId, number>;
    const groupEntries = entries.filter((e) => entryGroup(e) === activeGroup);
    for (const id of PLATFORM_IDS) {
      const singleton = new Set<string>([id]);
      out[id] = groupEntries.filter((e) => entryMatchesPlatforms(e, singleton)).length;
    }
    return out;
  }, [entries, activeGroup]);

  useReportPlatformCounts(active ? displayPlatformCounts : null, onDisplayPlatformCounts, { view: 'pending' });

  const editDraft = ({ id, item, version_token }: CustomDraftEntry) =>
    setDialog({ kind: 'draft', sourceId: id, versionToken: version_token, item });

  // 校验没通过时打开编辑弹窗并标出问题，通过则直接收录已保存的内容。
  const collect = async ({ id, item, version_token }: CustomDraftEntry) => {
    let errors: PendingDraftErrors;
    try {
      errors = await validateDraft(item, true);
    } catch {
      onNotify?.(t('pending.validation_unavailable'), 'warning');
      return;
    }
    if (Object.keys(errors).length > 0) {
      openIfIdle({ kind: 'draft', sourceId: id, versionToken: version_token, item, errors });
      return;
    }
    try {
      const { refreshFailure } = await customApps.handleCollectLocalApp(id);
      reportCommitted(t, onNotify, 'pending.collected', id, refreshFailure);
    } catch (error) {
      onNotify?.(t('pending.collect_failed', { id, error: errorMessage(error) }), 'error');
    }
  };

  // 打开预填页后等用户贴回 Issue 链接，不自动标记为已提交。
  const submitIssue = async (entry: CustomDraftEntry) => {
    const { getPrUrl, getPrPayload } = customApps;
    // 一次只能回填一条链接，准备预填页时就占用这个弹窗位置。
    if (prefill.current) return;
    const request = new AbortController();
    const fallback = new AbortController();
    prefill.current = { request, fallback };
    setDialog({ kind: 'prefill' });
    try {
      await runSubmitPrefillFlow(
        { t, notify: (message, type) => onNotify?.(message, type) },
        {
          signal: request.signal,
          fallbackSignal: fallback.signal,
          loadUrl: getPrUrl ? () => getPrUrl(entry.id) : undefined,
          loadPayload: getPrPayload ? () => getPrPayload(entry.id) : undefined,
          failLabel: entry.id,
          // 打开浏览器的调用发出后无法撤销，先同步保留回填位置。
          onOpening: () => flushSync(() => setDialog({ kind: 'opening' })),
          onOpened: () => setDialog({ kind: 'issue', entry }),
        },
      );
    } finally {
      prefill.current = null;
      if (!request.signal.aborted) {
        setDialog((current) => current?.kind === 'prefill' || current?.kind === 'opening' ? null : current);
      }
    }
  };

  const move = async (
    id: string,
    write: Promise<{ refreshFailure: { error: unknown } | null }>,
    done: 'pending.deleted' | 'pending.reverted' | 'pending.withdrawn',
    failed: (error: string) => string,
  ) => {
    try {
      const { refreshFailure } = await write;
      reportCommitted(t, onNotify, done, id, refreshFailure);
    } catch (error) {
      onNotify?.(failed(errorMessage(error)), 'error');
    }
  };

  const runRowAction = (action: PendingRowAction, entry: CustomDraftEntry): Promise<void> | void => {
    const { id } = entry;
    switch (action) {
      case 'collect':
        return collect(entry);
      case 'submit':
        return submitIssue(entry);
      case 'edit':
        return editDraft(entry);
      case 'link':
        return setDialog({ kind: 'issue', entry });
      case 'duplicate':
        return setDialog({ kind: 'draft', sourceId: null, item: { ...entry.item, id: '', owner: '', repo: '', release_repo: undefined, added_at: undefined } });
      case 'delete':
        return move(
          id,
          customApps.handleDeleteCustomApp(id, entry.version_token ?? ''),
          'pending.deleted',
          (error) => t('pending.delete_failed', { id, error }),
        );
      case 'revert':
        return move(
          id,
          customApps.handleRevertCollectedApp(id),
          'pending.reverted',
          (error) => t('pending.revert_failed', { id, error }),
        );
      case 'withdraw':
        return move(
          id,
          customApps.handleWithdrawSubmitted(id),
          'pending.withdrawn',
          (error) => t('pending.withdraw_failed', { id, error }),
        );
    }
  };

  const handleRowAction = async (action: PendingRowAction, entry: CustomDraftEntry) => {
    if (dialog || busyIds.has(entry.id)) return;
    const write = runRowAction(action, entry);
    if (!write) return;
    setBusyIds((current) => new Set(current).add(entry.id));
    try {
      await write;
    } finally {
      setBusyIds((current) => {
        const next = new Set(current);
        next.delete(entry.id);
        return next;
      });
    }
  };

  const handleRepoCreated = (entry: CustomDraftEntry, refreshFailure: { error: unknown } | null) => {
    setActiveGroup('draft');
    setDialog({
      kind: 'draft',
      sourceId: entry.id,
      versionToken: entry.version_token,
      item: entry.item,
      notice: refreshFailure
        ? { text: t('pending.refresh_failed', { error: errorMessage(refreshFailure.error) }), tone: 'warning' }
        : { text: t('pending.from_repo.created'), tone: 'success' },
    });
  };

  const openRepoDialog = () => setDialog({ kind: 'repo' });
  const hasEntries = entries.length > 0;
  const hiddenByPlatformFilter = visibleEntries.length === 0 && rawCounts[activeGroup] > 0;

  const emptyAction = hiddenByPlatformFilter ? (
    <button
      type="button"
      className="btn-fluent btn-fill btn-compact"
      data-testid="pending-platform-reset"
      onClick={resolvePlatformReset(onResetPlatformFilter)}
    >
      {t('pending.platform_empty_reset')}
    </button>
  ) : !hasEntries ? (
    <button type="button" className="btn-fluent btn-primary btn-compact" disabled={preparingIssue} onClick={openRepoDialog}>
      {t('pending.new_draft')}
    </button>
  ) : undefined;

  const page = active && (
    <ViewShell viewClass="pending-view manage-view">
      <PageHeader
        title={t('pending.title')}
        actions={hasEntries && (
          <button type="button" className="btn-fluent btn-fill btn-compact" disabled={preparingIssue} onClick={openRepoDialog}>
            <Plus size={14} strokeWidth={1.5} aria-hidden="true" />
            <span>{t('pending.new_draft')}</span>
          </button>
        )}
      />

      <div className="segmented-group pending-tabs" role="tablist" aria-label={t('pending.title')}>
        {PENDING_GROUP_ORDER.map((id) => (
          <button
            key={id}
            type="button"
            role="tab"
            data-testid={`pending-tab-${id}`}
            aria-selected={activeGroup === id}
            className={`segmented-item ${activeGroup === id ? 'active' : ''}`}
            onClick={() => setActiveGroup(id)}
          >
            <CountLabel label={t(`pending.groups.${id}`)} count={counts[id]} active={activeGroup === id} />
          </button>
        ))}
      </div>

      {visibleEntries.length === 0 ? (
        <EmptyState
          icon={<Inbox size={28} strokeWidth={1.25} aria-hidden="true" />}
          title={t(hiddenByPlatformFilter ? 'pending.platform_empty_title' : `pending.group_empty.${activeGroup}.title`)}
          action={emptyAction}
        />
      ) : (
        <div className="manage-list">
          {visibleEntries.map((entry) => (
            <PendingRow
              key={JSON.stringify([entry.id, entry.version_token])}
              entry={entry}
              busy={preparingIssue || busyIds.has(entry.id)}
              onOpen={activeGroup === 'draft' ? () => editDraft(entry) : onOpenDetail && (() => onOpenDetail(entry.id))}
              onAction={handleRowAction}
            />
          ))}
        </div>
      )}

      {dialog?.kind === 'repo' && (
        <PendingRepoDialog
          customApps={customApps}
          onNotify={onNotify}
          onCreated={handleRepoCreated}
          onManual={(coord) => setDialog({
            kind: 'draft',
            sourceId: null,
            item: { ...PENDING_EMPTY_DRAFT, owner: coord?.owner ?? '', repo: coord?.repo ?? '' },
          })}
          onClose={closeDialog}
        />
      )}
    </ViewShell>
  );

  return (
    <>
      {page}
      {dialog?.kind === 'draft' && (
        <PendingDraftDialog
          item={dialog.item}
          sourceId={dialog.sourceId}
          versionToken={dialog.versionToken}
          errors={dialog.errors}
          notice={dialog.notice}
          customApps={customApps}
          onNotify={onNotify}
          onCreated={() => setActiveGroup('draft')}
          onClose={closeDialog}
        />
      )}
      {dialog?.kind === 'issue' && (
        <PendingIssueDialog
          entry={dialog.entry}
          customApps={customApps}
          onNotify={onNotify}
          onClose={closeDialog}
        />
      )}
    </>
  );
};
