import { afterEach, expect, it, vi } from 'vitest';
import { copyTextToClipboard } from './appHelper';

const legacy = Object.getOwnPropertyDescriptor(document, 'execCommand');
afterEach(() => {
  vi.unstubAllGlobals();
  if (legacy) Object.defineProperty(document, 'execCommand', legacy);
  else Reflect.deleteProperty(document, 'execCommand');
  document.body.replaceChildren();
});

it('restores focus and removes the temporary field when both copy methods fail', async () => {
  const button = document.createElement('button');
  document.body.append(button);
  button.focus();
  const writeText = vi.fn().mockRejectedValueOnce(new Error('denied')).mockResolvedValueOnce(undefined);
  vi.stubGlobal('navigator', { clipboard: { writeText } });
  const fallback = vi.fn(() => {
    document.querySelector('textarea')!.focus();
    throw new Error('unavailable');
  });
  Object.defineProperty(document, 'execCommand', { value: fallback, configurable: true });
  expect(await copyTextToClipboard('sample')).toBe(false);
  expect(document.activeElement).toBe(button);
  expect(document.querySelector('textarea')).toBeNull();
  expect(await copyTextToClipboard('retry')).toBe(true);
  expect(fallback).toHaveBeenCalledTimes(1);
});

it('does not attempt fallback after the originating request was released', async () => {
  const controller = new AbortController();
  const fallback = vi.fn(() => true);
  Object.defineProperty(document, 'execCommand', { value: fallback, configurable: true });
  vi.stubGlobal('navigator', { clipboard: { writeText: async () => {
    controller.abort();
    throw new Error('denied');
  } } });
  expect(await copyTextToClipboard('sample', controller.signal)).toBe(false);
  expect(fallback).not.toHaveBeenCalled();
});
