import { useTranslation } from 'react-i18next';
import type { Output, Package } from '../../services/api/plugins';
import { ChevronRight } from 'lucide-react';
import { CopyIcon } from '../CopyIcon';
import { useCopy } from '../useCopy';
import { PluginMarkdown } from './Markdown';
import { name } from './shared';

function tsvCell(text: string) {
  return /["\t\r\n]/.test(text) ? '"' + text.replace(/"/g, '""') + '"' : text;
}

export function PluginCopy({ output }: { output: Output }) {
  const { t } = useTranslation();
  const { copiedKey, copy, failedKey } = useCopy();
  const unknown = t('plugins.no_data');
  const heading = t('plugins.application');
  const text = output.type === 'table' ? [
    [heading, ...output.columns.map(c => c.title)],
    ...output.rows.map(row => [row.name, ...output.columns.map(c => row.cells[c.key] ?? unknown)]),
  ].map(cells => cells.map(tsvCell).join('\t')).join('\n') : output.content;
  return (
    <div className="plugin-actions">
      <button className="btn-fluent btn-secondary btn-compact" aria-label={copiedKey ? t('plugins.copied') : undefined}
        onClick={() => void copy('result', text)}>
        <CopyIcon copied={!!copiedKey} />{t('plugins.copy')}</button>
      {failedKey && <span role="alert">{t('common.copy_failed')}</span>}
    </div>
  );
}

export function PluginOutput({ output, open }: { output: Output; open?: (ref: string) => void }) {
  const { t } = useTranslation();
  const unknown = t('plugins.no_data');
  if (output.type !== 'table') return output.type === 'markdown' ? <PluginMarkdown source={output.content} />
    : <div className="plugin-result">{output.content}</div>;
  return <div className="plugin-table"><table>
    <thead><tr><th scope="col">{t('plugins.application')}</th>
      {output.columns.map(c => <th key={c.key} scope="col">{c.title}</th>)}</tr></thead>
    <tbody>{output.rows.map(row => <tr key={row.ref}>
      <th scope="row">{open ? <button type="button" className="catalog-target"
        aria-label={t('plugins.catalog_details') + ' · ' + row.name} onClick={() => open(row.ref)}>
        {row.name}<ChevronRight size={14} aria-hidden /></button> : row.name}</th>
      {output.columns.map(c => <td key={c.key}>{row.cells[c.key] ?? unknown}</td>)}
    </tr>)}</tbody>
  </table></div>;
}

export function PluginResult({ output, pkg, open }: { output: Output; pkg: Package; open: (ref: string) => void }) {
  const { t, i18n } = useTranslation();
  return <>
    <div className="plugin-actions">
      <span className="status-tag">{t('plugins.generated')}</span>
      {name(pkg, i18n.language)} · {t(`plugins.${pkg.source}`)} · {pkg.manifest.publisher}
    </div>
    <PluginOutput output={output} open={open} />
  </>;
}
