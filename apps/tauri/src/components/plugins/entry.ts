import type { Installed, MarketNotice, Offer, Package, Snapshot } from '../../services/api/plugins';

/** Everything the snapshot knows about one ID. Which tab it belongs to comes from `shelves`. */
export interface Entry {
  id: string;
  builtin: boolean;
  offer?: Offer;
  plugin?: Installed;
  notice?: MarketNotice;
  /** The version on this computer, or the one on offer when it is not installed. */
  pkg?: Package;
}

export function entryOf(snapshot: Snapshot, id: string): Entry {
  const offer = snapshot.discovery.find(o => o.package.manifest.id === id);
  const plugin = snapshot.plugins[id];
  return { id, offer, plugin, notice: snapshot.market.notices[id],
    builtin: snapshot.shelves.builtin.includes(id), pkg: plugin?.package ?? offer?.package };
}

export function providesChat(pkg?: Package) {
  return !!pkg?.manifest.provides?.includes('ai.chat');
}
