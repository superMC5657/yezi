import type { BuiltCollectionDeepLink } from '../../services/api/catalog';
import {
  COLLECTION_MAX_DEEPLINK_LEN,
  COLLECTION_NOTE_MAX_CHARS,
  COLLECTION_TITLE_MAX_CHARS,
  normalizeCollectionAppIds,
  sanitizeCollectionText,
} from '../../utils/collectionShare';
import { argStr, warnUnknownArgs, type InvokeArgs } from './common';

// Rust urlencoding escapes five extra characters compared with encodeURIComponent.
function encode(value: string): string {
  return encodeURIComponent(value).replace(/[!'()*]/g, (ch) =>
    '%' + ch.charCodeAt(0).toString(16).toUpperCase(),
  );
}

export function handleBuildCollectionDeepLink(a: InvokeArgs): BuiltCollectionDeepLink {
  warnUnknownArgs(['title', 'note', 'appIds'], a, 'handleBuildCollectionDeepLink');
  const title = argStr(a, 'title');
  const note = argStr(a, 'note');
  const cleanIds = normalizeCollectionAppIds(
    Array.isArray(a.appIds) ? a.appIds.filter((id) => typeof id === 'string') : [],
  );
  if (cleanIds.length === 0) {
    return {
      url: '',
      length: 0,
      exceeds_max_len: false,
      app_ids: [],
    };
  }

  const encodedIds = cleanIds
    .map((id) => encode(id).replace(/%2F/gi, '/').replace(/%3A/gi, ':'))
    .join(',');

  const params: string[] = [`ids=${encodedIds}`];
  const cleanTitle = sanitizeCollectionText(title, COLLECTION_TITLE_MAX_CHARS);
  if (cleanTitle) {
    params.push(`title=${encode(cleanTitle)}`);
  }
  const cleanNote = sanitizeCollectionText(note, COLLECTION_NOTE_MAX_CHARS);
  if (cleanNote) {
    params.push(`note=${encode(cleanNote)}`);
  }

  const url = `yezi://collection?${params.join('&')}`;
  const length = url.length;
  return {
    url,
    length,
    exceeds_max_len: length > COLLECTION_MAX_DEEPLINK_LEN,
    app_ids: cleanIds,
  };
}
