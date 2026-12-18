const LOCAL_ASSET_HOST = 'yezi-asset.localhost';
const VERSIONED_ASSET = /^(?:yezi-asset:\/\/localhost|http:\/\/yezi-asset\.localhost)\/(?:icons|cache)\/(?:[A-Za-z0-9._~-]|%[0-9A-F]{2}|\/)+\?v=[0-9a-f]{16}$/;

/** For server-generated display handles only; Markdown author URLs never confer this trust. */
export function isVersionedAssetUrl(url: unknown): url is string {
  if (typeof url !== 'string' || url.length > 2112 || !VERSIONED_ASSET.test(url)) return false;
  const path = url.slice(url.indexOf('/', url.indexOf('://') + 3) + 1).split('?', 1)[0];
  return path.split('/').slice(1).every(segment => {
    try {
      const decoded = decodeURIComponent(segment);
      return decoded.length > 0 && !decoded.startsWith('.') && !/[\\/%:\u0000-\u001f\u007f]/.test(decoded) && !/[. ]$/.test(decoded);
    } catch {
      return false;
    }
  });
}

export function isResolvedLocalAssetUrl(url: unknown): boolean {
  return (typeof url === 'string' && url.startsWith('data:')) || isVersionedAssetUrl(url);
}

/** Reserve this origin even if path, version, port or spelling is not valid for display. */
export function isReservedAssetOrigin(value: string): boolean {
  if (/^yezi-asset:/i.test(value)) return true;
  // Don't parse an arbitrarily large legacy data URI just to rule out HTTP.
  if (!/^https?:/i.test(value)) return false;
  try {
    return new URL(value).hostname.replace(/\.+$/, '') === LOCAL_ASSET_HOST;
  } catch {
    return false;
  }
}
