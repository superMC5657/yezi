import { useEffect, useState } from 'react';
import { CountBadge } from '../../tauri/src/components/CountBadge';
import { AppList, type OpenApp } from './components';
import { categoryName } from './DiscoverDialogs';
import { project, type Reason, type SimilarApp } from './project';
import { fill, shared } from './i18n';

/** One reason per project, the most telling one first. */
function why(reasons: Reason[]) {
  const owner = reasons.some(reason => reason.kind === 'owner');
  if (owner) return shared('similar', 'reason_owner');
  for (const reason of reasons) {
    if (reason.kind === 'keywords' && reason.tokens.length)
      return fill(shared('similar', 'reason_keywords'), { tokens: reason.tokens.slice(0, 2).join(' / ') });
  }
  for (const reason of reasons) {
    if (reason.kind === 'category' && reason.category)
      return fill(shared('similar', 'reason_category'), { category: categoryName(reason.category) });
  }
}

/** Related projects found on this device. Without evidence the section is absent. */
export function Similar({ id, revision, open, online }: { id: string; revision?: string; open: OpenApp; online: boolean }) {
  const [items, setItems] = useState<SimilarApp[]>([]);
  useEffect(() => {
    if (revision === undefined) return;
    let current = true;
    project.similar(id).then(found => {
      if (current) setItems(found.target_id === id ? found.items : []);
    }, () => {});
    return () => { current = false; };
  }, [id, revision]);
  if (!items.length) return null;
  const title = shared('similar', 'title');
  return <section>
    <h3>{title}<CountBadge value={items.length} /></h3>
    <AppList label={title} apps={items} open={open} online={online} note={app => why((app as SimilarApp).reasons)} />
  </section>;
}
