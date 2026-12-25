import React, { useEffect, useRef, useState } from 'react';
import { Download, RotateCcw, CircleArrowUp } from 'lucide-react';
import type { DownloadEvent, Update } from '@tauri-apps/plugin-updater';
import { useTranslation } from 'react-i18next';
import { notifyToast } from '../useToasts';
import type { NoticeTone } from '../types';
import { getAppRepo } from '../config/projectConfig';
import { isTauri } from '../services/api';
import { closeWindow, flushWindowWrites } from '../services/desktop';
import {
  cancelClientUpdate, checkClientUpdate, downloadClientUpdate, restartClientUpdate,
  type ClientUpdateOffer,
} from '../services/clientUpdate';
import { InlineNotice } from './InlineNotice';
import { SettingsRow } from './SettingsRow';

type UpdatePhase =
  | { kind: 'idle' }
  | { kind: 'checking' }
  | { kind: 'latest'; currentVersion: string }
  | { kind: 'available'; version: string; currentVersion: string; notes: string }
  | { kind: 'downloading'; version: string; percent: number | null; offerId?: number; cancelPending?: boolean }
  | { kind: 'manual'; path: string }
  | { kind: 'installer_launched'; error?: string }
  | { kind: 'ready'; version: string }
  | { kind: 'error'; message: string; retry?: ClientUpdateOffer; fallback?: { label: string; url: string } };

type UpdateHandle = { backend: 'legacy'; update: Update } | { backend: 'core'; update: ClientUpdateOffer };

// Stable uses the retained plugin unless the binary was built for Core acceptance.
export const ClientUpdateRow: React.FC = () => {
  const { t } = useTranslation();
  const [phase, setPhase] = useState<UpdatePhase>({ kind: 'idle' });
  const [updateHandle, setUpdateHandle] = useState<UpdateHandle | null>(null);
  const [restartError, setRestartError] = useState<string | null>(null);
  const busy = useRef(false);
  const releasePage = useRef(`https://github.com/${getAppRepo().replace(/^\/+|\/+$/g, '')}/releases/latest`);
  // 设置页仅在当前视图渲染：结果落地时若本行已卸载（用户已离开设置页），行内状态无人可见，改由 Toast 告知。
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const notifyIfAway = (message: string, type: NoticeTone) => {
    if (!mountedRef.current) notifyToast(message, type);
  };

  const fallback = () => releasePage.current
    ? { label: t('client_update.open_releases_page'), url: releasePage.current }
    : undefined;
  const fail = (message: string, link?: { label: string; url: string }, retry?: ClientUpdateOffer) => {
    setPhase({ kind: 'error', message, fallback: link, retry });
    notifyIfAway(message, 'error');
  };

  const showAvailable = (version: string, currentVersion: string, notes: string) => {
    setPhase({ kind: 'available', version, currentVersion, notes });
  };

  const handleCheck = async () => {
    if (!isTauri) {
      fail(t('client_update.tauri_only'));
      return;
    }
    if (busy.current) return;
    busy.current = true;
    setPhase({ kind: 'checking' });
    setRestartError(null);
    setUpdateHandle(null);
    try {
      const backend = await checkClientUpdate();
      if (backend.kind === 'core') {
        releasePage.current = backend.releases_url;
        const update = backend.result;
        if (update.kind === 'ready') {
          setPhase({ kind: 'ready', version: update.version });
          return;
        }
        if (update.kind === 'latest') {
          setPhase({ kind: 'latest', currentVersion: update.current_version });
          notifyIfAway(t('client_update.latest'), 'success');
          return;
        }
        setUpdateHandle({ backend: 'core', update });
        showAvailable(update.version, update.current_version, update.notes);
        notifyIfAway(t('client_update.available', { version: update.version }), 'info');
        return;
      }

      const { check } = await import('@tauri-apps/plugin-updater');
      const update = await check();
      if (!update) {
        setPhase({ kind: 'latest', currentVersion: '' });
        notifyIfAway(t('client_update.latest'), 'success');
        return;
      }
      if (!mountedRef.current) {
        await update.close().catch(() => undefined);
      } else {
        setUpdateHandle({ backend: 'legacy', update });
        showAvailable(update.version, update.currentVersion, update.body || '');
      }
      notifyIfAway(t('client_update.available', { version: update.version }), 'info');
    } catch (e) {
      fail(t('client_update.check_failed', { error: String(e) }), fallback());
    } finally {
      busy.current = false;
    }
  };

  const handleDownloadAndInstall = async () => {
    if (!updateHandle || busy.current) return;
    busy.current = true;
    const version = updateHandle.update.version;
    const offerId = updateHandle.backend === 'core' ? updateHandle.update.id : undefined;
    const onProgress = (downloaded: number, total: number | null) => {
      const percent = total && total > 0 ? Math.min(99, Math.floor(downloaded * 100 / total)) : null;
      setPhase(previous => previous.kind === 'downloading' ? { ...previous, percent } : previous);
    };

    try {
      await flushWindowWrites();
      setPhase({ kind: 'downloading', version, percent: null, offerId });
      if (updateHandle.backend === 'core') {
        const update = updateHandle.update;
        const result = await downloadClientUpdate(update.id, ({ downloaded, total }) => onProgress(downloaded, total));
        if (result.kind === 'cancelled') {
          showAvailable(version, update.current_version, update.notes);
          notifyIfAway(t('client_update.cancelled'), 'info');
          return;
        }
        if (result.kind === 'manual') {
          setPhase({ kind: 'manual', path: result.path });
          notifyIfAway(t('client_update.manual_install_deb', { path: result.path }), 'info');
          return;
        }
        if (result.kind === 'installer_launched') {
          setPhase({ kind: 'installer_launched' });
          try {
            await flushWindowWrites();
            await closeWindow();
          } catch (e) {
            const error = t('client_update.installer_close_failed', { error: String(e) });
            setPhase({ kind: 'installer_launched', error });
            notifyIfAway(error, 'error');
          }
          return;
        }
      } else {
        let total: number | null = null;
        let downloaded = 0;
        await updateHandle.update.download((event: DownloadEvent) => {
          if (event.event === 'Started') total = event.data.contentLength ?? null;
          if (event.event === 'Progress') downloaded += event.data.chunkLength;
          onProgress(downloaded, total);
        });
        // Windows 插件在安装器启动后直接退出，必须在 install 之前等设置写完。
        await flushWindowWrites();
        await updateHandle.update.install();
      }
      setPhase({ kind: 'ready', version });
      notifyIfAway(t('client_update.ready_toast', { version }), 'success');
    } catch (e) {
      fail(t('client_update.download_failed', { error: String(e) }), fallback(),
        updateHandle.backend === 'core' ? updateHandle.update : undefined);
    } finally {
      if (updateHandle.backend === 'legacy') {
        await updateHandle.update.close().catch(() => undefined);
        setUpdateHandle(null);
      }
      busy.current = false;
    }
  };

  const handleCancel = async (offerId: number) => {
    setPhase(previous => previous.kind === 'downloading' ? { ...previous, cancelPending: true } : previous);
    try {
      // False means the verified package already crossed the handoff boundary.
      // The download result must still report install or failure; never show a false cancellation.
      if (!await cancelClientUpdate(offerId)) {
        setPhase(previous => previous.kind === 'downloading' ? { ...previous, cancelPending: false } : previous);
      }
    } catch {
      setPhase(previous => previous.kind === 'downloading' ? { ...previous, cancelPending: false } : previous);
    }
  };

  const handleRestart = async () => {
    if (busy.current) return;
    busy.current = true;
    setRestartError(null);
    try {
      await flushWindowWrites();
      const result = await restartClientUpdate();
      if (result?.kind === 'simulated' && phase.kind === 'ready') {
        setPhase({ kind: 'latest', currentVersion: phase.version });
      }
    } catch (e) {
      const message = t('client_update.relaunch_failed', { error: String(e) });
      setRestartError(message);
      notifyIfAway(message, 'error');
    } finally {
      busy.current = false;
    }
  };

  const renderAction = () => {
    switch (phase.kind) {
      case 'checking':
        return (
          <button type="button" className="btn-fluent btn-fill btn-compact" disabled>
            <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
            <span>{t('client_update.checking')}</span>
          </button>
        );
      case 'available':
        return (
          <button type="button" className="btn-fluent btn-fill btn-compact" onClick={handleDownloadAndInstall}>
            <Download size={13} strokeWidth={1.5} />
            <span>{t('client_update.download_and_install', { version: phase.version })}</span>
          </button>
        );
      case 'downloading': {
        const { offerId } = phase;
        return (
          <div style={{ display: 'flex', gap: 6 }}>
            <button type="button" className="btn-fluent btn-fill btn-compact" disabled>
              <RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />
              <span>{phase.percent !== null ? t('client_update.downloading_percent', { percent: phase.percent }) : t('client_update.downloading_btn')}</span>
            </button>
            {offerId !== undefined && (
              <button type="button" className="btn-fluent btn-compact"
                disabled={phase.cancelPending} onClick={() => void handleCancel(offerId)}>
                {t('client_update.cancel_btn')}
              </button>
            )}
          </div>
        );
      }
      case 'installer_launched':
        return null;
      case 'error':
        if (!phase.retry) break;
        return (
          <div style={{ display: 'flex', gap: 6 }}>
            <button type="button" className="btn-fluent btn-fill btn-compact" onClick={handleDownloadAndInstall}>
              {t('client_update.retry_btn')}
            </button>
            <button type="button" className="btn-fluent btn-compact" onClick={handleCheck}>
              {t('client_update.check_btn')}
            </button>
          </div>
        );
      case 'ready':
        return (
          <button type="button" className="btn-fluent btn-fill btn-compact" onClick={handleRestart}>
            <RotateCcw size={13} strokeWidth={1.5} />
            <span>{t('client_update.restart_btn')}</span>
          </button>
        );
    }
    return (
      <button type="button" className="btn-fluent btn-fill btn-compact" onClick={handleCheck}>
        <span>{t('client_update.check_btn')}</span>
      </button>
    );
  };

  const renderStatus = () => {
    switch (phase.kind) {
      case 'idle':
      case 'checking':
        return null;
      case 'latest':
        return <InlineNotice tone="success">{t('client_update.latest')}</InlineNotice>;
      case 'available':
        return (
          <InlineNotice tone="info" icon={<CircleArrowUp size={13} strokeWidth={1.5} />}>
            {t('client_update.available', { version: phase.version })}
            {phase.currentVersion ? ` (${t('client_update.current_version', { version: phase.currentVersion })})` : ''}
            {phase.notes ? ` — ${phase.notes.slice(0, 120)}` : ''}
          </InlineNotice>
        );
      case 'downloading':
        return (
          <InlineNotice tone="info" icon={<RotateCcw size={13} strokeWidth={1.5} className="icon-spin" />}>
            {t('client_update.downloading_package', { percent: phase.percent !== null ? ` (${phase.percent}%)` : '' })}
          </InlineNotice>
        );
      case 'manual':
        return <InlineNotice tone="warning">{t('client_update.manual_install_deb', { path: phase.path })}</InlineNotice>;
      case 'installer_launched':
        return phase.error ? <InlineNotice tone="error" role="alert">{phase.error}</InlineNotice> : null;
      case 'ready':
        return restartError
          ? <InlineNotice tone="error" role="alert">{restartError}</InlineNotice>
          : (
            <InlineNotice tone="success">
              {t('client_update.ready', { version: phase.version })}
              {t('client_update.click_restart_hint')}
            </InlineNotice>
          );
      case 'error':
        return (
          <InlineNotice
            tone="error"
            role="alert"
            action={
              phase.fallback && (
                <a
                  href={phase.fallback.url}
                  target="_blank"
                  rel="noopener noreferrer"
                  style={{ fontSize: 'var(--font-sm)', color: 'var(--brand-primary)', textDecoration: 'underline' }}
                >
                  {phase.fallback.label}
                </a>
              )
            }
          >
            {phase.message}
          </InlineNotice>
        );
    }
  };

  return (
    <SettingsRow title={t('client_update.title')} status={renderStatus()}>
      {renderAction()}
    </SettingsRow>
  );
};
