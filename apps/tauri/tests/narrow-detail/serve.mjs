// Vite's production entry is unchanged; this server is only for the local layout check.
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
const root = fileURLToPath(new URL('../../', import.meta.url));
const server = await createServer({ root, configFile: false, server: { host: '127.0.0.1', port: 0, hmr: false } });
await server.listen();
const { port } = server.httpServer.address();
console.log('FIXTURE_URL=http://127.0.0.1:' + port + '/tests/narrow-detail/');
