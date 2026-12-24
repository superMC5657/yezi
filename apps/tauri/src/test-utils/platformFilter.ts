import { fireEvent } from '@testing-library/react';

/** 点开侧栏的平台筛选；各平台的勾选项只在面板打开时渲染。 */
export function openPlatformFilter(root: ParentNode = document): HTMLElement {
  const trigger = root.querySelector<HTMLElement>('.platform-trigger');
  if (!trigger) throw new Error('platform filter trigger missing');
  if (trigger.getAttribute('aria-expanded') !== 'true') fireEvent.click(trigger);
  return trigger;
}
