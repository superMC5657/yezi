import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import type { LaunchpadEntry } from '../../types';
import type { DiscussionStatePatch } from './useLaunchpadFeed';

export type DiscussionSlot = 'topic' | 'post' | `reaction:${string}` | `vote:${string}`;
type FinishWrite = (patch?: DiscussionStatePatch) => boolean;

export function discussionKey(entry: LaunchpadEntry): string {
  return `${entry.summary.id.toLowerCase()}:${entry.discussion_repo.toLowerCase()}#${entry.discussion_number}`;
}

/** 卡片与弹窗共用一次写入；弹窗关闭只撤销显示，不撤销当前账号的回执。 */
export function useDiscussionWrites(
  authKey: string,
  publish: (entry: LaunchpadEntry, patch: DiscussionStatePatch) => void,
) {
  const pending = useRef(new Map<string, Map<DiscussionSlot, Promise<void>>>());
  const [busyTopics, setBusyTopics] = useState<ReadonlySet<string>>(() => new Set());

  useLayoutEffect(() => {
    const flights = pending.current;
    setBusyTopics(new Set());
    return () => flights.clear();
  }, [authKey]);

  const pendingDiscussion = useCallback((entry: LaunchpadEntry) => {
    const writes = pending.current.get(discussionKey(entry));
    return writes?.size ? Promise.all(writes.values()) : undefined;
  }, []);

  const beginDiscussionWrite = useCallback((entry: LaunchpadEntry, slot: DiscussionSlot): FinishWrite | null => {
    const key = discussionKey(entry);
    const writes = pending.current.get(key) ?? new Map<DiscussionSlot, Promise<void>>();
    if (writes.has(slot)) return null;
    let release!: () => void;
    const done = new Promise<void>((resolve) => { release = resolve; });
    writes.set(slot, done);
    pending.current.set(key, writes);
    if (slot === 'topic') setBusyTopics((prev) => new Set(prev).add(key));

    return (patch) => {
      release();
      // 换号、卸载或重复完成时，不发布，也不清除后来同一按钮的忙态。
      if (pending.current.get(key)?.get(slot) !== done) return false;
      writes.delete(slot);
      if (!writes.size) pending.current.delete(key);
      if (slot === 'topic') setBusyTopics((prev) => {
        const next = new Set(prev);
        next.delete(key);
        return next;
      });
      if (patch) publish(entry, patch);
      return true;
    };
  }, [publish]);

  return { beginDiscussionWrite, pendingDiscussion, busyTopics };
}
