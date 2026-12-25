import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ShieldCheck,
  ShieldHalf,
  Terminal,
  Folder,
  FolderPlus,
  ChevronDown,
  ChevronRight,
  Trash2,
  Info,
} from 'lucide-react';
import {
  AppMatchResult,
  HIGH_CONFIDENCE_THRESHOLD,
  ImportAppRequest,
  UnavailableLink,
  MatchedSourceCandidate,
  isKnownMatchReason,
  isNodePmSource,
} from '../types';
import { tauriApi } from '../services/api';
import { EmptyState } from './EmptyState';
import { InlineNotice } from './InlineNotice';
import { ModalShell } from './ModalShell';
import { ModalHeader } from './ModalHeader';
import { StatusBanner } from './StatusBanner';
import { AppIconFrame } from './AppIconFrame';
import { CountBadge } from './CountBadge';
import { useCustomScanDirs } from '../app/hooks/useCustomScanDirs';
import { stripVersionPrefix } from '../utils/appHelper';
import { useTranslation } from 'react-i18next';

/** 每行最多展示的匹配依据数。 */
const MAX_REASON_TAGS = 3;

function candidatesOf(item: AppMatchResult): MatchedSourceCandidate[] {
  const primary: MatchedSourceCandidate = {
    scanned: item.scanned,
    local_version: item.local_version,
    confidence: item.confidence,
    confidence_tier: item.confidence_tier,
    deb_entry_choice: item.deb_entry_choice,
    resolved_executable_path: item.resolved_executable_path,
    match_reasons: item.match_reasons,
  };
  const alts = Array.isArray(item.alternative_sources) ? item.alternative_sources : [];
  return [primary, ...alts];
}

/** 行内当前选中的来源（未切换时为主来源）。 */
function activeCandidateOf(
  item: AppMatchResult,
  selectedSourceById: Record<string, number>,
): { candidates: MatchedSourceCandidate[]; index: number; active: MatchedSourceCandidate } {
  const candidates = candidatesOf(item);
  const requested = selectedSourceById[item.catalog_id] ?? 0;
  const index = Number.isInteger(requested) && requested >= 0 && requested < candidates.length ? requested : 0;
  return { candidates, index, active: candidates[index] };
}

function desktopBindingOf(candidate: MatchedSourceCandidate): string | undefined {
  return candidate.scanned.source_kind === 'desktop' && candidate.resolved_executable_path?.startsWith('/')
    ? candidate.scanned.package_name || undefined : undefined;
}

function requiresDesktopChoice(item: AppMatchResult): boolean {
  return candidatesOf(item).some((candidate) => desktopBindingOf(candidate) !== undefined);
}

function canSelectSource(item: AppMatchResult, index?: number): boolean {
  if (!requiresDesktopChoice(item)) return true;
  if (index === undefined || !Number.isInteger(index) || index < 0) return false;
  const chosen = candidatesOf(item)[index];
  return Boolean(chosen && desktopBindingOf(chosen));
}

/** 按所选来源生成导入请求：Node 包以包目录为路径并带包名，便携目录来源按 `portable_zip` 纳管。 */
function importRequestOf(item: AppMatchResult, active: MatchedSourceCandidate): ImportAppRequest {
  const kind = active.scanned.source_kind;
  const nodePm = isNodePmSource(kind);
  const bindingPackage = desktopBindingOf(active);
  const req: ImportAppRequest = {
    app_id: item.catalog_id,
    app_name: item.name,
    version: active.local_version,
    install_path: kind === 'shared_dir'
      ? active.scanned.install_location || undefined
      : nodePm || active.scanned.link_target
        ? active.scanned.install_location || active.resolved_executable_path || undefined
        : active.resolved_executable_path || active.scanned.install_location || undefined,
    uninstall_command: bindingPackage ? undefined : active.scanned.uninstall_string || undefined,
    installed_at: active.scanned.installed_at || undefined,
  };
  if (active.scanned.link_target) req.expectedLinkTarget = active.scanned.link_target;
  if (nodePm) {
    req.install_method = kind;
    if (active.scanned.package_name) req.package_name = active.scanned.package_name;
  } else if (bindingPackage) {
    req.package_name = bindingPackage;
    if (active.deb_entry_choice) req.deb_entry_choice = active.deb_entry_choice;
  } else if (kind === 'portable_dir') {
    req.install_method = 'portable_zip';
  } else if (kind === 'shared_dir') {
    req.install_method = kind;
  }
  return req;
}

function isHighConfidence(r: AppMatchResult): boolean {
  return !requiresDesktopChoice(r) && (r.confidence_tier === 'high' || r.confidence >= HIGH_CONFIDENCE_THRESHOLD);
}

const TIER_ICON: Record<AppMatchResult['confidence_tier'], typeof ShieldCheck> = {
  high: ShieldCheck,
  medium: ShieldHalf,
  low: AlertTriangle,
};

/** 本机检测名与收录名不同（忽略大小写与首尾空白）时返回本机名。 */
function detectedNameOf(candidate: MatchedSourceCandidate, catalogName: string): string | null {
  const local = candidate.scanned.display_name?.trim() ?? '';
  if (!local || local.toLowerCase() === catalogName.trim().toLowerCase()) return null;
  return local;
}

interface AppImportModalProps {
  isOpen: boolean;
  onClose: () => void;
  onImportSuccess: (count: number) => void;
  onLinkForgotten?: () => void;
}

export const AppImportModal: React.FC<AppImportModalProps> = ({
  isOpen,
  onClose,
  onImportSuccess,
  onLinkForgotten,
}) => {
  const { t } = useTranslation();
  const [isLoading, setIsLoading] = useState(false);
  const [matches, setMatches] = useState<AppMatchResult[]>([]);
  const [links, setLinks] = useState<UnavailableLink[]>([]);
  const [linkError, setLinkError] = useState<string>();
  const [confirmLink, setConfirmLink] = useState<string>();
  const scanSeq = useRef(0);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [selectedSourceById, setSelectedSourceById] = useState<Record<string, number>>({});
  const [isScopeExpanded, setIsScopeExpanded] = useState(false);
  const [isImporting, setIsImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const titleId = useId();

  const runScan = useCallback(async () => {
    const seq = ++scanSeq.current;
    setIsLoading(true);
    setConfirmLink(undefined);
    setLinks([]);
    setLinkError(undefined);
    setMatches([]);
    setSelectedIds(new Set());
    setError(null);
    try {
      const [found, unavailable] = await Promise.allSettled([
        tauriApi.scanAndMatchLocalApps(), tauriApi.listUnavailableLinks(),
      ]);
      if (seq !== scanSeq.current) return;
      if (unavailable.status === 'fulfilled') setLinks(unavailable.value ?? []);
      else setLinkError(String(unavailable.reason));
      if (found.status === 'rejected') throw found.reason;
      const results = found.value;
      const safeResults = Array.isArray(results) ? results : [];
      setMatches(safeResults);
      setSelectedSourceById({});
      const initialSelected = new Set(
        safeResults.filter(isHighConfidence).map((r) => r.catalog_id)
      );
      setSelectedIds(initialSelected);
    } catch (err) {
      if (seq !== scanSeq.current) return;
      setError(String(err));
    } finally {
      if (seq === scanSeq.current) setIsLoading(false);
    }
  }, []);

  const {
    entries: customDirs,
    error: pathError,
    isSaving: isSavingPaths,
    addViaPicker,
    remove: removeCustomDir,
  } = useCustomScanDirs({ enabled: isOpen, onSaved: () => runScan() });

  useEffect(() => {
    if (!isOpen) return;
    void runScan();
    return () => {
      ++scanSeq.current;
    };
  }, [isOpen, runScan]);

  if (!isOpen) return null;

  const forgetLink = async (link: UnavailableLink) => {
    if (confirmLink !== link.installation_id) {
      setConfirmLink(link.installation_id);
      return;
    }
    setConfirmLink(undefined);
    setIsImporting(true);
    try {
      if (await tauriApi.forgetUnavailableLink(link.app_id, link.installation_id)) onLinkForgotten?.();
      await runScan();
    } catch (err) {
      setLinkError(String(err));
    } finally {
      setIsImporting(false);
    }
  };

  const handleAddCustomDir = async () => {
    const result = await addViaPicker(t('custom_scan_dirs.select'));
    if (result !== null) setIsScopeExpanded(true);
  };

  const handleRemoveCustomDir = (targetPath: string) => {
    void removeCustomDir(targetPath);
  };

  const handleSelectSource = (catalogId: string, index: number) => {
    setSelectedSourceById((prev) => ({ ...prev, [catalogId]: index }));
  };

  const handleToggleSelect = (catalogId: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(catalogId)) {
        next.delete(catalogId);
      } else {
        next.add(catalogId);
      }
      return next;
    });
  };

  const eligibleMatches = matches.filter((item) =>
    canSelectSource(item, selectedSourceById[item.catalog_id]));
  const allSelected = eligibleMatches.length > 0 && selectedIds.size === eligibleMatches.length;

  const handleSelectAll = () => {
    setSelectedIds(allSelected ? new Set() : new Set(eligibleMatches.map((m) => m.catalog_id)));
  };

  const handleImport = async () => {
    const toImport: ImportAppRequest[] = eligibleMatches
      .filter((m) => selectedIds.has(m.catalog_id))
      .map((m) => importRequestOf(m, activeCandidateOf(m, selectedSourceById).active));

    if (toImport.length === 0) return;

    try {
      setIsImporting(true);
      const importedCount = await tauriApi.importMatchedApps(toImport);
      onImportSuccess(importedCount);
      onClose();
    } catch (err) {
      setError(t('import_modal.import_failed', { error: String(err) }));
    } finally {
      setIsImporting(false);
    }
  };

  return (
    <ModalShell
      layer="top"
      onClose={onClose}
      // 导入进行中不可打断：遮罩点击与 Esc 都不关闭。
      closeOnBackdrop={!isImporting}
      onEscape={isImporting ? () => {} : onClose}
      ariaLabelledBy={titleId}
    >
      <ModalHeader
        titleId={titleId}
        title={t('import_modal.title')}
        subtitle={t('import_modal.description')}
        onClose={onClose}
        closeDisabled={isImporting}
        closeLabel={t('import_modal.close')}
      />

      {/* 扫描范围与自定义路径（紧凑可展开） */}
      <div className="modal-section modal-section-compact">
        <div className="import-scope-bar">
          <button
            type="button"
            className="import-scope-toggle"
            onClick={() => setIsScopeExpanded((v) => !v)}
          >
            {isScopeExpanded ? <ChevronDown size={13} strokeWidth={1.5} /> : <ChevronRight size={13} strokeWidth={1.5} />}
            <span>{t('import_modal.scan_scope_title')}</span>
            <CountBadge value={customDirs.length} hideZero />
          </button>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleAddCustomDir}
            disabled={isLoading || isSavingPaths || isImporting}
          >
            <FolderPlus size={12} strokeWidth={1.5} />
            <span>{t('custom_scan_dirs.add')}</span>
          </button>
        </div>

        {(isScopeExpanded || pathError) && (
          <div className="import-scope-detail">
            <div className="import-scope-builtin">
              {t('import_modal.scan_scope_builtin')}
            </div>
            {pathError && (
              <InlineNotice tone="error" size="xs" role="alert">
                {pathError}
              </InlineNotice>
            )}
            {customDirs.length > 0 && (
              <div className="import-scope-dirs">
                {customDirs.map((entry) => (
                  <div
                    key={entry.path}
                    className="status-tag import-scope-dir"
                  >
                    <span className="text-mono">{entry.path}</span>
                    {!entry.exists && (
                      <span className="import-muted">
                        · {t('custom_scan_dirs.missing')}
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={() => handleRemoveCustomDir(entry.path)}
                      disabled={isSavingPaths || isLoading}
                      aria-label={`${t('custom_scan_dirs.remove')} ${entry.path}`}
                      title={t('custom_scan_dirs.remove')}
                      className="import-scope-dir-remove"
                    >
                      <Trash2 size={11} strokeWidth={1.5} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* 批量操作工具栏（固定在头部下方） */}
      {!isLoading && !error && matches.length > 0 && (
        <div className="modal-toolbar modal-toolbar-compact">
          <label className="import-select-all">
            <input
              type="checkbox"
              className="import-checkbox"
              checked={allSelected}
              onChange={handleSelectAll}
            />
            <span>{t('import_modal.select_all')}</span>
          </label>
          <span className="import-summary">
            {t('import_modal.summary', { total: matches.length, selected: selectedIds.size })}
          </span>
        </div>
      )}

      {/* 内容区域（可滚动列表） */}
      <div
        className="modal-scroll-area import-list-area"
      >
        {linkError && <StatusBanner tone="error" role="alert">{linkError}</StatusBanner>}
        {links.map(link => {
          const confirming = link.installation_id === confirmLink;
          return (
            <div className="fluent-list-row import-row" key={link.installation_id}>
              <div className="import-row-info">
                <div className="import-row-title">
                  <span className="import-row-name">{link.app_name}</span>
                  <span className="import-scanning-sub">{t('import_modal.link_missing')}</span>
                </div>
                <div className="import-row-path" title={link.install_path}>{link.install_path}</div>
                {confirming && <div>{t('import_modal.forget_link')}</div>}
              </div>
              {confirming && (
                <button type="button" className="btn-fluent btn-secondary" onClick={() => setConfirmLink(undefined)}>
                  {t('import_modal.cancel')}
                </button>
              )}
              <button type="button" className="btn-fluent btn-secondary"
                disabled={isLoading || isImporting || isSavingPaths} onClick={() => void forgetLink(link)}>
                {t(confirming ? 'installed.confirm_unmanage' : 'installed.unmanage')}
              </button>
            </div>
          );
        })}
        {isLoading ? (
          <div className="import-scanning">
            <div className="import-scanning-spinner" />
            <div className="import-scanning-text">
              <div className="import-scanning-title">
                {t('import_modal.scanning')}
              </div>
              <div className="import-scanning-sub">
                {t('import_modal.comparing')}
              </div>
            </div>
          </div>
        ) : error ? (
          <StatusBanner tone="error" role="alert">
            {error}
          </StatusBanner>
        ) : matches.length === 0 && links.length === 0 ? (
          <EmptyState
            icon={<CheckCircle2 size={40} strokeWidth={1.5} style={{ color: 'var(--status-success)' }} />}
            title={t('import_modal.empty_title')}
          />
        ) : (
          <div className="import-list">
            {matches.map((item) => {
              const isSelected = selectedIds.has(item.catalog_id);
              const {
                candidates,
                index: selectedIdx,
                active,
              } = activeCandidateOf(item, selectedSourceById);
              const explicitChoice = requiresDesktopChoice(item);
              const awaitingSource = !canSelectSource(item, selectedSourceById[item.catalog_id]);
              const tier = TIER_ICON[active.confidence_tier] ? active.confidence_tier : 'low';
              const TierIcon = TIER_ICON[tier];
              const detectedName = detectedNameOf(active, item.name);
              const publisher = active.scanned.publisher?.trim();
              const sourceKind = active.scanned.source_kind;
              const reasons = (active.match_reasons ?? [])
                .filter(isKnownMatchReason)
                .slice(0, MAX_REASON_TAGS);
              const displayPath = active.resolved_executable_path || active.scanned.install_location;
              return (
                <div
                  key={item.catalog_id}
                  className={`fluent-list-row import-row ${isSelected ? 'active' : ''}`.trim()}
                  onClick={() => { if (!awaitingSource) handleToggleSelect(item.catalog_id); }}
                >
                  <input
                    type="checkbox"
                    className="import-checkbox"
                    checked={isSelected}
                    disabled={awaitingSource}
                    onChange={() => {}} // 由行点击事件统一处理
                  />

                  <AppIconFrame
                    icon={item.icon}
                    name={item.name}
                    appId={item.catalog_id}
                    size="md"
                  />

                  {/* 应用信息 */}
                  <div className="import-row-info">
                    <div className="import-row-title">
                      <span className="import-row-name">
                        {item.name}
                      </span>
                      <span
                        className="import-tier-badge"
                        data-tier={tier}
                        title={t(`import_modal.confidence_${tier}`)}
                      >
                        <TierIcon size={11} strokeWidth={1.5} />
                        <span>{t('import_modal.match_rate', { rate: Math.round(active.confidence * 100) })}</span>
                      </span>
                      {sourceKind && (
                        <span
                          className="status-tag"
                          data-source={sourceKind}
                        >
                          {t(`import_modal.sources.${sourceKind}`)}
                        </span>
                      )}
                      {active.scanned.link_target && (
                        <span className="status-tag" title={t('installed.self_managed_tooltip')}>
                          {t('installed.self_managed')}
                        </span>
                      )}
                      {(candidates.length > 1 || explicitChoice) && (
                        <select
                          aria-label={`${item.name} ${t('import_modal.source_switch_label')}`}
                          value={awaitingSource ? '' : selectedIdx}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => {
                            e.stopPropagation();
                            handleSelectSource(item.catalog_id, Number(e.target.value));
                          }}
                          className="select-fluent select-fluent-compact"
                        >
                          {explicitChoice && <option value="" disabled>{t('import_modal.source_switch_label')}</option>}
                          {candidates.map((cand, idx) => {
                            const sk = cand.scanned.source_kind ?? 'registry';
                            const label = t(`import_modal.sources.${sk}`);
                            const pathSuffix = desktopBindingOf(cand) ? ` · ${cand.resolved_executable_path}` : '';
                            const pkgSuffix = cand.scanned.package_name ? ` · ${cand.scanned.package_name}` : '';
                            const entrySuffix = cand.deb_entry_choice ? ` · ${cand.scanned.display_name}` : '';
                            return (
                              <option key={`${sk}-${idx}`} value={idx} disabled={explicitChoice && !desktopBindingOf(cand)}>
                                {`${label}${pkgSuffix}${entrySuffix}${pathSuffix}`}
                              </option>
                            );
                          })}
                        </select>
                      )}
                      {tier === 'low' && (
                        <span className="import-low-hint">
                          {t('import_modal.low_confidence_hint')}
                        </span>
                      )}
                    </div>

                    {(detectedName || publisher || active.scanned.package_name || reasons.length > 0) && (
                      <div className="import-row-meta">
                        {detectedName && <span>{t('import_modal.detected_name', { name: detectedName })}</span>}
                        {active.scanned.package_name && (
                          <span className="text-mono import-muted">
                            {t('import_modal.package_name', { pkg: active.scanned.package_name })}
                          </span>
                        )}
                        {publisher && (
                          <span className="import-muted">
                            {t('import_modal.detected_publisher', { publisher })}
                          </span>
                        )}
                        {reasons.map((r) => (
                          <span
                            key={r}
                            data-reason={r}
                            className="status-tag"
                          >
                            {t(`import_modal.reasons.${r}`)}
                          </span>
                        ))}
                      </div>
                    )}

                    <div className="import-row-versions">
                      <span>
                        {active.local_version
                          ? t('import_modal.local_version', { version: stripVersionPrefix(active.local_version) })
                          : t('import_modal.local_version_unknown')}
                      </span>
                      <span>·</span>
                      <span>{t('import_modal.catalog_repo', { repo: item.catalog_id })}</span>
                    </div>

                    {displayPath && (
                      <div
                        className="text-mono import-row-path"
                        title={displayPath}
                      >
                        {active.resolved_executable_path ? (
                          <span className="modal-icon-label">
                            <Terminal size={11} strokeWidth={1.5} />
                            <span>{t('import_modal.executable', { path: active.resolved_executable_path })}</span>
                          </span>
                        ) : (
                          <span className="modal-icon-label">
                            <Folder size={11} strokeWidth={1.5} />
                            <span>{t('import_modal.location', { path: active.scanned.install_location })}</span>
                          </span>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* 底部操作栏 */}
      <div className="modal-footer">
        <span className="modal-footer-note">
          <Info size={13} strokeWidth={1.5} aria-hidden="true" />
          <span>{t('import_modal.hint')}</span>
        </span>
        <div className="modal-footer-actions">
          <button
            type="button"
            className="btn-fluent btn-secondary"
            onClick={onClose}
            disabled={isImporting}
          >
            {t('import_modal.cancel')}
          </button>
          <button
            type="button"
            className="btn-fluent btn-primary"
            onClick={handleImport}
            disabled={selectedIds.size === 0 || isImporting || isLoading}
          >
            {isImporting ? (
              <>
                <span className="spinner-icon" />
                <span>{t('import_modal.importing')}</span>
              </>
            ) : (
              <span>{t('import_modal.import_btn')}</span>
            )}
          </button>
        </div>
      </div>
    </ModalShell>
  );
};
