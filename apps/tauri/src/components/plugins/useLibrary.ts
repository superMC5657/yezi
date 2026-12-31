import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { choosePlugin, pluginAction, type Action, type Offer, type Preview, type Setup } from '../../services/api/plugins';
import { useRequest, useSnapshot } from './shared';

export interface Review { preview: Preview; request?: string }
interface Failure { id: string; error: string }
/** One setting that could not be saved, with the value that was refused. */
interface Unsaved extends Failure { key: string; value: string }

/** Downloaded reviews outlive the page that asked for them. The core decides whether each one is still valid. */
const downloaded = new Map<string, Review>();

/** Kept outside the page, so a card still says what was not saved after the user has been elsewhere. */
let refused: Unsaved[] = [];
const readers = new Set<() => void>();
function watch(reader: () => void) {
  readers.add(reader);
  return () => { readers.delete(reader); };
}
function refuse(next: Unsaved[]) {
  refused = next;
  readers.forEach(read => read());
}
const others = (id: string, key?: string) => refused.filter(v => v.id !== id || (key !== undefined && v.key !== key));
/** Drops the problems of one setting, or of the whole plugin once its form no longer holds the text. */
export function forget(id: string, key?: string) {
  const rest = others(id, key);
  if (rest.length !== refused.length) refuse(rest);
}
const lastRefused = (list: Unsaved[], id: string) => list.filter(v => v.id === id).pop();

export function useLibrary(open: (id: string) => void) {
  const { snapshot, newest, refresh, failed } = useSnapshot();
  const job = useRequest();
  const [target, setTarget] = useState('');
  const [review, setReview] = useState<Review>();
  const [setup, setSetup] = useState<Setup>();
  const [waiting, setWaiting] = useState('');
  const [failure, setFailure] = useState<Failure>();
  const problems = useSyncExternalStore(watch, () => refused);
  const saving = useRef<Promise<unknown>>(Promise.resolve());
  const running = useRef(0);
  const warned = useRef('');
  const mounted = useRef(true);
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
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; awaited.current = ''; };
  }, []);

  const market = snapshot?.market;
  function ready(offer?: Offer): Review | undefined {
    const { id } = offer?.package.manifest ?? { id: '' };
    const found = downloaded.get(id);
    return found && found.preview.package.digest === offer?.package.digest
      && !!found.request && market?.reviews.includes(found.request) ? found : undefined;
  }

  /** The installed plugin once every change made so far is saved. */
  function saved(id: string) {
    return saving.current.then(() => newest.current?.plugins[id]);
  }

  /**
   * Saves one setting. Changes are saved in the order they were made. Pass an API key, or an
   * empty one to clear it, together with the address. Resolves to false when nothing was saved.
   */
  function save(id: string, key: string, value: string, apiKey?: string) {
    running.current++;
    const run = saving.current.then(async () => {
      const settings = { [key]: value };
      try {
        const generation = newest.current?.plugins[id]?.generation ?? '';
        await pluginAction(key === 'endpoint' && newest.current?.plugins[id]?.package.manifest.permissions.endpoint
          ? { action: 'configure_endpoint', id, generation, settings, apiKey } : { action: 'configure', id, settings });
      } catch (reason) {
        refuse([...others(id, key), { id, key, value, error: typeof reason === 'string' ? reason : 'error' }]);
        return false;
      }
      forget(id, key);
      await refresh();
      return true;
    }).finally(() => { running.current--; });
    saving.current = run;
    return run;
  }

  /**
   * Leaves the form of a plugin once its changes are saved. A change that was refused keeps the
   * form open once, so the reason can be read. Leaving again gives that text up.
   */
  function finish(id: string, leave: () => void) {
    const end = () => {
      if (!mounted.current) return;
      const problem = lastRefused(refused, id);
      const mark = problem ? JSON.stringify([id, problem.key, problem.value]) : '';
      if (mark && warned.current !== mark) { warned.current = mark; return; }
      leave();
    };
    if (running.current) void saving.current.then(end);
    else end();
  }

  function submit(action: Action, done?: () => void) {
    setFailure(undefined);
    setTarget('id' in action ? action.id : '');
    job.perform(async () => {
      await saving.current;
      const reply = await pluginAction<Setup | null>(action);
      await refresh();
      return reply;
    }, reply => {
      if (action.action === 'remove') forget(action.id);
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

  return { snapshot, refresh, failed, job, review, submit, save, saved, finish, inspect, pick, settle, cancelDownload, errorOf, ready,
    unsaved: (id: string) => lastRefused(problems, id)?.error,
    dismiss: () => { job.cancel(); setReview(undefined); },
    busy: job.busy, transferring: (id: string) => waiting === id || !!market?.downloads[id] };
}
export type Library = ReturnType<typeof useLibrary>;
