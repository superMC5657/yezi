import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { choosePlugin, pluginAction, type Action, type Offer, type Preview, type Setup } from '../../services/api/plugins';
import { useRequest, useSnapshot } from './shared';

export interface Review { preview: Preview; request?: string }
interface Failure { id: string; error: string }

/** Downloaded reviews outlive the page that asked for them. The core decides whether each one is still valid. */
const downloaded = new Map<string, Review>();

export function useLibrary(open: (id: string) => void) {
  const { snapshot, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [target, setTarget] = useState('');
  const [review, setReview] = useState<Review>();
  const [setup, setSetup] = useState<Setup>();
  const [waiting, setWaiting] = useState('');
  const [failure, setFailure] = useState<Failure>();
  // Only this download may open its review without another click.
  const awaited = useRef('');
  const navigate = useRef(open);
  navigate.current = open;

  useLayoutEffect(() => {
    if (!setup || !snapshot || snapshot.revision < setup.revision) return;
    const plugin = snapshot.plugins[setup.id];
    if (plugin?.generation === setup.generation && plugin.enabled && plugin.needs_configuration?.length) navigate.current(setup.id);
    setSetup(undefined);
  }, [setup, snapshot]);

  /** Called when the user moves on. A running download continues but no longer interrupts them. */
  const settle = useCallback(() => {
    awaited.current = '';
    setWaiting('');
    setSetup(undefined);
    setFailure(undefined);
    setTarget('');
  }, []);
  useEffect(() => () => { awaited.current = ''; }, []);

  const market = snapshot?.market;
  function ready(offer?: Offer): Review | undefined {
    const { id } = offer?.package.manifest ?? { id: '' };
    const found = downloaded.get(id);
    return found && found.preview.package.digest === offer?.package.digest
      && !!found.request && market?.reviews.includes(found.request) ? found : undefined;
  }

  function submit(action: Action, done?: () => void) {
    setFailure(undefined);
    setTarget('id' in action ? action.id : '');
    job.perform(async () => {
      const reply = await pluginAction<Setup | null>(action);
      await refresh();
      return reply;
    }, reply => {
      if (action.action === 'install') {
        if (review) downloaded.delete(review.preview.id);
        setReview(undefined);
      }
      if (reply && (action.action === 'install' || action.action === 'enable')) setSetup(reply);
      done?.();
    }, { cancellable: false, runtime: action.action === 'clean', market: review?.preview.package.source === 'market' });
  }

  function inspect(offer: Offer) {
    const { source, digest, manifest: { id } } = offer.package;
    setFailure(undefined);
    setTarget(id);
    if (source !== 'market') {
      job.perform(() => pluginAction<Preview>({ action: 'bundled', name: id }), preview => setReview({ preview }), { cancellable: false });
      return;
    }
    const known = ready(offer);
    if (known) { setReview(known); return; }
    const request = crypto.randomUUID();
    awaited.current = request;
    setWaiting(id);
    void pluginAction<Preview>({ action: 'download', id, digest, request }).then(async preview => {
      downloaded.set(id, { preview, request });
      await refresh();
      if (awaited.current === request) setReview({ preview, request });
    }, reason => {
      const error = typeof reason === 'string' ? reason : 'error';
      if (error !== 'cancelled') setFailure({ id, error });
    }).finally(() => {
      if (awaited.current !== request) return;
      awaited.current = '';
      setWaiting('');
    });
  }

  function pick(development: boolean, example?: string) {
    setFailure(undefined);
    setTarget('');
    job.perform(() => choosePlugin(development, example), preview => { if (preview) setReview({ preview }); }, { cancellable: false });
  }

  function cancelDownload(request: string) {
    if (awaited.current === request) { awaited.current = ''; setWaiting(''); }
    void pluginAction({ action: 'cancel', request }).catch(() => {});
  }

  /** The problem to show next to a plugin, or on the page when `id` is empty. */
  function errorOf(id: string): { error: string; market: boolean } | undefined {
    if (review) return;
    if (id && failure?.id === id) return { error: failure.error, market: true };
    return job.error && target === id ? { error: job.error, market: !!job.market } : undefined;
  }

  return { snapshot, refresh, failed, job, review, submit, inspect, pick, settle, cancelDownload, errorOf, ready,
    dismiss: () => { job.cancel(); setReview(undefined); },
    busy: job.busy, transferring: (id: string) => waiting === id || !!market?.downloads[id] };
}
export type Library = ReturnType<typeof useLibrary>;
