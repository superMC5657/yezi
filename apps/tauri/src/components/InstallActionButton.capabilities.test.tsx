import { act, cleanup, fireEvent, render, waitFor } from '@testing-library/react';
import { afterEach, it, expect, vi } from 'vitest';
import { InstallActionButton } from './InstallActionButton';

const mocks=vi.hoisted(()=>({batch:vi.fn()}));
vi.mock('../services/api/client',async(importOriginal)=>({...await importOriginal<typeof import('../services/api/client')>(),isTauri:true}));
vi.mock('../services/api',()=>({tauriApi:{cachedCardActions:mocks.batch}}));
afterEach(cleanup);
it('coalesces visible buttons and a late capability for the previous app cannot change the replacement button',async()=>{
  type Rows=Record<string,string>;
  let first!:(rows:Rows)=>void;
  mocks.batch.mockImplementationOnce(()=>new Promise<Rows>(resolve=>{first=resolve;}))
    .mockResolvedValueOnce({'acme/current':'wrong_platform'})
    .mockResolvedValueOnce({'acme/current':'requires_inspection','acme/other':'available'});
  const open=vi.fn(),install=vi.fn();
  const cards=(ids:string[])=><>{ids.map((id,i)=><InstallActionButton key={i} app={{id,name:id,platforms:['linux']}} status={{isInstalled:false,isManaged:false}} actions={{onOpenDetail:open,onQuickInstall:install}}/>)}</>;
  const view=render(cards(['acme/previous','acme/other']));
  await waitFor(()=>expect(mocks.batch).toHaveBeenNthCalledWith(1,['acme/previous','acme/other']));
  view.rerender(cards(['acme/current','acme/other']));
  await waitFor(()=>expect(mocks.batch).toHaveBeenNthCalledWith(2,['acme/current']));
  await act(async()=>{first({'acme/previous':'available','acme/other':'available'});});
  fireEvent.click(view.getAllByRole('button')[0]);
  expect(open).toHaveBeenCalledWith('acme/current'); expect(install).not.toHaveBeenCalled();
  await act(async()=>{window.dispatchEvent(new Event('focus'));});
  await waitFor(()=>expect(mocks.batch).toHaveBeenCalledTimes(3));
  fireEvent.click(view.getAllByRole('button')[0]);
  expect(install).toHaveBeenCalledWith('acme/current');
});
