/** 测试系统应用导入确认弹窗的置信度默认勾选与提交载荷构造。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { AppMatchResult, CustomScanDirEntry, ImportAppRequest } from '../types';
import i18n from '../i18n';
import macRequest from '../../../../crates/yezi-core/tests/fixtures/048_macos_import_request.json';
import orcaRequests from '../../../../crates/yezi-core/tests/fixtures/048_orca_import_requests.json';

const hooks = vi.hoisted(() => ({
  unavailable: vi.fn(async () => [] as { app_id: string; app_name: string; install_path: string; installation_id: string }[]),
  forget: vi.fn(async (_id: string, _instance: string) => true),
  scan: vi.fn<() => Promise<AppMatchResult[]>>(),
  importApps: vi.fn<(apps: ImportAppRequest[]) => Promise<number>>(),
  listDirs: vi.fn<() => Promise<CustomScanDirEntry[]>>(),
  saveDirs: vi.fn<(dirs: string[], previous: string[]) => Promise<CustomScanDirEntry[]>>(),
  selectFolder: vi.fn<() => Promise<string | null>>(),
}));

vi.mock('../services/api', () => {
  const tauriApi = new Proxy(
    {},
    {
      get(_t, prop: string) {
        if (prop === 'then') return undefined;
        if (prop === 'listUnavailableLinks') return hooks.unavailable;
        if (prop === 'forgetUnavailableLink') return hooks.forget;
        if (prop === 'scanAndMatchLocalApps') return () => hooks.scan();
        if (prop === 'importMatchedApps') return (apps: ImportAppRequest[]) => hooks.importApps(apps);
        if (prop === 'listCustomScanDirs') return () => hooks.listDirs();
        if (prop === 'saveCustomScanDirs') return hooks.saveDirs;
        if (prop === 'selectFolder') return () => hooks.selectFolder();
        if (prop.startsWith('on')) return async () => () => {};
        return async () => undefined;
      },
    },
  );
  return { tauriApi };
});

import { AppImportModal } from './AppImportModal';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function match(
  id: string,
  name: string,
  localName: string,
  confidence: number,
  tier: AppMatchResult['confidence_tier'],
  reasons: string[],
  extra: Partial<AppMatchResult['scanned']> = {},
): AppMatchResult {
  const [owner, repo] = id.split('/');
  return {
    scanned: {
      display_name: localName,
      display_version: '1.0.1',
      install_location: `C:\\Program Files\\${name}`,
      uninstall_string: `"C:\\Program Files\\${name}\\uninstall.exe"`,
      installed_at: 1_700_000_000,
      ...extra,
    },
    catalog_id: id,
    name,
    owner,
    repo,
    icon: '📦',
    icon_bg: '',
    description: '',
    local_version: '1.0.1',
    catalog_version: '1.2.0',
    confidence,
    confidence_tier: tier,
    resolved_executable_path: `C:\\Program Files\\${name}\\${repo}.exe`,
    match_reasons: reasons,
  };
}

const RESULTS: AppMatchResult[] = [
  match('microsoft/vscode', 'VS Code', 'Microsoft Visual Studio Code (User)', 1, 'high', [
    'exact_name',
    'executable',
    'publisher',
    'version',
  ], { publisher: 'Microsoft Corporation' }),
  match('obsproject/obs-studio', 'OBS Studio', 'OBS Studio', 0.92, 'high', ['exact_name', 'executable']),
  match('desktop/desktop', 'GitHub Desktop', 'GitHub Desktop', 0.62, 'medium', ['exact_name', 'unknown_reason']),
  match('siyuan-note/siyuan', 'SiYuan', '思源笔记', 0.48, 'low', ['executable']),
];

function rowOf(name: string): HTMLElement {
  const row = screen.getByText(name, { selector: 'span' }).closest('.fluent-list-row');
  if (!row) throw new Error(`row for ${name} not found`);
  return row as HTMLElement;
}

function checkboxOf(name: string): HTMLInputElement {
  return rowOf(name).querySelector('input[type="checkbox"]') as HTMLInputElement;
}

async function renderModal(
  results: AppMatchResult[] = RESULTS,
  dirs: CustomScanDirEntry[] = [],
) {
  hooks.scan.mockResolvedValue(results);
  hooks.listDirs.mockResolvedValue(dirs);
  const onImportSuccess = vi.fn();
  const onClose = vi.fn();
  render(<AppImportModal isOpen onClose={onClose} onImportSuccess={onImportSuccess} />);
  if (results.length > 0) {
    await waitFor(() => expect(screen.getByText(results[0].name, { selector: 'span' })).toBeTruthy());
  } else {
    await waitFor(() => expect(hooks.scan).toHaveBeenCalled());
  }
  return { onImportSuccess, onClose };
}

describe('AppImportModal', () => {
  it('allows explicit removal of a missing link even when no imports are available', async () => {
    const link = { app_id: 'acme/tool', app_name: 'Tool', install_path: 'Z:/fixture/bin/tool.exe', installation_id: 'instance-1' };
    hooks.unavailable.mockResolvedValueOnce([link]);
    await renderModal([]);
    await screen.findByText(link.install_path);
    const forget = () => screen.getByRole('button', { name: i18n.t('installed.unmanage') });
    fireEvent.click(forget());
    expect(hooks.forget).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: i18n.t('installed.confirm_unmanage') }));
    await waitFor(() => expect(hooks.forget).toHaveBeenCalledWith(link.app_id, link.installation_id));
    await waitFor(() => expect(hooks.scan).toHaveBeenCalledTimes(2));
    expect(screen.queryByText(link.install_path)).toBeNull();
    expect(hooks.importApps).not.toHaveBeenCalled();
  });

  it('pre-checks only high-confidence matches and lets the user toggle the rest', async () => {
    await renderModal();
    expect(checkboxOf('VS Code').checked).toBe(true);
    expect(checkboxOf('OBS Studio').checked).toBe(true);
    expect(checkboxOf('GitHub Desktop').checked).toBe(false);
    expect(checkboxOf('SiYuan').checked).toBe(false);

    fireEvent.click(rowOf('GitHub Desktop'));
    expect(checkboxOf('GitHub Desktop').checked).toBe(true);
  });

  it('shows the locally detected name only when it differs from the catalog name', async () => {
    await renderModal();
    const vscodeDetected = i18n.t('import_modal.detected_name', {
      name: 'Microsoft Visual Studio Code (User)',
    });
    expect(rowOf('VS Code').textContent).toContain(vscodeDetected);
    expect(rowOf('VS Code').textContent).toContain(
      i18n.t('import_modal.detected_publisher', { publisher: 'Microsoft Corporation' }),
    );
    const obsDetected = i18n.t('import_modal.detected_name', { name: 'OBS Studio' });
    expect(rowOf('OBS Studio').textContent).not.toContain(obsDetected);
  });

  it('keeps the shared file location and source for ordinary programs', async () => {
    const path = 'C:\\mine\\tool.exe';
    const tool = match('acme/tool', 'Tool', 'tool', 1, 'high', ['executable'], {
      source_kind: 'shared_dir',
      install_location: path,
    });
    tool.resolved_executable_path = 'C:\\else\\tool.exe';
    hooks.importApps.mockResolvedValueOnce(2);
    const { onImportSuccess } = await renderModal([tool, RESULTS[1]]);
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await waitFor(() => expect(onImportSuccess).toHaveBeenCalledWith(2));
    const [shared, ordinary] = hooks.importApps.mock.calls[0][0];
    expect(shared).toMatchObject({ install_method: 'shared_dir', install_path: path });
    expect(shared.expectedLinkTarget).toBeUndefined();
    expect(ordinary.install_method).toBeUndefined();
  });

  it('sends the displayed link and its scanned target, keeping a stale selection open for rescanning', async () => {
    const link = 'C:\\Users\\me\\.local\\bin\\codex.exe';
    const target = 'C:\\Users\\me\\.codex\\releases\\0.180.0\\codex.exe';
    hooks.importApps.mockRejectedValueOnce(new Error('程序链接已失效，请重新扫描'));
    const { onImportSuccess, onClose } = await renderModal([
      match('openai/codex', 'Codex', 'codex', 1, 'high', ['executable'], {
        source_kind: 'shared_dir',
        install_location: link,
        link_target: target,
      }),
      RESULTS[1],
    ]);
    expect(rowOf('Codex').textContent).toContain('自行更新');
    expect(rowOf('OBS Studio').textContent).not.toContain('自行更新');
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await screen.findByText(/程序链接已失效/);
    const [linked, ordinary] = hooks.importApps.mock.calls[0][0];
    expect(linked).toMatchObject({ install_path: link, expectedLinkTarget: target });
    expect(ordinary.expectedLinkTarget).toBeUndefined();
    expect(onImportSuccess).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('renders known match reasons, caps them, and warns on low confidence', async () => {
    await renderModal();
    const vscodeReasons = [...rowOf('VS Code').querySelectorAll('[data-reason]')].map(
      (el) => el.getAttribute('data-reason'),
    );
    expect(vscodeReasons).toEqual(['exact_name', 'executable', 'publisher']);
    expect(rowOf('VS Code').textContent).toContain(i18n.t('import_modal.reasons.executable'));

    const desktopReasons = [...rowOf('GitHub Desktop').querySelectorAll('[data-reason]')].map(
      (el) => el.getAttribute('data-reason'),
    );
    expect(desktopReasons).toEqual(['exact_name']);

    const hint = i18n.t('import_modal.low_confidence_hint');
    expect(rowOf('SiYuan').textContent).toContain(hint);
    expect(rowOf('SiYuan').querySelector('[data-tier="low"]')).toBeTruthy();
    expect(rowOf('GitHub Desktop').querySelector('[data-tier="medium"]')).toBeTruthy();
    expect(rowOf('GitHub Desktop').textContent).not.toContain(hint);
  });

  it('imports the selected matches as ImportAppRequest payloads', async () => {
    hooks.importApps.mockResolvedValue(3);
    const { onImportSuccess } = await renderModal();
    fireEvent.click(rowOf('SiYuan'));
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));

    await waitFor(() => expect(hooks.importApps).toHaveBeenCalledTimes(1));
    const payload = hooks.importApps.mock.calls[0][0];
    expect(payload.map((p) => p.app_id)).toEqual([
      'microsoft/vscode',
      'obsproject/obs-studio',
      'siyuan-note/siyuan',
    ]);
    expect(payload[2]).toEqual({
      app_id: 'siyuan-note/siyuan',
      app_name: 'SiYuan',
      version: '1.0.1',
      install_path: 'C:\\Program Files\\SiYuan\\siyuan.exe',
      uninstall_command: '"C:\\Program Files\\SiYuan\\uninstall.exe"',
      installed_at: 1_700_000_000,
    });
    await waitFor(() => expect(onImportSuccess).toHaveBeenCalledWith(3));
  });

  it('adds and removes custom scan directories, displays missing markers & errors, and re-scans', async () => {
    hooks.selectFolder.mockResolvedValueOnce('D:\\PortableApps');
    hooks.saveDirs
      .mockResolvedValueOnce([
        { path: 'D:\\MissingDir', exists: false },
        { path: 'D:\\PortableApps', exists: true },
      ])
      .mockResolvedValueOnce([{ path: 'D:\\PortableApps', exists: true }]);

    await renderModal(RESULTS, [{ path: 'D:\\MissingDir', exists: false }]);
    fireEvent.click(screen.getByText(i18n.t('custom_scan_dirs.add')));

    await waitFor(() => expect(hooks.saveDirs).toHaveBeenCalledWith(['D:\\MissingDir', 'D:\\PortableApps'], ['D:\\MissingDir']));
    await waitFor(() => expect(hooks.scan).toHaveBeenCalledTimes(2));
    expect(screen.getByText('D:\\MissingDir')).toBeTruthy();
    expect(screen.getByText(new RegExp(i18n.t('custom_scan_dirs.missing')))).toBeTruthy();

    fireEvent.click(
      screen.getByLabelText(`${i18n.t('custom_scan_dirs.remove')} D:\\MissingDir`),
    );
    await waitFor(() => expect(hooks.saveDirs).toHaveBeenCalledWith(['D:\\PortableApps'], ['D:\\MissingDir', 'D:\\PortableApps']));
    await waitFor(() => expect(hooks.scan).toHaveBeenCalledTimes(3));

    // 校验错误展示而不清空扫描结果
    hooks.selectFolder.mockResolvedValueOnce('C:\\');
    hooks.saveDirs.mockRejectedValueOnce(new Error('不允许添加磁盘或文件系统根目录: C:\\'));
    fireEvent.click(screen.getByText(i18n.t('custom_scan_dirs.add')));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('不允许添加磁盘或文件系统根目录'));
  });

  it('switches inline between primary and alternative sources and submits chosen install_method', async () => {
    const dualMatch: AppMatchResult = {
      ...match('anomalyco/opencode', 'OpenCode', 'OpenCode', 0.96, 'high', ['exact_name', 'executable'], {
        source_kind: 'registry',
      }),
      alternative_sources: [
        {
          scanned: {
            display_name: 'opencode-ai',
            display_version: '1.2.3',
            install_location: 'D:\\nodejs\\node_modules\\opencode-ai',
            display_icon: 'D:\\nodejs\\opencode.cmd',
            source_kind: 'npm',
            package_name: 'opencode-ai',
            cli_command: 'opencode',
            repository_url: 'anomalyco/opencode',
          },
          local_version: '1.2.3',
          confidence: 0.78,
          confidence_tier: 'high',
          resolved_executable_path: 'D:\\nodejs\\opencode.cmd',
          match_reasons: ['repository_coord'],
        },
      ],
    };

    hooks.importApps.mockResolvedValue(1);
    await renderModal([dualMatch]);

    const switcher = screen.getByLabelText(
      `OpenCode ${i18n.t('import_modal.source_switch_label')}`,
    ) as HTMLSelectElement;
    fireEvent.change(switcher, { target: { value: '1' } });
    expect(rowOf('OpenCode').textContent).toContain('opencode-ai');
    expect(rowOf('OpenCode').textContent).toContain('v1.2.3');

    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await waitFor(() => expect(hooks.importApps).toHaveBeenCalledTimes(1));
    expect(hooks.importApps.mock.calls[0][0][0]).toMatchObject({
      app_id: 'anomalyco/opencode',
      version: '1.2.3',
      install_path: 'D:\\nodejs\\node_modules\\opencode-ai',
      install_method: 'npm',
      package_name: 'opencode-ai',
    });
  });

  it('sends the verified Mac bundle main entry through the existing import bridge', async () => {
    const candidate = match(macRequest.app_id, macRequest.app_name, macRequest.app_name, 0.99, 'high', ['bundle_id'], {
      source_kind: 'macos_app', display_version: macRequest.version,
      install_location: '/Applications/My Palette.app', display_icon: macRequest.install_path,
      installed_at: macRequest.installed_at, uninstall_string: undefined,
    });
    candidate.local_version = macRequest.version;
    candidate.resolved_executable_path = macRequest.install_path;
    hooks.importApps.mockResolvedValue(1);
    await renderModal([candidate]);
    expect(checkboxOf(macRequest.app_name).checked).toBe(true);
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await waitFor(() => expect(hooks.importApps).toHaveBeenCalledTimes(1));
    expect(JSON.parse(JSON.stringify(hooks.importApps.mock.calls[0][0]))).toEqual([macRequest]);
  });

  it.each([0, 1])('sends the selected Orca IDE package and exact program through the import bridge (%s)', async (index) => {
    const [gui, cli, reader] = orcaRequests;
    const detected = (row: typeof gui) => {
      const item = match(row.app_id, row.app_name, row.app_name, 0.95, 'high', ['executable'], {
        source_kind: 'desktop', package_name: row.package_name,
        installed_at: row.installed_at, uninstall_string: 'unverified scanner command',
      });
      return { ...item, resolved_executable_path: row.install_path, local_version: row.version };
    };
    const candidate = { ...detected(gui), alternative_sources: [detected(cli)] };
    hooks.importApps.mockResolvedValue(1);
    await renderModal([candidate]);
    const rowCheckbox = checkboxOf(gui.app_name);
    expect(rowCheckbox.disabled).toBe(true);
    const switcher = screen.getByLabelText(gui.app_name + ' ' + i18n.t('import_modal.source_switch_label'));
    const programs = screen.getAllByRole('option').flatMap((opt) => opt.textContent?.split(' · ') ?? []);
    expect(programs).toContain(gui.install_path);
    expect(programs).toContain(cli.install_path);
    expect(programs).not.toContain(reader.install_path);
    fireEvent.change(switcher, { target: { value: String(index) } });
    fireEvent.click(rowCheckbox);
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await waitFor(() => expect(hooks.importApps).toHaveBeenCalledTimes(1));
    expect(JSON.parse(JSON.stringify(hooks.importApps.mock.calls[0][0]))).toEqual([orcaRequests[index]]);
    const request = hooks.importApps.mock.calls[0][0][0];
    expect(request.uninstall_command).toBeUndefined();
    expect(request.install_method).toBeUndefined();
  });

  it('requires a named Debian program from the existing source switcher before importing', async () => {
    const primary = match('acme/editor', 'Editor', 'Editor', 0.91, 'high', ['executable'], {
      source_kind: 'desktop', package_name: 'editor:amd64', uninstall_string: undefined,
    });
    const candidate = {
      ...primary, deb_entry_choice: 'default-entry', resolved_executable_path: '/usr/bin/editor',
      alternative_sources: [{
        scanned: { ...primary.scanned, display_name: 'Editor GUI' }, local_version: '1.0.1',
        confidence: 0.91, confidence_tier: 'high' as const, deb_entry_choice: 'review-entry', resolved_executable_path: '/usr/bin/editor',
        match_reasons: ['executable'],
      }],
    };
    hooks.importApps.mockResolvedValue(1);
    await renderModal([candidate]);
    const rowCheckbox = checkboxOf('Editor');
    expect(rowCheckbox.checked).toBe(false);
    expect(rowCheckbox.disabled).toBe(true);
    fireEvent.click(screen.getByText(i18n.t('import_modal.select_all')));
    expect(rowCheckbox.checked).toBe(false);
    const switcher = screen.getByLabelText('Editor ' + i18n.t('import_modal.source_switch_label')) as HTMLSelectElement;
    expect(switcher.value).toBe('');
    expect(screen.getByRole('option', { name: /editor:amd64 · Editor · \/usr\/bin\/editor/ })).toBeTruthy();
    expect(screen.getByRole('option', { name: /editor:amd64 · Editor GUI · \/usr\/bin\/editor/ })).toBeTruthy();
    fireEvent.change(switcher, { target: { value: '1' } });
    expect(rowCheckbox.disabled).toBe(false);
    fireEvent.click(rowCheckbox);
    fireEvent.click(screen.getByText(i18n.t('import_modal.import_btn')));
    await waitFor(() => expect(hooks.importApps).toHaveBeenCalledExactlyOnceWith([
      expect.objectContaining({ app_id: 'acme/editor', install_path: '/usr/bin/editor', package_name: 'editor:amd64', deb_entry_choice: 'review-entry' }),
    ]));
    expect(hooks.importApps.mock.calls[0][0][0].install_method).toBeUndefined();
    expect(hooks.importApps.mock.calls[0][0][0].uninstall_command).toBeUndefined();
  });
});
