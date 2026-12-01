import React, { useCallback, useEffect, useId, useState } from 'react';
import {
  ScanLine,
  AlertTriangle,
  CheckCircle2,
  ShieldCheck,
  Sparkles,
  Terminal,
  Folder,
  FolderPlus,
  ChevronDown,
  ChevronRight,
  Trash2,
  Info,
  X,
} from 'lucide-react';
import {
  AppMatchResult,
  CustomScanDirEntry,
  HIGH_CONFIDENCE_THRESHOLD,
  ImportAppRequest,
  MatchedSourceCandidate,
  ScanSourceKind,
  isKnownMatchReason,
} from '../types';
import { tauriApi } from '../services/api';
import { EmptyState } from './EmptyState';
import { ModalShell } from './ModalShell';
import { AppIconFrame } from './AppIconFrame';
import { CountBadge } from './CountBadge';
import { stripVersionPrefix } from '../utils/appHelper';
import { useTranslation } from 'react-i18next';

/** 每行最多展示的匹配依据数。 */
const MAX_REASON_TAGS = 3;

const NODE_PM_SOURCES: ReadonlySet<ScanSourceKind> = new Set(['npm', 'pnpm', 'yarn', 'bun']);

function candidatesOf(item: AppMatchResult): MatchedSourceCandidate[] {
  const primary: MatchedSourceCandidate = {
    scanned: item.scanned,
    local_version: item.local_version,
    confidence: item.confidence,
    confidence_tier: item.confidence_tier,
    resolved_executable_path: item.resolved_executable_path,
    match_reasons: item.match_reasons,
  };
  const alts = Array.isArray(item.alternative_sources) ? item.alternative_sources : [];
  return [primary, ...alts];
}

function isHighConfidence(r: AppMatchResult): boolean {
  return r.confidence_tier === 'high' || r.confidence >= HIGH_CONFIDENCE_THRESHOLD;
}

const TIER_BADGE_STYLE: Record<AppMatchResult['confidence_tier'], React.CSSProperties> = {
  high: {
    background: 'var(--status-success-bg)',
    color: 'var(--status-success)',
    border: '1px solid var(--status-success-bg)',
  },
  medium: {
    background: 'var(--bg-acrylic-hover)',
    color: 'var(--text-secondary)',
    border: '1px solid var(--border-subtle)',
  },
  low: {
    background: 'var(--status-warning-bg)',
    color: 'var(--status-warning)',
    border: '1px solid var(--status-warning-bg)',
  },
};

const TIER_ICON: Record<AppMatchResult['confidence_tier'], typeof ShieldCheck> = {
  high: ShieldCheck,
  medium: Sparkles,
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
}

export const AppImportModal: React.FC<AppImportModalProps> = ({
  isOpen,
  onClose,
  onImportSuccess,
}) => {
  const { t } = useTranslation();
  const [isLoading, setIsLoading] = useState(false);
  const [matches, setMatches] = useState<AppMatchResult[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [selectedSourceById, setSelectedSourceById] = useState<Record<string, number>>({});
  const [customDirs, setCustomDirs] = useState<CustomScanDirEntry[]>([]);
  const [isScopeExpanded, setIsScopeExpanded] = useState(false);
  const [pathError, setPathError] = useState<string | null>(null);
  const [isSavingPaths, setIsSavingPaths] = useState(false);
  const [isImporting, setIsImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const titleId = useId();

  const runScan = useCallback(async (aliveCheck: () => boolean = () => true) => {
    setIsLoading(true);
    setError(null);
    try {
      const results = await tauriApi.scanAndMatchLocalApps();
      if (!aliveCheck()) return;
      const safeResults = Array.isArray(results) ? results : [];
      setMatches(safeResults);
      setSelectedSourceById({});
      const initialSelected = new Set(
        safeResults.filter(isHighConfidence).map((r) => r.catalog_id)
      );
      setSelectedIds(initialSelected);
    } catch (err) {
      if (!aliveCheck()) return;
      setError(String(err));
    } finally {
      if (aliveCheck()) setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!isOpen) return;

    let isMounted = true;
    setPathError(null);
    void tauriApi
      .listCustomScanDirs()
      .then((dirs) => {
        if (isMounted && Array.isArray(dirs)) {
          setCustomDirs(dirs);
        }
      })
      .catch(() => {
        /* 保持当前列表 */
      });

    void runScan(() => isMounted);

    return () => {
      isMounted = false;
    };
  }, [isOpen, runScan]);

  if (!isOpen) return null;

  const handleAddCustomDir = async () => {
    setPathError(null);
    let picked: string | null = null;
    try {
      picked = await tauriApi.selectFolder(undefined, t('import_modal.custom_paths_select'));
    } catch {
      return;
    }
    if (!picked) return;
    try {
      setIsSavingPaths(true);
      const nextPaths = [...customDirs.map((d) => d.path), picked];
      const saved = await tauriApi.saveCustomScanDirs(nextPaths);
      setCustomDirs(Array.isArray(saved) ? saved : []);
      setIsScopeExpanded(true);
      await runScan();
    } catch (err) {
      setPathError(String(err));
      setIsScopeExpanded(true);
    } finally {
      setIsSavingPaths(false);
    }
  };

  const handleRemoveCustomDir = async (targetPath: string) => {
    setPathError(null);
    try {
      setIsSavingPaths(true);
      const nextPaths = customDirs.filter((d) => d.path !== targetPath).map((d) => d.path);
      const saved = await tauriApi.saveCustomScanDirs(nextPaths);
      setCustomDirs(Array.isArray(saved) ? saved : []);
      await runScan();
    } catch (err) {
      setPathError(String(err));
    } finally {
      setIsSavingPaths(false);
    }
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

  const handleSelectAll = () => {
    if (selectedIds.size === matches.length) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(matches.map((m) => m.catalog_id)));
    }
  };

  const handleImport = async () => {
    const toImport: ImportAppRequest[] = matches
      .filter((m) => selectedIds.has(m.catalog_id))
      .map((m) => {
        const candidates = candidatesOf(m);
        const idx = selectedSourceById[m.catalog_id] ?? 0;
        const active = candidates[idx] ?? candidates[0];
        const kind = active.scanned.source_kind;
        const isNodePm = Boolean(kind && NODE_PM_SOURCES.has(kind));
        const req: ImportAppRequest = {
          app_id: m.catalog_id,
          app_name: m.name,
          version: active.local_version,
          install_path: isNodePm
            ? active.scanned.install_location || active.resolved_executable_path || undefined
            : active.resolved_executable_path || active.scanned.install_location || undefined,
          uninstall_command: active.scanned.uninstall_string || undefined,
          installed_at: active.scanned.installed_at || undefined,
        };
        if (isNodePm && kind) {
          req.install_method = kind;
          if (active.scanned.package_name) {
            req.package_name = active.scanned.package_name;
          }
        } else if (kind === 'portable_dir') {
          req.install_method = 'portable_zip';
        }
        return req;
      });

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
      panelStyle={{
        width: '100%',
        maxWidth: '740px',
        maxHeight: 'min(86vh, calc(100% - 32px))',
        height: matches.length > 2 ? 'min(82vh, 700px)' : 'auto',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
      }}
    >
      {/* 弹窗头部 */}
      <div
        className="modal-header"
        style={{
          padding: '18px 24px 14px',
          borderBottom: '1px solid var(--border-color)',
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'space-between',
          background: 'var(--bg-acrylic-thin)',
          flexShrink: 0,
        }}
      >
        <div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
            <ScanLine size={18} strokeWidth={1.5} style={{ color: 'var(--brand-primary)' }} />
            <h3 id={titleId} style={{ margin: 0, fontSize: 'var(--font-xl)', fontWeight: 590, color: 'var(--text-primary)', letterSpacing: '-0.018em' }}>
              {t('import_modal.title')}
            </h3>
          </div>
          <p
            style={{
              margin: '4px 0 0 0',
              fontSize: 'var(--font-base)',
              color: 'var(--text-secondary)',
            }}
          >
            {t('import_modal.description')}
          </p>
        </div>
        <button
          type="button"
          onClick={onClose}
          disabled={isImporting}
          className="modal-header-btn modal-close-btn"
          aria-label={t('import_modal.close')}
        >
          <X size={14} strokeWidth={1.5} />
        </button>
      </div>

      {/* 扫描范围与自定义路径（紧凑可展开） */}
      <div
        style={{
          padding: '8px 24px',
          borderBottom: '1px solid var(--border-color)',
          background: 'var(--bg-acrylic)',
          flexShrink: 0,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px' }}>
          <button
            type="button"
            onClick={() => setIsScopeExpanded((v) => !v)}
            style={{
              background: 'none',
              border: 'none',
              padding: 0,
              cursor: 'pointer',
              display: 'inline-flex',
              alignItems: 'center',
              gap: '6px',
              color: 'var(--text-secondary)',
              fontSize: 'var(--font-sm)',
              fontWeight: 500,
            }}
          >
            {isScopeExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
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
            <span>{t('import_modal.custom_paths_add')}</span>
          </button>
        </div>

        {(isScopeExpanded || pathError) && (
          <div style={{ marginTop: '8px', display: 'flex', flexDirection: 'column', gap: '6px' }}>
            <div style={{ fontSize: 'var(--font-xs)', color: 'var(--text-tertiary)' }}>
              {t('import_modal.scan_scope_builtin')}
            </div>
            {pathError && (
              <div
                role="alert"
                style={{
                  fontSize: 'var(--font-xs)',
                  color: 'var(--status-danger)',
                  display: 'flex',
                  alignItems: 'center',
                  gap: '5px',
                }}
              >
                <AlertTriangle size={12} />
                <span>{pathError}</span>
              </div>
            )}
            {customDirs.length > 0 && (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {customDirs.map((entry) => (
                  <div
                    key={entry.path}
                    className="status-tag"
                    style={{
                      display: 'inline-flex',
                      alignItems: 'center',
                      gap: '6px',
                      padding: '2px 8px',
                      fontSize: 'var(--font-xs)',
                      border: '1px solid var(--border-subtle)',
                      borderRadius: 'var(--radius-xs)',
                      color: 'var(--text-secondary)',
                    }}
                  >
                    <span className="text-mono">{entry.path}</span>
                    {!entry.exists && (
                      <span style={{ color: 'var(--text-tertiary)' }}>
                        · {t('import_modal.custom_paths_missing')}
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={() => void handleRemoveCustomDir(entry.path)}
                      disabled={isSavingPaths || isLoading}
                      aria-label={`${t('import_modal.custom_paths_remove')} ${entry.path}`}
                      title={t('import_modal.custom_paths_remove')}
                      style={{
                        background: 'none',
                        border: 'none',
                        padding: 0,
                        cursor: 'pointer',
                        color: 'var(--text-tertiary)',
                        display: 'inline-flex',
                        alignItems: 'center',
                      }}
                    >
                      <Trash2 size={11} />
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
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            padding: '10px 24px',
            background: 'var(--bg-acrylic)',
            borderBottom: '1px solid var(--border-color)',
            fontSize: 'var(--font-base)',
            flexShrink: 0,
            color: 'var(--text-primary)',
          }}
        >
          <label style={{ display: 'flex', alignItems: 'center', gap: '8px', cursor: 'pointer', userSelect: 'none', color: 'var(--text-primary)', fontWeight: 500 }}>
            <input
              type="checkbox"
              checked={selectedIds.size === matches.length && matches.length > 0}
              onChange={handleSelectAll}
              style={{ cursor: 'pointer', accentColor: 'var(--brand-primary)', width: '16px', height: '16px' }}
            />
            <span>{t('import_modal.select_all')}</span>
          </label>
          <span style={{ color: 'var(--text-secondary)' }}>
            {t('import_modal.summary', { total: matches.length, selected: selectedIds.size })}
          </span>
        </div>
      )}

      {/* 内容区域（可滚动列表） */}
      <div
        className="modal-scroll-area"
        style={{
          padding: matches.length > 0 ? '16px 24px' : '20px 24px',
          flex: '1 1 auto',
          minHeight: 0,
          overflowY: 'auto',
        }}
      >
        {isLoading ? (
          <div
            style={{
              display: 'flex',
              flexDirection: 'column',
              alignItems: 'center',
              justifyContent: 'center',
              padding: '60px 20px',
              gap: '16px',
            }}
          >
            <div
              style={{
                width: '40px',
                height: '40px',
                borderRadius: '50%',
                border: '3px solid var(--border-color)',
                borderTopColor: 'var(--brand-primary)',
                animation: 'spin 1s linear infinite',
              }}
            />
            <div style={{ textAlign: 'center' }}>
              <div style={{ fontWeight: 590, fontSize: 'var(--font-md)', color: 'var(--text-primary)', letterSpacing: '-0.015em' }}>
                {t('import_modal.scanning')}
              </div>
              <div style={{ fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)', marginTop: '4px' }}>
                {t('import_modal.comparing')}
              </div>
            </div>
          </div>
        ) : error ? (
          <div
            style={{
              padding: '16px',
              background: 'rgba(239, 68, 68, 0.1)',
              border: '1px solid rgba(239, 68, 68, 0.3)',
              borderRadius: '8px',
              color: '#ef4444',
              fontSize: 'var(--font-base)',
              display: 'flex',
              alignItems: 'center',
              gap: '8px',
            }}
          >
            <AlertTriangle size={16} />
            <span>{error}</span>
          </div>
        ) : matches.length === 0 ? (
          <EmptyState
            icon={<CheckCircle2 size={40} strokeWidth={1.5} style={{ color: 'var(--status-success)' }} />}
            title={t('import_modal.empty_title')}
          />
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
            {matches.map((item) => {
              const isSelected = selectedIds.has(item.catalog_id);
              const candidates = candidatesOf(item);
              const selectedIdx = selectedSourceById[item.catalog_id] ?? 0;
              const active = candidates[selectedIdx] ?? candidates[0];
              const tier = TIER_BADGE_STYLE[active.confidence_tier] ? active.confidence_tier : 'low';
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
                  className={`fluent-list-row ${isSelected ? 'active' : ''}`.trim()}
                  onClick={() => handleToggleSelect(item.catalog_id)}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: '14px',
                    padding: '14px 16px',
                    background: isSelected ? 'var(--brand-subtle)' : undefined,
                    border: `1px solid ${isSelected ? 'var(--brand-primary)' : 'var(--border-color)'}`,
                    cursor: 'pointer',
                    boxShadow: isSelected ? '0 0 0 1px var(--brand-primary), var(--shadow-rest)' : undefined,
                  }}
                >
                  <input
                    type="checkbox"
                    checked={isSelected}
                    onChange={() => {}} // 由行点击事件统一处理
                    style={{ cursor: 'pointer', accentColor: 'var(--brand-primary)', width: '16px', height: '16px' }}
                  />

                  {/* 图标 */}
                  <AppIconFrame
                    icon={item.icon}
                    name={item.name}
                    appId={item.catalog_id}
                    iconBg={item.icon_bg || 'var(--brand-subtle)'}
                    size="md"
                  />

                  {/* 应用信息 */}
                  <div style={{ flex: 1, minWidth: 0 }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                      <span style={{ fontWeight: 590, fontSize: 'var(--font-md)', color: 'var(--text-primary)', letterSpacing: '-0.015em' }}>
                        {item.name}
                      </span>
                      <span
                        data-tier={tier}
                        title={t(`import_modal.confidence_${tier}`)}
                        style={{
                          fontSize: 'var(--font-xs)',
                          padding: '2px 6px',
                          borderRadius: 'var(--radius-xs)',
                          ...TIER_BADGE_STYLE[tier],
                          fontWeight: 510,
                          display: 'inline-flex',
                          alignItems: 'center',
                          gap: '3px',
                        }}
                      >
                        <TierIcon size={11} strokeWidth={1.5} />
                        <span>{t('import_modal.match_rate', { rate: Math.round(active.confidence * 100) })}</span>
                      </span>
                      {sourceKind && (
                        <span
                          className="status-tag"
                          data-source={sourceKind}
                          style={{
                            fontSize: 'var(--font-xs)',
                            padding: '1px 6px',
                            borderRadius: 'var(--radius-xs)',
                            border: '1px solid var(--border-subtle)',
                            color: 'var(--text-secondary)',
                          }}
                        >
                          {t(`import_modal.sources.${sourceKind}`)}
                        </span>
                      )}
                      {candidates.length > 1 && (
                        <select
                          aria-label={`${item.name} ${t('import_modal.source_switch_label')}`}
                          value={selectedIdx}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => {
                            e.stopPropagation();
                            handleSelectSource(item.catalog_id, Number(e.target.value));
                          }}
                          style={{
                            fontSize: 'var(--font-xs)',
                            padding: '1px 6px',
                            borderRadius: 'var(--radius-xs)',
                            border: '1px solid var(--border-subtle)',
                            background: 'var(--bg-acrylic)',
                            color: 'var(--text-primary)',
                            cursor: 'pointer',
                          }}
                        >
                          {candidates.map((cand, idx) => {
                            const sk = cand.scanned.source_kind ?? 'registry';
                            const label = t(`import_modal.sources.${sk}`);
                            const pkgSuffix = cand.scanned.package_name ? ` · ${cand.scanned.package_name}` : '';
                            return (
                              <option key={`${sk}-${idx}`} value={idx}>
                                {`${label}${pkgSuffix}`}
                              </option>
                            );
                          })}
                        </select>
                      )}
                      {tier === 'low' && (
                        <span style={{ fontSize: 'var(--font-xs)', color: 'var(--status-warning)' }}>
                          {t('import_modal.low_confidence_hint')}
                        </span>
                      )}
                    </div>

                    {(detectedName || publisher || active.scanned.package_name || reasons.length > 0) && (
                      <div
                        style={{
                          fontSize: 'var(--font-sm)',
                          color: 'var(--text-secondary)',
                          marginTop: '4px',
                          display: 'flex',
                          alignItems: 'center',
                          gap: '8px',
                          flexWrap: 'wrap',
                        }}
                      >
                        {detectedName && <span>{t('import_modal.detected_name', { name: detectedName })}</span>}
                        {active.scanned.package_name && (
                          <span className="text-mono" style={{ color: 'var(--text-tertiary)' }}>
                            {t('import_modal.package_name', { pkg: active.scanned.package_name })}
                          </span>
                        )}
                        {publisher && (
                          <span style={{ color: 'var(--text-tertiary)' }}>
                            {t('import_modal.detected_publisher', { publisher })}
                          </span>
                        )}
                        {reasons.map((r) => (
                          <span
                            key={r}
                            data-reason={r}
                            style={{
                              fontSize: 'var(--font-xs)',
                              padding: '1px 6px',
                              borderRadius: 'var(--radius-xs)',
                              border: '1px solid var(--border-subtle)',
                              color: 'var(--text-tertiary)',
                            }}
                          >
                            {t(`import_modal.reasons.${r}`)}
                          </span>
                        ))}
                      </div>
                    )}

                    <div
                      style={{
                        fontSize: 'var(--font-sm)',
                        color: 'var(--text-secondary)',
                        marginTop: '4px',
                        display: 'flex',
                        gap: '12px',
                      }}
                    >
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
                        className="text-mono"
                        style={{
                          fontSize: 'var(--font-xs)',
                          color: 'var(--text-tertiary)',
                          marginTop: '3px',
                        }}
                        title={displayPath}
                      >
                        {active.resolved_executable_path ? (
                          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                            <Terminal size={11} />
                            <span>{t('import_modal.executable', { path: active.resolved_executable_path })}</span>
                          </span>
                        ) : (
                          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                            <Folder size={11} />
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
      <div
        className="modal-footer"
        style={{
          justifyContent: 'space-between',
        }}
      >
        <span
          style={{
            fontSize: 'var(--font-sm)',
            color: 'var(--text-tertiary)',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
            flex: 1,
            marginRight: '16px',
            display: 'inline-flex',
            alignItems: 'center',
            gap: '5px',
          }}
        >
          <Info size={13} style={{ color: 'var(--brand-primary)', flexShrink: 0 }} />
          <span>{t('import_modal.hint')}</span>
        </span>
        <div style={{ display: 'flex', gap: '10px', flexShrink: 0 }}>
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
                <span className="spinner-icon" style={{ width: '12px', height: '12px', borderWidth: '1.5px' }} />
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
