/** 测试应用主操作的判定 `resolveInstallAction`、点击分流 `runInstallAction` 与紧凑按钮。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import '../i18n';
import { InstallActionButton, resolveInstallAction, runInstallAction } from './InstallActionButton';

afterEach(cleanup);

const WITH_PLATFORMS = { platforms: ['windows'] };
const NOOP_ACTIONS = { onOpenDetail: () => {}, onQuickInstall: () => {} };
const NO_PLATFORMS = { platforms: [] };

describe('resolveInstallAction', () => {
  it('installed with managed list not loaded is unknown', () => {
    expect(resolveInstallAction(WITH_PLATFORMS, { isInstalled: true, isManaged: null })).toBe('unknown');
  });

  it('managed app is managed', () => {
    expect(resolveInstallAction(WITH_PLATFORMS, { isInstalled: true, isManaged: true })).toBe('managed');
  });

  it('not installed with platforms is a plain get', () => {
    expect(resolveInstallAction(WITH_PLATFORMS, { isInstalled: false, isManaged: null })).toBe('get');
  });

  it('installing wins over get and managed', () => {
    expect(resolveInstallAction(WITH_PLATFORMS, { isInstalled: false, isManaged: null, isInstalling: true })).toBe('installing');
    expect(resolveInstallAction(WITH_PLATFORMS, { isInstalled: true, isManaged: true, isInstalling: true })).toBe('installing');
  });

  it('not installed without platforms degrades to detail, even while installing', () => {
    expect(resolveInstallAction(NO_PLATFORMS, { isInstalled: false, isManaged: false })).toBe('detail');
    expect(resolveInstallAction(NO_PLATFORMS, { isInstalled: false, isManaged: false, isInstalling: true })).toBe('detail');
  });

  it('installed but unmanaged rows are a get even without platforms', () => {
    expect(resolveInstallAction(NO_PLATFORMS, { isInstalled: true, isManaged: false })).toBe('get');
  });
});

describe('runInstallAction', () => {
  it.each([
    ['detail', 'open'],
    ['managed', 'open'],
    ['get', 'install'],
    ['installing', 'none'],
    ['unknown', 'none'],
  ] as const)('%s → %s', (kind, expected) => {
    const open = vi.fn();
    const install = vi.fn();
    runInstallAction(kind, 'o/a', { onOpenDetail: open, onQuickInstall: install });
    expect(open.mock.calls.length > 0 ? 'open' : install.mock.calls.length > 0 ? 'install' : 'none').toBe(expected);
  });
});

describe('InstallActionButton', () => {
  const app = { id: 'o/a', name: 'A', platforms: ['windows'] };
  const notInstalled = { isInstalled: false, isManaged: null };

  it('get installs and does not open detail', () => {
    const onOpenDetail = vi.fn();
    const onQuickInstall = vi.fn();
    render(<InstallActionButton app={app} status={notInstalled} actions={{ onOpenDetail, onQuickInstall }} />);
    fireEvent.click(screen.getByRole('button'));
    expect(onQuickInstall).toHaveBeenCalledWith('o/a');
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('managed opens detail and carries the managed badge', () => {
    const onOpenDetail = vi.fn();
    const onQuickInstall = vi.fn();
    render(
      <InstallActionButton
        app={app}
        status={{ isInstalled: true, isManaged: true }}
        actions={{ onOpenDetail, onQuickInstall }}
      />,
    );
    const btn = screen.getByRole('button');
    expect(btn.getAttribute('data-badge')).toBe('managed');
    expect(btn.className).toContain('btn-installed');
    fireEvent.click(btn);
    expect(onOpenDetail).toHaveBeenCalledWith('o/a');
    expect(onQuickInstall).not.toHaveBeenCalled();
  });

  it('unknown state is disabled', () => {
    render(
      <InstallActionButton
        app={app}
        status={{ isInstalled: true, isManaged: null }}
        actions={NOOP_ACTIONS}
      />,
    );
    const btn = document.querySelector('.btn-install') as HTMLButtonElement;
    expect(btn.getAttribute('data-badge')).toBe('unknown');
    expect(btn.disabled).toBe(true);
  });

  it('click does not bubble to an enclosing clickable card', () => {
    const outer = vi.fn();
    render(
      <div onClick={outer}>
        <InstallActionButton app={app} status={notInstalled} actions={NOOP_ACTIONS} />
      </div>,
    );
    fireEvent.click(screen.getByRole('button'));
    expect(outer).not.toHaveBeenCalled();
  });
});
