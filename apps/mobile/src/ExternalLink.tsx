import { useContext, type ReactNode } from 'react';
import { ExternalLink as Icon } from 'lucide-react';
import { openLink, Platform } from './project';

/** A web address the user can open. It stays readable text where the platform cannot open links. */
export function ExternalLink({ url, children }: { url?: string | null; children: ReactNode }) {
  const platform = useContext(Platform);
  if (!url || !platform?.open_links) return <bdi>{children}</bdi>;
  return <button className="text-link" onClick={() => void openLink(url)}>
    <bdi>{children}</bdi><Icon aria-hidden="true" size={14} strokeWidth={1.5} />
  </button>;
}
