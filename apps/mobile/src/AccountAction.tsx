import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { active, useAccount, type AccountSnapshot, type Purpose } from './useAccount';
import { shared, t } from './i18n';

type Viewer = { generation: number; login: string };
type Scope = 'user' | 'read:org';

function identity(row?: AccountSnapshot, scope?: Scope): Viewer | undefined {
  if (!row?.user || active(row) || row.status !== 'signed_in' || row.user.is_expired) return;
  if (scope === 'user' && !row.user.has_list_scope) return;
  if (scope === 'read:org' && !row.user.has_org_scope) return;
  return { generation: row.generation, login: row.user.login };
}

// Private flags, drafts awaiting confirmation and in-flight callbacks must
// not survive a viewer change. Keep public content outside this boundary.
export function ViewerContent({ children }: { children: (viewer: Viewer) => ReactNode }) {
  const { snapshot, busy } = useAccount();
  const viewer = identity(snapshot);
  return viewer && !busy && <Fragment key={viewer.generation}>{children(viewer)}</Fragment>;
}

interface Action {
  purpose: Exclude<Purpose, 'account' | 'project'>;
  target: string;
  scope?: Scope;
  label: string;
  submit: (viewer: Viewer) => void;
}

export function AccountAction(props: Action) {
  const { snapshot, open, busy } = useAccount();
  const viewer = identity(snapshot, props.scope);
  if (!viewer || busy) {
    return <button className="btn-fluent btn-fill" disabled={!!busy} onClick={() => open(props.purpose)}>
      {props.label}
    </button>;
  }
  return <Confirm key={JSON.stringify([viewer.generation, props.purpose, props.scope, props.target])}
    {...props} viewer={viewer} />;
}

function Confirm({ label, viewer, scope, submit }: Action & { viewer: Viewer }) {
  const { check } = useAccount();
  const [phase, setPhase] = useState<'idle' | 'review' | 'checking' | 'changed'>('idle');
  const pending = useRef<symbol>(undefined);
  useLayoutEffect(() => () => { pending.current = undefined; }, []);

  async function confirm() {
    if (pending.current) return;
    const ticket = Symbol();
    pending.current = ticket;
    setPhase('checking');
    const current = identity(await check(viewer.generation), scope);
    if (pending.current !== ticket) return;
    pending.current = undefined;
    if (current?.login !== viewer.login) {
      setPhase('changed');
      return;
    }
    setPhase('idle');
    // A future write command must also check this generation in the core.
    submit(current);
  }
  return phase === 'review' || phase === 'checking' ? <div className="settings-actions">
    <span>{t('操作账号', 'Acting as')} <bdi>{viewer.login}</bdi></span>
    <button className="btn-fluent btn-primary" disabled={phase === 'checking'} onClick={confirm}>
      {t('确认', 'Confirm')} · {label}
    </button>
    <button className="btn-fluent btn-ghost" onClick={() => { pending.current = undefined; setPhase('idle'); }}>
      {shared('common', 'cancel')}
    </button>
  </div> : <>
    {phase === 'changed' && <p role="alert">{t('无法确认操作账号，请重试。', 'Could not verify the account. Try again.')}</p>}
    <button className="btn-fluent btn-fill" onClick={() => setPhase('review')}>{label}</button>
  </>;
}
