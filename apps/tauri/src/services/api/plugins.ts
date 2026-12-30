import { listen } from '@tauri-apps/api/event';
import { CMD } from '../api';
import { tauriInvoke } from './client';

export type Access = 'once' | 'session' | 'always';
export type Kind = 'readme' | 'changelog';
export type Source = 'development' | 'local' | 'bundled' | 'market';
export interface Reference {
  appId: string; kind: Kind; language: string; digest: string; releaseId?: string; tag?: string;
}
export interface Named { title: string; title_en?: string | null; id: string }
export type Choice = string | { value: string; label: string };
export type Field = 'license' | 'latestVersion' | 'platforms';
export type CommandInput = { kind: 'content.readme' | 'content.changelog' }
  | { kind: 'catalog.selection'; min: number; max: number; fields: Field[] };
export interface Package {
  capabilities?: string[];
  source: Source;
  digest: string;
  manifest: {
    api: 1 | 2; provides?: string[]; requires: string[];
    id: string; version: string; name: string; name_en?: string | null;
    publisher: string; purpose: string; purpose_en?: string; forwarding: boolean; paid: boolean;
    permissions: { endpoint?: string; models_path?: string; content: Kind[]; network: string[]; services?: { kind: string; service: string; host: string }[] };
    commands: (Named & { location: string; input?: CommandInput; result?: Output['type'] })[];
    settings: (Named & { kind: 'text' | 'enum' | 'dynamic' | 'boolean'; required?: boolean; options: string[]; option_labels?: Record<string, { title: string; title_en?: string }>; default: string })[];
  };
}
/** Host palette index, 0 to 7. */
export type Tone = number;
export interface Installed {
  tone?: Tone;
  provider_missing?: boolean;
  has_api_key?: boolean;
  provider_choice?: Package['manifest']['settings'][number];
  needs_configuration?: string[];
  package: Package; previous?: Package | null; generation: string; settings: Record<string, string>;
  enabled: boolean; purge_pending?: boolean; paused?: string; grants: { account: string; command: string; kind: Kind; duration: Access }[];
}
export interface Offer {
  package: Package;
  action: 'install' | 'update' | 'installed' | 'conflict';
  icon: 'languages' | 'list' | 'package' | 'plug' | 'bird';
  tone: Tone;
  summary: string;
  summary_en?: string | null;
}
export interface Publication {
  official: boolean; notes: string; app: string; target: string; bytes: number;
}
export interface MarketNotice {
  app?: string | null; target?: string | null;
  name: string; name_en?: string | null; publisher: string; version: string; api: number; requires: string[]; reason: string;
}
export interface MarketInfo {
  reviews: string[];
  state: 'unconfigured' | 'idle' | 'verified' | 'cached' | 'offline' | 'expired' | 'history';
  refreshing: boolean; error?: string | null; verified_at?: number | null; expires_at?: number | null; sequence?: number | null;
  publications: Record<string, Publication>;
  notices: Record<string, MarketNotice>;
  installed: Record<string, { reason: string; blocked: boolean }>;
  rollback: Record<string, string>;
  downloads: Record<string, { request: string; received: number; total: number }>;
}
/** Plugin IDs per tab, decided by the core. An installed third-party plugin can be in both `discover` and `installed`. */
export interface Shelves { builtin: string[]; discover: string[]; installed: string[] }
export interface Snapshot {
  shelves: Shelves;
  updates: string[];
  /** IDs published by YeZi. */
  official: string[];
  /** The AI provider to set up when a plugin has none it can use. */
  connect?: string | null;
  market: MarketInfo;
  sample_files?: Named[];
  storage_error: boolean;
  revision: number;
  development: boolean;
  bundle_error: boolean;
  discovery: Offer[];
  plugins: Record<string, Installed>;
  runtime: {
    state: 'missing' | 'ready' | 'unsupported' | 'preparing' | 'failed'; version: string; target: string;
    disk: number; bytes: number; downloaded: number; error?: string | null;
  };
  diagnostics: { id: string; version: string; phase: string; elapsed_ms: number; error?: string | null }[];
}
export interface Setup { id: string; generation: string; revision: number }
export type Change = 'source' | 'api' | 'commands' | 'chat' | 'content' | 'selection_range' | 'selection_fields'
  | 'network' | 'forwarding' | 'paid' | 'purpose' | 'settings';
export interface Preview { changes?: Change[]; settings: Record<string, string>; package: Package; current?: Installed | null; token: string; id: string }
export interface CatalogEntry { id: string; name: string }
export interface CatalogPage { current: CatalogEntry; items: CatalogEntry[]; has_more: boolean }
export interface CatalogDetail extends CatalogEntry {
  description: string; description_en?: string | null; release_repo: string;
  license: string | null; latest_version: string | null; platforms: string[] | null;
}
export type CatalogOutput = Output & { receipt: string; valid_ms: number };
export interface SelectionRow { reference: string; name: string; values: Record<string, string | string[] | null> }
/** Where one run sends the text: declared hosts, the provider's model and its cost notices. */
export interface Delivery { hosts: string[]; model?: string | null; forwarding: boolean; paid: boolean }
export interface Prompt { delivery: Delivery; chat_provider?: Installed | null; selection?: SelectionRow[]; plugin: Installed; repo: string; command: string; account: string; permit: string; granted: boolean }
export interface Table {
  type: 'table';
  columns: { key: string; title: string }[];
  rows: { ref: string; name: string; cells: Record<string, string | null> }[];
}
export type Output = { type: 'text' | 'markdown'; content: string } | Table;
export type Action =
  | { action: 'snapshot' | 'clean' | 'refresh_market' }
  | { action: 'discover'; query: string }
  | { action: 'download'; id: string; digest: string; request: string }
  | { action: 'bundled'; name: string }
  | { action: 'install'; token: string; enable: boolean }
  | { action: 'enable'; id: string; enabled: boolean }
  | { action: 'rollback' | 'revoke'; id: string }
  | { action: 'remove'; id: string; purge: boolean }
  | { action: 'probe_models'; id: string; generation: string; request: string; endpoint: string; apiKey?: string }
  | { action: 'configure_endpoint'; id: string; generation: string; settings: Record<string, string>; apiKey?: string }
  | { action: 'configure'; id: string; settings: Record<string, string> }
  | { action: 'options'; id: string; key: string; request: string; locale: string }
  | { action: 'authorize'; id: string; command: string; reference: Reference; request: string; locale: string }
  | { action: 'catalog_context'; current: string }
  | { action: 'catalog'; current: string; query: string; page: number }
  | { action: 'select'; id: string; command: string; current: string; items: string[]; request: string; locale: string }
  | { action: 'inspect'; request: string; receipt: string; reference?: string }
  | { action: 'run'; permit: string; access: Access }
  | { action: 'cancel' | 'repair'; request: string };

export function pluginAction<T = null>(payload: Action) {
  return tauriInvoke<T>(CMD.pluginAction, { payload });
}
export function choosePlugin(development: boolean, example?: string) {
  if (example && import.meta.env.VITE_DEMO) return tauriInvoke<Preview | null>(CMD.pluginPreview, { development, example });
  return tauriInvoke<Preview | null>(CMD.pluginPreview, { development });
}
export function observePlugins(callback: () => void) {
  return listen<number>('yezi://plugins-changed', callback);
}
export async function pluginReference(source: Omit<Reference, 'digest'>, text: string): Promise<Reference> {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  const digest = Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
  const { appId, kind, language, releaseId, tag } = source;
  const reference = { appId, kind, language, digest, ...(kind === 'changelog' ? { releaseId, tag } : {}) };
  await tauriInvoke(CMD.pluginReference, { reference });
  return reference;
}
