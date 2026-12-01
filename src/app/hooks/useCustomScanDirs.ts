/**
 * 自定义扫描路径（`custom_scan_dirs`）的读取、添加与移除：设置页与导入弹窗共用，
 * 校验与归一化由后端 `save_custom_scan_dirs` 负责，前端只展示其返回结果与错误。
 */
import { useCallback, useEffect, useState } from 'react';
import type { CustomScanDirEntry } from '../../types';
import { tauriApi } from '../../services/api';

interface UseCustomScanDirsOptions {
  /** 为 false 时不加载（如弹窗关闭时）。 */
  enabled?: boolean;
  /** 目录列表保存成功后调用（如触发重扫）。 */
  onSaved?: (entries: CustomScanDirEntry[]) => void | Promise<void>;
}

export function useCustomScanDirs({ enabled = true, onSaved }: UseCustomScanDirsOptions = {}) {
  const [entries, setEntries] = useState<CustomScanDirEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    setError(null);
    tauriApi
      .listCustomScanDirs()
      .then((list) => {
        if (alive && Array.isArray(list)) setEntries(list);
      })
      .catch(() => {
        /* 读取失败保持当前列表 */
      });
    return () => {
      alive = false;
    };
  }, [enabled]);

  const save = useCallback(
    async (paths: string[]): Promise<boolean> => {
      setError(null);
      setIsSaving(true);
      try {
        const saved = await tauriApi.saveCustomScanDirs(paths);
        const next = Array.isArray(saved) ? saved : [];
        setEntries(next);
        await onSaved?.(next);
        return true;
      } catch (err) {
        setError(String(err));
        return false;
      } finally {
        setIsSaving(false);
      }
    },
    [onSaved],
  );

  /** 弹出目录选择器并追加所选目录；用户取消时返回 null，否则返回是否保存成功。 */
  const addViaPicker = useCallback(
    async (pickerTitle: string): Promise<boolean | null> => {
      setError(null);
      let picked: string | null = null;
      try {
        picked = await tauriApi.selectFolder(undefined, pickerTitle);
      } catch {
        return null;
      }
      if (!picked) return null;
      return save([...entries.map((d) => d.path), picked]);
    },
    [entries, save],
  );

  const remove = useCallback(
    (targetPath: string) => save(entries.filter((d) => d.path !== targetPath).map((d) => d.path)),
    [entries, save],
  );

  return { entries, error, isSaving, addViaPicker, remove };
}
