import { useLayoutEffect, useRef, useState } from 'react';
import { useDocumentEffect } from './useDocumentEffect';
import { Check, ChevronDown, Moon, Smartphone, Sun } from 'lucide-react';
import { SettingsRow } from '../../tauri/src/components/SettingsRow';
import { PageHeader } from '../../tauri/src/components/PageHeader';
import { appearanceKeys, type AppearanceKey, type useAppearance } from './appearance';
import { CMD, tauriInvoke } from './commands';
import { Dialog, Loading, Notice } from './components';
import { shared, t } from './i18n';
import { NetworkSettings } from './NetworkSettings';
import { CatalogSources } from './CatalogSources';
import { AccountEntry } from './Account';
import type { useStartup } from './useStartup';

const titles = { theme: 'theme_mode', language: 'language_title', ui_scale: 'ui_scale', font_size: 'font_size' } as const;
const themes = { light: Sun, dark: Moon, system: Smartphone };

function label(key: AppearanceKey, value: string) {
  switch (key) {
    case 'theme': return shared('settings', value === 'light' ? 'theme_light' : value === 'dark' ? 'theme_dark' : 'theme_system');
    case 'language': return value === 'en-US' ? 'English' : '简体中文';
    case 'ui_scale': return value + '%';
    case 'font_size': return shared('settings', value === '12' ? 'font_size_compact' : value === '16' ? 'font_size_comfortable' : 'font_size_standard');
  }
}

function Value({ field, value }: { field: AppearanceKey; value: string }) {
  const Icon = field === 'theme' && themes[value as keyof typeof themes];
  return <>{Icon && <Icon aria-hidden="true" />}<span>{label(field, value)}</span></>;
}

type Group = 'appearance' | 'network';

function useAnchor() {
  const [networkReady, setNetworkReady] = useState(false);
  const [restore, setRestore] = useState<Group>();
  const last = useRef<Group>(undefined);
  const writes = useRef(Promise.resolve());
  const [failed, setFailed] = useState(false);
  useDocumentEffect(() => {
    if (last.current) return () => {};
    let current = true;
    void tauriInvoke<Group | null>(CMD.settingsAnchor, 3000, { anchor: null }).then(anchor => {
      if (!current || last.current || !anchor) return;
      setRestore(anchor);
    }).catch(() => { if (current && !last.current) setFailed(true); });
    return () => { current = false; };
  }, []);
  // A loading placeholder can be too short to scroll to the network section.
  // Finish restoring only after the real rows render, unless the user moved first.
  useLayoutEffect(() => {
    if (!restore || last.current || (restore === 'network' && !networkReady)) return;
    last.current = restore;
    if (restore === 'network') document.getElementById('settings-network')?.scrollIntoView?.();
  }, [restore, networkReady]);
  function remember(anchor: Group) {
    if (last.current === anchor) return;
    last.current = anchor;
    writes.current = writes.current.then(async () => {
      try {
        await tauriInvoke(CMD.settingsAnchor, null, { anchor });
        setFailed(false);
      } catch {
        if (last.current === anchor) {
          last.current = undefined;
          setFailed(true);
        }
      }
    });
  }
  return { remember, failed, setNetworkReady };
}

export function SettingsPage({ startup, appearance, choice, choose }: {
  startup: ReturnType<typeof useStartup>; appearance: ReturnType<typeof useAppearance>;
  choice?: AppearanceKey; choose: (field: AppearanceKey) => void;
}) {
  const { display, errors, select } = appearance;
  const { remember, failed, setNetworkReady } = useAnchor();
  const trigger = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (!choice && trigger.current?.isConnected) {
      trigger.current.focus();
      trigger.current = null;
    }
  }, [choice]);
  const active = choice && display?.[choice];
  return <>
    <PageHeader title={shared('items', 'settings')} />
    <section className="settings-section" id="settings-account">
      <h3 className="settings-section-title">{t('账号', 'Account')}</h3>
      <div className="settings-group"><AccountEntry /></div>
    </section>
    <section className="settings-section" id="settings-appearance" onFocus={() => remember('appearance')}>
      <h3 className="settings-section-title">{shared('settings', 'appearance')}</h3>
      {display ? <div className="settings-group">
        {appearanceKeys.map(key => {
          const title = shared('settings', titles[key]);
          const { value, options } = display[key];
          return <SettingsRow key={key} title={title}
            status={errors[key] && <span className="settings-row-note" role="alert">
              {t('保存失败，已恢复上次保存的值', 'Could not save. Restored the last saved value.')}
            </span>}>
            <button className="btn-fluent btn-ghost" aria-label={title + ' · ' + label(key, value)}
              disabled={options.length < 2} aria-haspopup="dialog" onClick={event => {
                trigger.current = event.currentTarget;
                choose(key);
              }}>
              <Value field={key} value={value} /><ChevronDown aria-hidden="true" />
            </button>
          </SettingsRow>;
        })}
      </div> : <Notice retry={startup.reload}>{t('无法读取外观设置', 'Could not read appearance settings')}</Notice>}
    </section>
    <section className="settings-section" id="settings-network" onFocus={() => remember('network')}>
      <h3 className="settings-section-title">{shared('settings', 'network_data')}</h3>
      <div className="settings-group">
        <NetworkSettings systemProxy={!!startup.snapshot?.capabilities?.system_proxy} onReady={setNetworkReady} />
        <CatalogSources startup={startup} />
      </div>
    </section>
    {failed && <p role="alert" className="caption">{t('无法恢复设置位置', 'Could not restore your position')}</p>}
    {choice && <Dialog title={shared('settings', titles[choice])}>
      {active ? active.options.map(value =>
        <button key={value} className="btn-fluent btn-ghost option" aria-pressed={value === active.value}
          onClick={() => { select(choice, value); history.back(); }}>
          <Value field={choice} value={value} />{value === active.value && <Check aria-hidden="true" />}
        </button>) : <Loading>{t('正在读取外观设置…', 'Loading appearance settings…')}</Loading>}
    </Dialog>}
  </>;
}
