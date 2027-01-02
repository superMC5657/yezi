import { tauriApi } from '../../services/api';
import { isRealTauriRuntime } from '../../services/tauriRuntime';
import { useReadmeDocument, type PrepareReadme } from './readmeRender';

export { jumpToReadme, renderReadme } from './readmeRender';

const prepare: PrepareReadme = (...args) => tauriApi.prepareReadme(...args);

export function usePreparedReadme(markdown: string, owner: string, repo: string, host: string) {
  return useReadmeDocument(markdown, owner, repo, host, isRealTauriRuntime() ? prepare : null);
}
