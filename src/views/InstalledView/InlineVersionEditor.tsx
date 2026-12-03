import React, { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Check, X } from 'lucide-react';

interface InlineVersionEditorProps {
  initialVersion: string;
  onSave: (version: string) => Promise<boolean>;
  onCancel: () => void;
}

/** 标题行内嵌的紧凑版本编辑器：支持 IME 安全 Enter 提交、Esc/失焦取消与留空清空。 */
export const InlineVersionEditor: React.FC<InlineVersionEditorProps> = ({
  initialVersion,
  onSave,
  onCancel,
}) => {
  const { t } = useTranslation();
  const inputId = useId();
  const formRef = useRef<HTMLFormElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const savingRef = useRef(false);
  const [value, setValue] = useState(initialVersion);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  const submitValue = async () => {
    if (savingRef.current) return;
    const trimmed = value.trim();
    if (trimmed === initialVersion.trim()) {
      onCancel();
      return;
    }
    savingRef.current = true;
    setSaving(true);
    try {
      const ok = await onSave(trimmed);
      if (ok) {
        onCancel();
      } else {
        inputRef.current?.focus();
      }
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (!savingRef.current) onCancel();
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      // 拦截 IME 组合上屏（含 WebKit/Safari 229 事件序），避免中文输入法回车误提交。
      if (e.nativeEvent.isComposing || e.keyCode === 229) return;
      void submitValue();
    }
  };

  const handleBlur = (e: React.FocusEvent<HTMLFormElement>) => {
    if (savingRef.current) return;
    const next = e.relatedTarget as Node | null;
    if (next && formRef.current?.contains(next)) return;
    onCancel();
  };

  return (
    <form
      ref={formRef}
      className="manage-version-editor"
      data-row-click-ignore
      onSubmit={(e) => {
        e.preventDefault();
        void submitValue();
      }}
      onBlur={handleBlur}
    >
      <label htmlFor={inputId} className="sr-only">
        {t('installed.version_input_label')}
      </label>
      <input
        ref={inputRef}
        id={inputId}
        type="text"
        className="manage-version-input"
        value={value}
        readOnly={saving}
        maxLength={64}
        placeholder={t('installed.version_input_placeholder')}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={handleKeyDown}
      />
      <button
        type="submit"
        className="manage-version-editor-btn"
        disabled={saving}
        title={t('installed.save_version_tooltip')}
        aria-label={t('installed.save_version_tooltip')}
      >
        <Check size={11} strokeWidth={1.75} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="manage-version-editor-btn"
        disabled={saving}
        onClick={onCancel}
        title={t('common.cancel')}
        aria-label={t('common.cancel')}
      >
        <X size={11} strokeWidth={1.75} aria-hidden="true" />
      </button>
    </form>
  );
};
