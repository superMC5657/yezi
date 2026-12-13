import { expect, it } from 'vitest';
import { version } from '../../../../../package.json';
import { handlePluginCommand } from './plugins';

it('reports the workspace release version for the Demo', () => {
  expect(version).toBeTruthy();
  for (const command of ['plugin:app|version', 'plugin:app|get_version']) {
    expect(handlePluginCommand(command, {})).toEqual({ handled: true, result: `${version}-demo` });
  }
});
