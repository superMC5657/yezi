/** 草稿表单里两个可收起分组的展开状态，记住上次的选择。 */
import { useEffect, useRef, useState } from 'react';
import {
  getPendingSectionPrefs,
  hydratePendingSectionPrefs,
  pendingSectionPrefsReady,
  setPendingSectionPrefs,
} from '../../lib/pendingPrefs';

export function usePendingSections() {
  const [sections, setSections] = useState(getPendingSectionPrefs);
  const edited = useRef(false);

  useEffect(() => {
    let active = true;
    void hydratePendingSectionPrefs().then(() => {
      // 读取完成前用户已经展开或收起过，以用户的操作为准。
      if (active && !edited.current && pendingSectionPrefsReady()) setSections(getPendingSectionPrefs());
    });
    return () => { active = false; };
  }, []);

  const toggleSection = (key: keyof typeof sections) => {
    edited.current = true;
    const next = { ...sections, [key]: !sections[key] };
    setPendingSectionPrefs(next);
    setSections(next);
  };

  // 校验定位只展开当前表单，不改用户记住的折叠偏好。
  const revealRuntime = () => {
    edited.current = true;
    setSections((current) => ({ ...current, runtime: true }));
  };

  return { sections, toggleSection, revealRuntime };
}
