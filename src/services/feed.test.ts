import { describe, expect, it, vi } from 'vitest';
import { subscribeAffinityUpdated } from './feed';

describe('画像更新订阅', () => {
  it('subscribeAffinityUpdated 可监听 zstore:affinity-updated 事件并正确解绑', () => {
    const onUpdate = vi.fn();
    const unsub = subscribeAffinityUpdated(onUpdate);
    window.dispatchEvent(new CustomEvent('zstore:affinity-updated'));
    expect(onUpdate).toHaveBeenCalledTimes(1);
    unsub();
    window.dispatchEvent(new CustomEvent('zstore:affinity-updated'));
    expect(onUpdate).toHaveBeenCalledTimes(1);
  });
});
