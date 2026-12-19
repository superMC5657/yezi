import { fileURLToPath } from 'node:url';
import { normalizePath, type Plugin } from 'vite';

// In development the browser resolves relative HTML links against the app root.
export const brandIcon: Plugin = {
  name: 'yezi-brand-icon',
  apply: 'serve',
  transformIndexHtml(html) {
    const icon = fileURLToPath(new URL('../../assets/brand/app-icon-small.svg', import.meta.url));
    return html.replace('../../assets/brand/app-icon-small.svg', `/@fs/${normalizePath(icon)}`);
  },
};

/** Isolate shared vendor code without pulling route-only modules into the entry. */
export function vendorChunk(id: string): string | undefined {
  const path = normalizePath(id);
  if (/\/node_modules\/(?:react|react-dom|scheduler)\//.test(path)) return 'react-vendor';
  if (path.includes('/node_modules/lucide-react/')) return 'lucide-vendor';
}
