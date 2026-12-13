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
