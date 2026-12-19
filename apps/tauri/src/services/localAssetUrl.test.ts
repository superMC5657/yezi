import { expect, it } from 'vitest';
import { isResolvedLocalAssetUrl, isVersionedAssetUrl } from './localAssetUrl';

it('matches canonical native handles and supports old inline data separately', () => {
  expect(isVersionedAssetUrl('yezi-asset://localhost/icons/%E7%99%BD%20icon.svg?v=0123456789abcdef')).toBe(true);
  expect(isVersionedAssetUrl('http://yezi-asset.localhost/cache/logo.png?v=0123456789abcdef')).toBe(true);
  expect(isVersionedAssetUrl('data:image/png;base64,AAAA')).toBe(false);
  expect(isResolvedLocalAssetUrl('data:image/png;base64,AAAA')).toBe(true);
});

it.each([
  'http://yezi-asset.localhost.example.invalid/icons/a.png?v=0123456789abcdef',
  'http://yezi-asset.localhost:8080/icons/a.png?v=0123456789abcdef',
  'https://yezi-asset.localhost/icons/a.png?v=0123456789abcdef',
  'yezi-asset://localhost/icons/a.png',
  'yezi-asset://localhost/other/a.png?v=0123456789abcdef',
  'yezi-asset://localhost/cache/%2F.png?v=0123456789abcdef',
])('rejects a noncanonical handle: %s', url => {
  expect(isResolvedLocalAssetUrl(url)).toBe(false);
});
