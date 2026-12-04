import React, { useEffect, useRef, useState } from 'react';
import { AlertTriangle, AlertCircle, Copy, Check, ExternalLink, LogIn, LogOut } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { GitHubIcon } from './icons/PlatformIcons';
import { OAuthUser } from '../types';
import { tauriApi } from '../services/api';
import { notifyToast } from '../useToasts';
import { CachedAvatar } from './CachedAvatar';

interface DeviceSession {
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  deadline: number;
  intervalMs: number;
}

type MissingOAuthScope = 'user' | 'read:org';

function getMissingScopes(user: OAuthUser | null): MissingOAuthScope[] {
  if (!user) return [];
  const missing: MissingOAuthScope[] = [];
  if (user.has_list_scope === false) missing.push('user');
  if (user.has_org_scope === false) missing.push('read:org');
  return missing;
}

export const OAuthAccountCard: React.FC = () => {
  const { t } = useTranslation();
  const [user, setUser] = useState<OAuthUser | null>(null);
  const [isLoadingUser, setIsLoadingUser] = useState(true);
  const [session, setSession] = useState<DeviceSession | null>(null);
  const [isStarting, setIsStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const pollTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  // 连续轮询网络失败计数：抖动不断会话，攒够次数才停（用户码保留展示）
  const pollFailRef = useRef(0);
  // 轮询会话取消标志：unmount/手动取消置位。in-flight poll 无法 abort，
  // 返回后凭此标志丢弃结果且不重排定时器，防止卸载后轮询泄漏到 deadline。
  const pollCancelledRef = useRef(false);
  const mountedRef = useRef(true);

  const loadUser = async () => {
    setIsLoadingUser(true);
    try {
      const u = await tauriApi.getOAuthUser();
      if (mountedRef.current) setUser(u);
    } catch {
      if (mountedRef.current) setUser(null);
    } finally {
      if (mountedRef.current) setIsLoadingUser(false);
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    loadUser();
    const refresh = () => loadUser();
    window.addEventListener('yezi:oauth-changed', refresh);
    return () => {
      mountedRef.current = false;
      window.removeEventListener('yezi:oauth-changed', refresh);
      pollCancelledRef.current = true;
      stopPolling();
    };
  }, []);

  const stopPolling = () => {
    if (pollTimerRef.current) {
      clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  };

  const schedulePoll = (deviceCode: string, deadline: number, intervalMs: number) => {
    stopPolling();
    pollTimerRef.current = setTimeout(async () => {
      if (pollCancelledRef.current) return;
      if (Date.now() > deadline) {
        setError(t('oauth.poll_timeout'));
        setSession(null);
        return;
      }
      try {
        const res = await tauriApi.oauthDevicePoll(deviceCode);
        if (pollCancelledRef.current) return;
        pollFailRef.current = 0;
        if (res.status === 'authorized') {
          stopPolling();
          setSession(null);
          setError(null);
          await loadUser();
          // 设备码授权在浏览器里完成，回到应用时这是唯一的完成提示。
          notifyToast(t('oauth.login_success'), 'success');
          window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
        } else if (res.status === 'expired' || res.status === 'denied') {
          stopPolling();
          setSession(null);
          setError(res.status === 'expired' ? t('oauth.poll_expired') : t('oauth.poll_denied'));
        } else if (res.status === 'error') {
          stopPolling();
          setSession(null);
          setError(res.message || t('oauth.poll_error'));
        } else {
          schedulePoll(deviceCode, deadline, intervalMs);
        }
      } catch (e) {
        if (pollCancelledRef.current) return;
        const detail = String(e);
        // 参数/调用错误与网络抖动要区分：前者停轮询并展示完整错误，后者才重试。
        if (detail.includes('invalid args')) {
          stopPolling();
          setError(t('oauth.invoke_error', { error: detail }));
          return;
        }
        // 轮询只是查状态，网络抖动不断会话：提示后继续下一轮；
        // 连续多次失败才停，且保留用户码展示，用户可检查网络后重来。
        pollFailRef.current += 1;
        if (pollFailRef.current >= 10) {
          stopPolling();
          setError(t('oauth.network_failed'));
          return;
        }
        setError(t('oauth.network_retry', { count: pollFailRef.current, error: detail }));
        schedulePoll(deviceCode, deadline, intervalMs);
      }
    }, intervalMs);
  };

  const handleLogin = async () => {
    setIsStarting(true);
    setError(null);
    pollFailRef.current = 0;
    pollCancelledRef.current = false;
    try {
      const res = await tauriApi.oauthDeviceStart();
      if (pollCancelledRef.current || !mountedRef.current) return;
      const deadline = Date.now() + res.expires_in * 1000;
      const intervalMs = Math.max(1000, res.interval * 1000);
      const verificationUri = res.verification_uri_complete || res.verification_uri;
      setSession({
        deviceCode: res.device_code,
        userCode: res.user_code,
        verificationUri,
        deadline,
        intervalMs,
      });
      schedulePoll(res.device_code, deadline, intervalMs);
      // 成功即自动拉起浏览器授权页；失败也不阻塞，卡片上仍保留手动按钮
      try {
        await tauriApi.openUrl(verificationUri);
      } catch {
        // ignore：用户可点「前往授权页」手动打开
      }
    } catch (e) {
      if (!pollCancelledRef.current && mountedRef.current) {
        setError(t('oauth.login_failed', { error: String(e) }));
      }
    } finally {
      if (mountedRef.current) {
        setIsStarting(false);
      }
    }
  };

  const handleCancelSession = () => {
    pollCancelledRef.current = true;
    stopPolling();
    pollFailRef.current = 0;
    setSession(null);
    setError(null);
  };

  const handleCopyCode = async () => {
    if (!session) return;
    try {
      await navigator.clipboard.writeText(session.userCode);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setError(t('oauth.copy_failed'));
    }
  };

  const handleLogout = async () => {
    try {
      await tauriApi.oauthLogout();
    } catch (e) {
      notifyToast(t('oauth.logout_failed', { error: String(e) }), 'error');
      return;
    }
    setUser(null);
    window.dispatchEvent(new CustomEvent('yezi:oauth-changed'));
  };

  const missingScopes = getMissingScopes(user);
  const missingScopeDesc =
    missingScopes.length === 2
      ? t('oauth.both_scopes_alert_desc')
      : missingScopes[0] === 'user'
        ? t('oauth.scope_alert_desc')
        : t('oauth.org_scope_alert_desc');

  return (
    <div className="settings-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: '12px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '10px' }}>
        <div className="settings-row-info">
          <span style={{ fontWeight: 510, display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
            <GitHubIcon size={16} />
            <span>{t('oauth.title')}</span>
          </span>
          <span className="settings-row-desc">
            {user
              ? user.is_expired
                ? t('oauth.desc_expired')
                : t('oauth.desc_logged_in')
              : t('oauth.desc_anonymous')}
          </span>
        </div>
        {isLoadingUser ? (
          <span style={{ fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)' }}>{t('oauth.loading_user')}</span>
        ) : user ? (
          <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
            <div style={{ position: 'relative', display: 'inline-flex', alignItems: 'center' }}>
              {user.avatar_url && (
                <CachedAvatar
                  src={user.avatar_url}
                  login={user.login}
                  size={28}
                  dimmed={user.is_expired}
                  dimmedOpacity={0.6}
                />
              )}
              {user.is_expired && (
                <span
                  style={{
                    position: 'absolute',
                    right: '-2px',
                    bottom: '-2px',
                    width: '8px',
                    height: '8px',
                    borderRadius: '50%',
                    backgroundColor: '#eab308',
                    border: '2px solid var(--bg-canvas)',
                  }}
                  title={t('oauth.expired_tag')}
                />
              )}
            </div>
            <span style={{ fontSize: 'var(--font-base)', fontWeight: 510, color: user.is_expired ? '#eab308' : undefined }}>
              {user.login} {user.is_expired && t('oauth.expired_tag')}
            </span>
            {user.is_expired ? (
              <button
                type="button"
                className="btn-fluent btn-fill btn-compact"
                disabled={isStarting}
                onClick={handleLogin}
              >
                <LogIn size={13} strokeWidth={1.5} />
                <span>{t('oauth.relogin')}</span>
              </button>
            ) : null}
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={handleLogout}
            >
              <LogOut size={13} strokeWidth={1.5} />
              <span>{t('oauth.logout')}</span>
            </button>
          </div>
        ) : (
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            disabled={isStarting}
            onClick={handleLogin}
          >
            <LogIn size={13} strokeWidth={1.5} />
            <span>{isStarting ? t('oauth.starting') : t('oauth.login')}</span>
          </button>
        )}
      </div>

      {user && user.is_expired && !session && (
        <div
          style={{
            padding: '10px 14px',
            borderRadius: '6px',
            background: 'rgba(234, 179, 8, 0.1)',
            border: '1px solid rgba(234, 179, 8, 0.3)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '12px',
            marginTop: '4px',
          }}
        >
          <div style={{ fontSize: 'var(--font-sm)', color: '#eab308', lineHeight: '1.5', display: 'flex', alignItems: 'center', gap: '8px' }}>
            <AlertTriangle size={15} style={{ flexShrink: 0 }} />
            <span>
              <strong>{t('oauth.token_expired_title')}</strong>: {t('oauth.token_expired_desc')}
            </span>
          </div>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            onClick={handleLogin}
            disabled={isStarting}
          >
            {t('oauth.reauth_now')}
          </button>
        </div>
      )}

      {user && !user.is_expired && missingScopes.length > 0 && !session && (
        <div
          style={{
            padding: '10px 14px',
            borderRadius: '6px',
            background: 'rgba(234, 179, 8, 0.1)',
            border: '1px solid rgba(234, 179, 8, 0.3)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '12px',
            marginTop: '4px',
          }}
        >
          <div style={{ fontSize: 'var(--font-sm)', color: 'var(--status-warning)', lineHeight: '1.5', display: 'flex', alignItems: 'center', gap: '6px' }}>
            <AlertTriangle size={14} style={{ flexShrink: 0 }} />
            <span>
              <strong>{t('oauth.scope_alert_title')}</strong>: {missingScopeDesc}
            </span>
          </div>
          <button
            type="button"
            className="btn-fluent btn-fill btn-compact"
            disabled={isStarting}
            onClick={handleLogin}
          >
            {isStarting ? t('oauth.starting') : t('oauth.reauth')}
          </button>
        </div>
      )}

      {error && (
        <span style={{ fontSize: 'var(--font-sm)', color: 'var(--status-danger)', display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
          <AlertCircle size={13} />
          <span>{error}</span>
        </span>
      )}

      {session && (
        <div
          style={{
            padding: '14px 16px',
            borderRadius: '8px',
            background: 'var(--bg-fill-control)',
            display: 'flex',
            flexDirection: 'column',
            gap: '10px',
          }}
        >
          <span style={{ fontSize: 'var(--font-base)', fontWeight: 590, letterSpacing: '-0.015em' }}>{t('oauth.complete_in_browser')}</span>
          <div style={{ display: 'flex', alignItems: 'center', gap: '10px', flexWrap: 'wrap' }}>
            <code
              style={{
                fontSize: 'calc(20px * var(--font-scale))',
                fontWeight: 590,
                letterSpacing: '3px',
                padding: '6px 14px',
                borderRadius: 'var(--radius-sm)',
                background: 'var(--bg-acrylic-card)',
                userSelect: 'all',
              }}
            >
              {session.userCode}
            </code>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={handleCopyCode}
            >
              {copied ? <Check size={13} /> : <Copy size={13} />}
              <span>{copied ? t('oauth.copied') : t('oauth.copy_code')}</span>
            </button>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={() => tauriApi.openUrl(session.verificationUri)}
            >
              <span>{t('oauth.open_auth_page')}</span>
              <ExternalLink size={13} />
            </button>
            <button
              type="button"
              className="btn-fluent btn-fill btn-compact"
              onClick={handleCancelSession}
            >
              {t('common.cancel')}
            </button>
          </div>
          <span style={{ fontSize: 'var(--font-sm)', color: 'var(--text-tertiary)' }}>
            {t('oauth.enter_code_hint')}
          </span>
        </div>
      )}
    </div>
  );
};
