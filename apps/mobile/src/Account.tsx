import { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, ExternalLink, UserRound } from 'lucide-react';
import { CopyIcon } from '../../tauri/src/components/CopyIcon';
import { useCopy } from '../../tauri/src/components/useCopy';
import { CMD, tauriInvoke } from './commands';
import { Dialog, Loading, Notice } from './components';
import { shared, t } from './i18n';
import { active, useAccount, type AccountSnapshot, type Purpose } from './useAccount';
import './account.css';

function purposeText(purpose: Purpose) {
  switch (purpose) {
    case 'project': return t('用 GitHub 身份访问项目。无需登录也可浏览和本地收藏。', 'Use your GitHub identity for this project. Browsing and local favorites work without signing in.');
    case 'star': return t('登录后可在 GitHub 上为项目加星。', 'Sign in to star this repository on GitHub.');
    case 'follow': return t('登录后可在 GitHub 上关注开发者。', 'Sign in to follow this developer on GitHub.');
    case 'profile': return t('登录后可读取你的 GitHub 项目偏好。', 'Sign in to read your GitHub project preferences.');
    case 'comment': return t('登录后可用 GitHub 身份参与广场讨论。', 'Sign in to comment on Launchpad with your GitHub account.');
    case 'account': return t('在浏览器中向 GitHub 授权。你也可以继续匿名浏览。', 'Authorize YeZi on GitHub in your browser, or continue browsing anonymously.');
  }
}

function status(row?: AccountSnapshot, failed = false) {
  if (failed || row?.status === 'unavailable') return t('无法读取账号', 'Could not read account');
  if (!row) return t('正在读取账号…', 'Loading account…');
  if (active(row)) return t('等待授权', 'Awaiting authorization');
  if (row.flow === 'interrupted') return t('登录已中断，请重新登录', 'Sign-in interrupted. Start again.');
  if (row.status === 'expired' || row.user?.is_expired) return t('授权已过期', 'Authorization expired');
  if (row.status === 'offline') return t('离线 · 无法验证授权', 'Offline · Cannot verify authorization');
  if (!row.user) return t('未登录', 'Signed out');
  const missing = [!row.user.has_list_scope && 'user', !row.user.has_org_scope && 'read:org'].filter(Boolean);
  return missing.length
    ? t('缺少授权 · ', 'Missing permissions · ') + missing.join(', ')
    : t('已授权', 'Authorized');
}

function Avatar({ url, login }: { url: string; login: string }) {
  const [failed, setFailed] = useState(false);
  return !failed && url.startsWith('data:image/')
    ? <img src={url} alt="" onError={() => setFailed(true)} />
    : login.slice(0, 1).toUpperCase();
}

function Identity() {
  const { snapshot, failed, busy } = useAccount();
  const user = snapshot?.user;
  return <>
    <span className="account-avatar" aria-hidden="true">
      {user ? <Avatar key={user.avatar_url} url={user.avatar_url} login={user.login} /> : <UserRound />}
    </span>
    <span className="account-name">
      <bdi>{user?.login || 'GitHub'}</bdi>
      <span>{busy === 'logout' ? t('正在退出…', 'Signing out…') : status(snapshot, failed)}</span>
    </span>
  </>;
}

export function AccountEntry({ project = false }: { project?: boolean }) {
  const { open, snapshot, failed } = useAccount();
  return <button className={'btn-fluent btn-ghost account-entry' + (project ? '' : ' option')} aria-haspopup="dialog"
    onClick={() => open(project ? 'project' : 'account')}>
    {project
      ? <>{snapshot?.user && <UserRound aria-hidden="true" />}{failed || snapshot?.status !== 'anonymous'
          ? t('GitHub 账号', 'GitHub account') : t('登录 GitHub', 'Sign in to GitHub')}</>
      : <><Identity /><ChevronRight aria-hidden="true" /></>}
  </button>;
}

function fault(flow: AccountSnapshot['flow']) {
  switch (flow) {
    case 'denied': return t('授权已拒绝。你可以重新获取用户码。', 'Authorization denied. Get a new code to try again.');
    case 'expired': return t('用户码已过期，请重新获取。', 'The code expired. Get a new one.');
    case 'failed': return t('无法完成登录，请检查网络后重试。', 'Could not sign in. Check your connection and try again.');
    case 'network': return t('网络连接失败，已停止检查。请联网后重试。', 'Network unavailable. Checks stopped. Reconnect and try again.');
    case 'interrupted': return t('登录已中断。请重新获取用户码。', 'Sign-in interrupted. Get a new code.');
    case 'invalid_client': return t('请检查 Client ID 和设备授权设置。', 'Check your Client ID and device flow settings.');
    case 'storage': return t('账号存储不可用。请检查本机存储后重试。', 'Account storage unavailable. Check local storage and retry.');
  }
}

function Verification({ row }: { row: AccountSnapshot }) {
  const [pending, setPending] = useState<'copy' | 'open'>();
  const { capabilities } = useAccount();
  const { copy, copiedKey, failedKey } = useCopy();
  const copied = copiedKey === 'code';
  const [openFailed, setOpenFailed] = useState(false);
  const locked = useRef(false);
  async function act(action: 'copy' | 'open') {
    if (locked.current) return;
    locked.current = true;
    setPending(action);
    const invoke = () => tauriInvoke<boolean>(CMD.accountAction, 5_000, { action, attempt: row.attempt });
    if (action === 'copy') {
      await copy('code', async () => {
        if (!await invoke()) throw Error();
      });
    } else {
      setOpenFailed(!await invoke().catch(() => false));
    }
    locked.current = false;
    setPending(undefined);
  }
  return <>
    <p>{t('在 GitHub 授权页输入此用户码', 'Enter this code on GitHub')}</p>
    <bdi className="account-code" dir="ltr">{row.user_code}</bdi>
    {capabilities?.copy_verification === true &&
      <button className="btn-fluent btn-fill account-copy" disabled={!!pending} onClick={() => act('copy')}
        aria-label={copied ? t('已复制', 'Copied') : undefined}>
        <CopyIcon copied={copied} size={18} />{t('复制用户码', 'Copy code')}
      </button>}
    {failedKey && <p role="alert">{t('复制失败，请手动输入。', 'Copy failed. Enter the code manually.')}</p>}
    {capabilities?.open_verification === true &&
      <button className="btn-fluent btn-primary account-open" disabled={!!pending} onClick={() => act('open')}>
        <ExternalLink aria-hidden="true" />{t('打开浏览器', 'Open browser')}
      </button>}
    {openFailed && <p role="alert">{t('未打开浏览器，请手动访问以下地址。', 'Could not open the browser. Visit this address manually.')}</p>}
    <bdi className="account-uri" dir="ltr">{row.verification_uri}</bdi>
    <p className="caption" role="status">
      {row.failures
        ? t('暂时无法连接，稍后自动重试。', 'Connection lost. Retrying automatically.')
        : t('等待授权，完成后返回叶子。', 'Waiting for approval. Return to YeZi when done.')}
    </p>
  </>;
}

function Login({ row, purpose }: { row: AccountSnapshot; purpose: Purpose }) {
  const { start, logout, retry, busy } = useAccount();
  const [custom, setCustom] = useState(!!row.client_id);
  const [draft, setDraft] = useState<string>();
  const client = draft ?? row.client_id;
  const error = fault(row.flow);
  const authorized = row.status === 'signed_in' && row.user?.has_list_scope && row.user.has_org_scope;
  const canLogout = !!row.user || row.status === 'unavailable' || row.status === 'expired';
  const pending = busy === 'logout' || busy === 'cancel';
  if (row.flow === 'starting') return <Loading>{t('正在获取用户码…', 'Requesting a code…')}</Loading>;
  if (row.flow === 'waiting') return <Verification key={row.attempt} row={row} />;
  return <>
    {canLogout && <div className="account-identity"><Identity /></div>}
    {error && <p role="alert">{error}</p>}
    {row.flow === 'network' && row.user_code && <>
      <bdi className="account-code" dir="ltr">{row.user_code}</bdi>
      <bdi className="account-uri" dir="ltr">{row.verification_uri}</bdi>
    </>}
    {(!authorized || purpose !== 'account') && <p>{purposeText(purpose)}</p>}
    {purpose !== 'account' && purpose !== 'project' &&
      <p className="caption">{t('返回后需再次确认操作。', 'Confirm your action after returning.')}</p>}
    {row.status !== 'unavailable' && <>
      <button className="btn-fluent btn-primary account-start" disabled={pending} onClick={() => start(client)}>
        {error ? t('重新获取用户码', 'Get a new code') : authorized ? t('切换账号', 'Switch account')
          : canLogout ? t('重新授权', 'Reauthorize') : t('获取用户码', 'Get code')}
      </button>
      <button className="btn-fluent btn-ghost account-custom" aria-expanded={custom} onClick={() => setCustom(!custom)}>
        {client ? t('自定义 Client ID', 'Custom Client ID') : t('默认 Client ID', 'Default Client ID')}
        <ChevronDown aria-hidden="true" />
      </button>
      {custom && <>
        <input type="text" aria-label="Client ID" className="settings-input account-client" value={client}
          autoCorrect="off" autoCapitalize="off" autoComplete="off" spellCheck={false} disabled={pending}
          placeholder={t('留空使用默认值', 'Leave blank for default')}
          onChange={event => setDraft(event.target.value)} />
        <p className="caption">{t('仅填写公开的 Client ID，留空恢复默认值。', 'Use only a public Client ID. Clear to restore the default.')}</p>
      </>}
    </>}
    {canLogout && <div className="settings-actions">
      <button className="btn-fluent btn-fill account-refresh" disabled={pending || busy === 'refresh'} onClick={retry}>
        {busy === 'refresh' ? t('正在刷新…', 'Refreshing…') : t('刷新', 'Refresh')}
      </button>
      <button className="btn-fluent btn-ghost account-logout" disabled={pending} onClick={logout}>
        {t('退出登录', 'Sign out')}
      </button>
    </div>}
  </>;
}

export function AccountDialog({ purpose }: { purpose: Purpose }) {
  const { snapshot, failed, retry } = useAccount();
  const panel = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (panel.current?.parentElement) panel.current.parentElement.scrollTop = 0;
  }, [snapshot?.flow, snapshot?.generation, snapshot?.status, failed]);
  return <Dialog title={t('GitHub 账号', 'GitHub account')}>
    <div ref={panel} className="account-panel">
      {failed ? <Notice retry={retry}>{t('无法确认账号状态，请重试。', 'Could not verify account status. Try again.')}</Notice>
        : snapshot ? <Login row={snapshot} purpose={purpose} />
          : <Loading>{t('正在读取账号…', 'Loading account…')}</Loading>}
      <button className="btn-fluent btn-ghost account-cancel" onClick={() => history.back()}>
        {shared('common', 'cancel')}
      </button>
    </div>
  </Dialog>;
}
