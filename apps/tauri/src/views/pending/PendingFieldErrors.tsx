/** 收录校验结果：逐条列出指定字段的问题，没有问题时不渲染。 */
import React from 'react';
import { useTranslation } from 'react-i18next';
import { errorText, type PendingDraftErrors } from './draftModel';

interface PendingFieldErrorsProps {
  errors: PendingDraftErrors;
  /** 只显示这些字段；不传则全部列出。 */
  fields?: ReadonlyArray<keyof PendingDraftErrors>;
}

export const PendingFieldErrors: React.FC<PendingFieldErrorsProps> = ({ errors, fields }) => {
  const { t } = useTranslation();
  const keys = fields ?? (Object.keys(errors) as Array<keyof PendingDraftErrors>);
  return (
    <>
      {keys.map((key) => {
        const code = errors[key];
        return code ? (
          <span key={key} data-testid={`pending-error-${key}`} className="pending-field-error">
            {errorText(t, code)}
          </span>
        ) : null;
      })}
    </>
  );
};
