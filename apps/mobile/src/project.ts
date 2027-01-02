import { createContext } from 'react';
import { notifyToast } from '../../tauri/src/useToasts';
import type { PreparedReadme } from '../../tauri/src/services/api/catalog';
import { CMD, tauriInvoke, type Capabilities, type CatalogRow } from './commands';
import type { FetchError } from './discover';
import { t } from './i18n';

export type Reason = { kind: 'owner'; owner: string } | { kind: 'keywords'; tokens: string[] }
  | { kind: 'category'; category: string };
export type SimilarApp = CatalogRow & { reasons: Reason[] };

export interface IconChoice {
  app_id: string;
  image: string | null;
  source: string;
  level: number;
  total: number;
  can_cycle: boolean;
}

/** `cached` never uses the network, `normal` may look for a first source, `next` moves on to another one. */
export type IconRead = 'cached' | 'normal' | 'next';

export interface ReadmePage {
  app_id: string;
  owner: string;
  repo: string;
  host: string;
  /** `read_at` is missing in copies stored by earlier versions. */
  variants: { lang: string; path: string; markdown: string; read_at?: number }[];
  /** Languages that were not read this time and show the copy on this device. */
  kept: string[];
  failure: FetchError | null;
  /** Not asked online yet, so an empty page does not mean there is no README. */
  unchecked: boolean;
  /** The README of this host is never read. */
  unsupported: boolean;
}

export const project = {
  similar: (appId: string) => tauriInvoke<{ target_id: string; items: SimilarApp[] }>(CMD.similar, 10_000, { appId }),
  recent: (change?: { open: string } | 'clear') =>
    tauriInvoke<CatalogRow[]>(CMD.recentViews, 10_000, change && { change }),
  confirmedIcons: (appIds: string[]) => tauriInvoke<(string | null)[]>(CMD.confirmedIcons, 10_000, { appIds }),
  iconSource: (appId: string, mode: IconRead) =>
    tauriInvoke<IconChoice>(CMD.iconSource, mode === 'cached' ? 10_000 : 22_000, { appId, mode }),
  readme: (appId: string, mode: 'cached' | 'normal' | 'refresh') =>
    tauriInvoke<ReadmePage>(CMD.readme, mode === 'cached' ? 10_000 : 34_000, { appId, mode }),
  prepareReadme: (markdown: string, owner: string, repo: string, forgeHost: string, dark: boolean) =>
    tauriInvoke<PreparedReadme>(CMD.prepareReadme, 10_000, { markdown, owner, repo, forgeHost, dark }),
  readmeImage: (appId: string, url: string) => tauriInvoke<string | null>(CMD.readmeImage, 34_000, { appId, url }),
  handOff: (item: { link: string } | { text: string } | { image: string }) =>
    tauriInvoke<boolean>(CMD.handOff, 8_000, { item }),
};

/** What this build and platform can do. Missing until the first snapshot arrives. */
export const Platform = createContext<Capabilities | undefined>(undefined);

/** Opens a web page outside the app. A refused link keeps its address on screen. */
export async function openLink(url: string) {
  const opened = await project.handOff({ link: url }).catch(() => false);
  if (!opened) notifyToast(t('无法在浏览器中打开：', 'Can\'t open in a browser: ') + url, 'warning');
}

/** For `useCopy`, which treats an exception as a failed copy. */
export async function copyOut(item: { text: string } | { image: string }) {
  if (!await project.handOff(item)) throw Error('clipboard');
}
