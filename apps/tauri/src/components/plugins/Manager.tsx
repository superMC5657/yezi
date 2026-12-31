import { useState } from 'react';
import { ArrowLeft } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { Editor } from './Editor';
import { entryOf, providesChat } from './entry';
import { PluginGlyph } from './Glyph';
import { PluginRow, PluginSwitch, usePluginStatus } from './PluginRow';
import { ReviewDialog } from './ReviewDialog';
import { name } from './shared';
import { useLibrary, type Library } from './useLibrary';

/**
 * Setup opened from app details, over the text being read. With no ID it lists the
 * AI services, because the command that opened it is still missing one.
 */
export function Manager({ close, initialId }: { close: () => void; initialId?: string }) {
  const { t, i18n } = useTranslation();
  const [chosen, choose] = useState('');
  const library = useLibrary(choose);
  const { snapshot, busy } = library;
  const id = initialId ?? chosen;
  const entry = snapshot && id ? entryOf(snapshot, id) : undefined;
  const back = () => { library.settle(); choose(''); };
  const leave = chosen ? back : close;
  const pkg = entry?.pkg;
  const label = pkg && name(pkg, i18n.language);
  const heading = label ?? t('plugins.group_ai');
  const providers = !snapshot || id ? [] : [...snapshot.shelves.builtin, ...snapshot.shelves.installed]
    .filter(key => providesChat(entryOf(snapshot, key).pkg));
  return <>
    <ModalShell layer="top" size="md" onClose={busy ? () => {} : () => library.finish(id, leave)}
      onEscape={busy ? () => {} : leave} ariaLabel={heading}>
      <ModalHeader title={label ? <span className="plugin-heading-name" title={label}>{label}</span> : heading}
        icon={pkg && <PluginGlyph size="lg" icon={entry.offer?.icon} tone={entry.plugin?.tone ?? entry.offer?.tone} />}
        subtitle={pkg && [pkg.manifest.publisher, 'v' + pkg.manifest.version, t(`plugins.${pkg.source}`)].filter(Boolean).join('  ·  ')}
        closeLabel={t('plugins.close')} onClose={() => library.finish(id, close)} closeDisabled={busy}
        actions={chosen && <button className="btn-fluent btn-ghost btn-compact" disabled={busy} onClick={() => library.finish(id, back)}>
          <ArrowLeft aria-hidden />{t('plugins.back')}</button>} />
      {snapshot && entry ? entry.plugin?.enabled && !entry.plugin.purge_pending
        ? <Editor key={`${id}:${entry.plugin.package.digest}`} {...{ id, snapshot, library, close }} selected={entry.plugin} />
        : <TurnOn {...{ library, id }} />
        : <div className="modal-body plugin-body">
          {snapshot && <><span className="plugin-note">{t('plugins.provider_required')}</span>
            <div className="plugin-list">{providers.map(key =>
              <PluginRow key={key} id={key} snapshot={snapshot} library={library} open={choose} />)}</div></>}
        </div>}
    </ModalShell>
    <ReviewDialog library={library} />
  </>;
}

function TurnOn({ library, id }: { library: Library; id: string }) {
  const { t } = useTranslation();
  const snapshot = library.snapshot!;
  const entry = entryOf(snapshot, id);
  const status = usePluginStatus({ entry, snapshot, library });
  return <div className="modal-body plugin-body">
    {status && <div className="plugin-row-status">{status}</div>}
    <div className="plugin-list"><div className="plugin-row">
      <span className="plugin-identity">{t('plugins.turn_on_hint')}</span>
      <PluginSwitch {...{ entry, snapshot, library }} />
    </div></div>
  </div>;
}
