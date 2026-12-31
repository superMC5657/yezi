import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { layoutPlugin } from '../tauri/vite.layout';

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],
  css: { postcss: { plugins: [layoutPlugin] } },
  server: {
    host: host || '127.0.0.1',
    port: 1421,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  build: { target: 'es2020' },
});
