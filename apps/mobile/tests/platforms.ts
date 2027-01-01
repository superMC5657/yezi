import type { Capabilities } from '../src/commands';

export const installAndroid: Capabilities = {
  platform: 'android', device: true, apk_download: true, query: true, install: 'source',
  uninstall: true, system_theme: true, system_proxy: true, documents: true,
  copy_verification: true, open_verification: true,
};

export const browseAndroid: Capabilities = {
  ...installAndroid, query: false, install: 'unsupported', uninstall: false,
};

export const ios: Capabilities = {
  ...browseAndroid, platform: 'ios', device: false, apk_download: false,
  system_theme: false, system_proxy: false, documents: false,
  copy_verification: false, open_verification: false,
};
