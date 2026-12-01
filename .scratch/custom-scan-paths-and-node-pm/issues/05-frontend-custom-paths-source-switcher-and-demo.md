# Issue 05: Frontend Custom Scan Paths Dual-Entry UI, Multi-Source Switcher, PM Badges, Backup & Demo Alignment

Status: ready-for-agent
Blocked by: 01, 03, 04

## Summary

Expose custom scan paths management in both `AppImportModal` (with immediate re-scan) and `SettingsView → Storage`, render source badges and inline multi-source switching for dual-installed apps (e.g. Desktop vs `npm`), display `npm`/`pnpm`/`yarn`/`bun` labels in **My Apps**, include `custom_scan_dirs` in data backup export/import, and align i18n, Demo mocks, and Vitest tests while adhering strictly to `CONTEXT.md` D4, `docs/count-display.md`, and `AGENTS.md` camelCase IPC rules.

## Scope

- Allowed to modify:
  - `src/types/index.ts`
  - `src/services/api.ts`
  - `src/services/api/catalog.ts`
  - `src/services/api/settings.ts`
  - `src/components/AppImportModal.tsx`
  - `src/components/AppImportModal.test.tsx`
  - `src/views/SettingsView.tsx`
  - `src/views/SettingsView/sections/StorageSection.tsx`
  - `src/views/SettingsView.test.tsx`
  - `src/components/DataBackupRow.tsx`
  - `src/components/DataBackupRow.backup.test.ts`
  - `src/views/manage/manageModel.ts`
  - `src/locales/zh-CN.json`
  - `src/locales/en-US.json`
  - `src/demo/demoState.ts`
  - `src/demo/tauri-mock.ts`
  - `src/demo/handlers/catalog.ts`
  - `src/demo/handlers/settings.ts`
  - `src/demo/handlers/statefulHandlers.test.ts`
  - `src/services/api/ipcArgsNaming.test.ts`
  - `src/services/api/cmdAlignment.test.ts`
- Do not modify:
  - `src-tauri/*` (backend files)
  - `src/components/CountBadge.tsx`

## Implementation Details

### 1. Types & IPC Wrappers (`src/types/index.ts`, `src/services/api*.ts`)

- Extend `ScanSourceKind`:
  `'registry' | 'scoop' | 'shortcut' | 'desktop' | 'appimage' | 'macos_app' | 'portable_dir' | 'custom_dir' | 'npm' | 'pnpm' | 'yarn' | 'bun'`
- Extend `MATCH_REASONS` with `'repository_coord'` and `'portable_dir_id'`.
- Extend `ScannedRawApp` with optional `repository_url?: string`, `package_name?: string`, `cli_command?: string`.
- Add `MatchedSourceCandidate` and `AppMatchResult.alternative_sources?: MatchedSourceCandidate[]`.
- Extend `ImportAppRequest` with optional `install_method?: string`, `package_name?: string`.
- Add `CustomScanDirEntry { path: string; exists: boolean }`, and add `custom_scan_dirs?: string` to `AppSettings` and `UserDataBackupSettings`.
- In `src/services/api.ts`: add `listCustomScanDirs: 'list_custom_scan_dirs'` and `saveCustomScanDirs: 'save_custom_scan_dirs'` to `CMD` and re-export functions on `tauriApi`.
- In `src/services/api/settings.ts` (or `catalog.ts`):
  - `listCustomScanDirs(): Promise<CustomScanDirEntry[]>`
  - `saveCustomScanDirs(dirs: string[]): Promise<CustomScanDirEntry[]>` (strictly `{ dirs }` camelCase args)
  - Keep views calling `tauriApi.*` only (`noDirectInvoke.test.ts`).

### 2. `AppImportModal.tsx`: Custom Paths Panel & Multi-Source Switcher

- Add a compact collapsible/inline "Scan Sources & Custom Paths" (`扫描范围与自定义路径`) bar at the top of `AppImportModal`:
  - Show concise built-in coverage summary (System installs · Portable dir · Node globals `npm/pnpm/yarn/bun`).
  - List configured `custom_scan_dirs` entries; entries with `exists === false` show a monochrome warning indicator (`路径不存在` / `Path not found`).
  - **Add path** button calls `tauriApi.selectFolder(...)`, appends and calls `tauriApi.saveCustomScanDirs(next)`, shows inline validation errors cleanly (e.g. drive root / system folder rejected), and immediately triggers a re-scan (`scanAndMatchLocalApps()`).
  - **Remove path** button calls `saveCustomScanDirs` and immediately triggers re-scan.
- Maintain `selectedSourceById: Record<string, number>` (default `0` = primary candidate):
  - When `item.alternative_sources?.length`, render a compact `<select>` or monochrome toggle chip allowing the user to switch between e.g. `桌面应用 (Registry)` and `npm (@openai/codex)` / `pnpm` etc.;
  - Switching updates displayed `local_version`, `resolved_executable_path` / `install_location`, confidence badge, and match reasons for that row;
  - `handleImport` resolves the active candidate (`primary` or selected `alternative_sources[idx - 1]`) and maps `install_method` (`portable_dir` → `'portable_zip'`, `npm`/`pnpm`/`yarn`/`bun` → same, otherwise `'system_import'`) and `package_name`.
- Strictly obey `docs/count-display.md`: zero `({{count}})` parenthesized counters anywhere in copy or DOM.

### 3. Settings Storage Section, Backup & `manageModel.ts`

- **`StorageSection.tsx` & `SettingsView.tsx`**:
  - Add a "自定义扫描路径 / Custom Scan Paths" subsection listing configured paths (read/save via `listCustomScanDirs` / `saveCustomScanDirs` or synced with `settings.custom_scan_dirs`), with "添加目录" (`selectFolder`), remove button, missing-directory badge, and inline validation feedback.
- **`DataBackupRow.tsx`**:
  - Include `custom_scan_dirs` in `buildBackupSettings` so export/import round-trips custom scan paths.
- **`manageModel.ts`**:
  - Add `npm: 'npm'`, `pnpm: 'pnpm'`, `yarn: 'Yarn'`, `bun: 'Bun'` to `INSTALL_METHOD_LABELS`.

### 4. i18n, Demo Mode & Tests

- **`src/locales/zh-CN.json` & `en-US.json`**: Add keys for source kind labels (`portable_dir`, `custom_dir`, `npm`, `pnpm`, `yarn`, `bun`), new match reasons (`repository_coord`, `portable_dir_id`), custom scan paths management, missing-path warning, and source switcher label.
- **`src/demo/`**:
  - Register `list_custom_scan_dirs` and `save_custom_scan_dirs` in `demoState.ts`, `tauri-mock.ts`, and `handlers/settings.ts` (camel-only `argStr`/args);
  - Update `handleScanAndMatchLocalApps` in `handlers/catalog.ts` to include a realistic dual-source example (e.g. `anomalyco/opencode` with `npm` `opencode-ai` alternative or `openai/codex` via `npm`) and respect `install_method` in `handleImportMatchedApps`.
- **Tests**:
  - Expand `AppImportModal.test.tsx` to cover: custom path add/remove triggering re-scan, missing path indicator, validation error surfacing, and switching between primary vs alternative source changing the submitted `ImportAppRequest`.
  - Update `SettingsView.test.tsx`, `DataBackupRow.backup.test.ts`, `statefulHandlers.test.ts`, `ipcArgsNaming.test.ts`, and `cmdAlignment.test.ts`.

## Acceptance Criteria

- [ ] `AppImportModal.test.tsx` passes tests for adding/removing custom paths + immediate re-scan, validation errors, missing-dir markers, and inline multi-source switching producing the chosen `install_method` & `package_name` in `importMatchedApps`.
- [ ] `SettingsView.test.tsx` and `DataBackupRow.backup.test.ts` verify custom scan directory UI management and backup round-trip.
- [ ] `countDisplay.test.ts`, `noDirectInvoke.test.ts`, `ipcArgsNaming.test.ts`, and `cmdAlignment.test.ts` all pass with zero violations.
- [ ] `npx tsc --noEmit`, `npx vitest run`, and `npx vite build --config vite.demo.config.ts` pass cleanly.
