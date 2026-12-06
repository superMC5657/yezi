# Issue 06: Frontend `mode` IPC Wiring, `install_scope` Typing, Feedback & Demo Parity

Status: ready-for-agent
Blocked by: 05

## Summary

Align the frontend IPC layer, My Apps install/update hooks, TypeScript types, i18n strings, and live Demo mock with the unified installer & in-place update engine:

1. **IPC & Type Alignment (`src/services/api/installer.ts`, `src/types/index.ts`)**:
   - Extend `tauriApi.installApp(appId, assetName?, customInstallDir?, allowUnverified?, mode?)` to pass camelCase `mode: mode ?? null` (`'install' | 'update'`).
   - Add optional `install_scope?: InstallScope` (`'yezi_portable' | 'external_inplace' | 'system_installer' | 'macos_app' | 'node_pm' | ''`) to `InstalledApp` in `src/types/index.ts`.
2. **Explicit Mode Propagation (`src/app/hooks/useInstallState.ts`, `src/app/hooks/useUpdatesState.ts`)**:
   - `executeInstallOrUpdate` forwards `opts.mode` (`'install'` vs `'update'`) to `tauriApi.installApp`.
   - `useUpdatesState.ts` fallback `installApp` calls pass `'update'` mode so single and batch updates always signal update intent cleanly.
3. **Demo Mode Parity (`src/demo/handlers/installer.ts`)**:
   - Accept optional `mode` arg (camelCase-only per `AGENTS.md`).
   - When `mode === 'update'` and the app already exists in `demoStore().installed`, preserve existing `install_path`, `install_method`, and `install_scope` instead of resetting them to default demo paths.
4. **Guardrail & Unit Test Updates**:
   - Update `src/services/api/ipcArgsNaming.test.ts`, `src/app/hooks/useInstallState.test.tsx`, `src/app/hooks/useMyAppsState.test.tsx`, `src/app/hooks/useUpdatesState.test.tsx`, and `src/demo/handlers/demoStore.test.ts` to cover `mode` propagation and in-place path preservation.

## Scope

- Allowed to modify:
  - `src/types/index.ts`
  - `src/services/api/installer.ts`
  - `src/services/api/ipcArgsNaming.test.ts`
  - `src/app/hooks/useInstallState.ts`
  - `src/app/hooks/useInstallState.test.tsx`
  - `src/app/hooks/useMyAppsState.test.tsx`
  - `src/app/hooks/useUpdatesState.ts`
  - `src/app/hooks/useUpdatesState.test.tsx`
  - `src/demo/handlers/installer.ts`
  - `src/demo/handlers/demoStore.test.ts`
  - `src/locales/zh-CN.json` / `src/locales/en-US.json` (only if any new label/tooltip keys are added; keep D4 monochrome & `docs/count-display.md` compliant)
- Do not modify:
  - `src-tauri/*` (belongs to Issues 01–05 & 07)
  - `CONTEXT.md` / `docs/adr/*` (belongs to Issue 07)

## Implementation Details

### 1. Types & IPC (`src/types/index.ts`, `src/services/api/installer.ts`)

- In `src/types/index.ts`:
  ```ts
  export type InstallMode = 'install' | 'update';
  export type InstallScope =
    | 'yezi_portable'
    | 'external_inplace'
    | 'system_installer'
    | 'macos_app'
    | 'node_pm'
    | '';
  ```
  Add `install_scope?: InstallScope;` to `InstalledApp`.
- In `src/services/api/installer.ts`:
  ```ts
  export async function installApp(
    appId: string,
    assetName?: string,
    customInstallDir?: string,
    allowUnverified?: boolean,
    mode?: InstallMode,
  ): Promise<InstalledApp> {
    return tauriInvoke<InstalledApp>(CMD.installApp, {
      appId,
      assetName: assetName || null,
      customInstallDir: customInstallDir || null,
      allowUnverified: allowUnverified ?? null,
      mode: mode ?? null,
    });
  }
  ```
  - Strictly obey `AGENTS.md`: all request keys in `tauriInvoke` are camelCase (`/^[a-z][a-zA-Z0-9]*$/`), and views never import `api/client`.

### 2. Hook Mode Propagation (`useInstallState.ts`, `useUpdatesState.ts`)

- In `src/app/hooks/useInstallState.ts`:
  - Inside `executeInstallOrUpdate`, pass `opts.mode` as the 5th argument to `tauriApi.installApp(id, opts.assetName, opts.customInstallDir, opts.allowUnverified, opts.mode)`.
  - Ensure retry after `unverified-asset-required` confirmation preserves `mode` (`'update'` vs `'install'`).
- In `src/app/hooks/useUpdatesState.ts`:
  - In the standalone fallback paths (`handleApplyUpdate` and `handleBatchUpdateAll` when `installExecutorRef.current` is not injected), call `tauriApi.installApp(id, undefined, undefined, undefined, 'update')`.

### 3. Demo Handler In-Place Update Parity (`src/demo/handlers/installer.ts`)

- In `handleInstallApp(a: InvokeArgs)`:
  - Read `const mode = argStr(a, 'mode');` (camelCase only, no snake fallback).
  - Check existing entry in `demoStore().installed`.
  - When `existing` is present and `mode === 'update'` (or `mode === ''` with no explicit `assetName` / `customInstallDir`):
    - Keep `install_path: existing.install_path`, `install_method: existing.install_method`, `install_scope: existing.install_scope`, and `uninstall_command: existing.uninstall_command`, updating `version`, `installed_at`, and `asset_name`.

## Acceptance Criteria

- [ ] `useInstallState.test.tsx` and `useMyAppsState.test.tsx` verify `handleInstallApp` passes `'install'` and `handleUpdateApp` / `handleBatchUpdateApp` pass `'update'` (including across unverified-asset retry).
- [ ] `src/demo/handlers/demoStore.test.ts` verifies updating an existing demo app preserves its custom `install_path` and `install_method`.
- [ ] All frontend guardrail and unit tests pass:
  - `npx vitest run src/services/api/ipcArgsNaming.test.ts src/services/api/cmdAlignment.test.ts src/views/noDirectInvoke.test.ts src/components/countDisplay.test.ts`
  - Full `npx vitest run` and `npm run build` pass cleanly.
