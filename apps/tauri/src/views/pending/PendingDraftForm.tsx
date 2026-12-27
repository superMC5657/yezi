/** 收录草稿的表单字段：两列等宽排列，不常用的字段默认收起。 */
import React from 'react';
import { useTranslation } from 'react-i18next';
import { SelectMenu } from '../../components/SelectMenu';
import { OFFICIAL_CATEGORIES } from '../../utils/appHelper';
import { CODE_INPUT, PendingField, PendingSection, PendingTextField } from './PendingField';
import { PendingFieldErrors } from './PendingFieldErrors';
import type { PendingDraftErrors } from './draftModel';
import type { PendingDraftEditor } from './usePendingDraftEditor';

/** `pending.fields` 里的字段名称。 */
type FieldLabel =
  | 'coords' | 'owner' | 'repo' | 'release_repo' | 'name' | 'description' | 'category' | 'license' | 'homepage' | 'default_version'
  | 'category_name' | 'icon' | 'aliases' | 'description_en' | 'platforms' | 'identifiers';

interface PendingDraftFormProps {
  editor: PendingDraftEditor;
  /** 已保存的草稿不能换仓库，只在仓库有问题时列出问题。 */
  locked: boolean;
}

interface TextAreaProps extends Omit<React.TextareaHTMLAttributes<HTMLTextAreaElement>, 'onChange'> {
  label: string;
  value: string;
  onChange: (value: string) => void;
  invalid?: boolean;
}

const TextArea: React.FC<TextAreaProps> = ({ label, onChange, invalid = false, ...rest }) => (
  <textarea
    className="pending-textarea"
    rows={2}
    aria-label={label}
    aria-invalid={invalid || undefined}
    onChange={(event) => onChange(event.target.value)}
    {...rest}
  />
);

export const PendingDraftForm: React.FC<PendingDraftFormProps> = ({ editor, locked }) => {
  const { t } = useTranslation();
  const { values, text, errors, setField, setTextField, sections, toggleSection } = editor;
  const label = (key: FieldLabel) => t(`pending.fields.${key}`);
  const error = (field: keyof PendingDraftErrors) => <PendingFieldErrors errors={errors} fields={[field]} />;
  const coordErrors = <PendingFieldErrors errors={errors} fields={['owner', 'repo', 'id']} />;
  const hasCoordErrors = Boolean(errors.owner || errors.repo || errors.id);

  return (
    <>
      <div className="pending-fields">
        {locked ? (
          hasCoordErrors && <PendingField wide label={label('coords')} error={coordErrors} />
        ) : (
          <PendingField wide label={label('coords')} error={coordErrors}>
            <div className="settings-field pending-coords">
              <input
                {...CODE_INPUT}
                className="settings-input"
                autoFocus={!values.owner}
                aria-label={label('owner')}
                aria-invalid={Boolean(errors.owner) || undefined}
                value={values.owner}
                onChange={(event) => setField('owner', event.target.value)}
                placeholder="rustdesk"
              />
              <span aria-hidden="true">/</span>
              <input
                {...CODE_INPUT}
                className="settings-input"
                aria-label={label('repo')}
                aria-invalid={Boolean(errors.repo) || undefined}
                value={values.repo}
                onChange={(event) => setField('repo', event.target.value)}
                placeholder="rustdesk"
              />
            </div>
          </PendingField>
        )}

        <PendingField wide label={label('release_repo')} error={error('release_repo')}>
          <PendingTextField
            label={label('release_repo')}
            value={values.release_repo ?? ''}
            onChange={(value) => setField('release_repo', value)}
            placeholder="owner/repo"
            invalid={Boolean(errors.release_repo)}
          />
        </PendingField>
        <PendingField label={label('name')} error={error('name')}>
          <PendingTextField
            label={label('name')}
            value={values.name}
            onChange={(value) => setField('name', value)}
            placeholder={t('pending.placeholders.name')}
            invalid={Boolean(errors.name)}
          />
        </PendingField>
        <PendingField label={label('category')} error={error('category')}>
          <SelectMenu
            block
            label={label('category')}
            value={values.category}
            options={OFFICIAL_CATEGORIES.map((id) => ({ value: id as string, label: t(`categories.cat_${id}_name`) }))}
            placeholder={values.category || t('pending.placeholders.category')}
            onChange={(value) => setField('category', value)}
            testId="pending-select-category"
          />
        </PendingField>

        <PendingField wide label={label('description')} error={error('description')}>
          <TextArea
            label={label('description')}
            value={values.description}
            onChange={(value) => setField('description', value)}
            placeholder={t('pending.placeholders.description')}
            invalid={Boolean(errors.description)}
          />
        </PendingField>

        <PendingField label={label('license')} error={error('license')}>
          <PendingTextField
            {...CODE_INPUT}
            label={label('license')}
            value={values.license}
            onChange={(value) => setField('license', value)}
            placeholder="MIT"
            invalid={Boolean(errors.license)}
          />
        </PendingField>
        <PendingField label={label('default_version')}>
          <PendingTextField
            {...CODE_INPUT}
            label={label('default_version')}
            value={values.default_version}
            onChange={(value) => setField('default_version', value)}
            placeholder="v0.1.0"
          />
        </PendingField>

        <PendingField wide label={label('homepage')} error={error('homepage')}>
          <PendingTextField
            {...CODE_INPUT}
            inputMode="url"
            label={label('homepage')}
            value={values.homepage}
            onChange={(value) => setField('homepage', value)}
            placeholder="https://example.com"
            invalid={Boolean(errors.homepage)}
          />
        </PendingField>
      </div>

      <PendingSection
        title={t('pending.sections.supplemental')}
        testId="pending-section-supplemental"
        open={sections.supplemental}
        onToggle={() => toggleSection('supplemental')}
      >
        <PendingField label={label('category_name')}>
          <PendingTextField
            label={label('category_name')}
            value={values.category_name}
            onChange={(value) => setField('category_name', value)}
            placeholder={t('pending.placeholders.category_name')}
          />
        </PendingField>
        <PendingField label={label('aliases')}>
          <PendingTextField
            label={label('aliases')}
            value={text.aliases}
            onChange={(value) => setTextField('aliases', value)}
            placeholder={t('pending.placeholders.csv')}
          />
        </PendingField>
        <PendingField wide label={label('icon')}>
          <PendingTextField
            {...CODE_INPUT}
            inputMode="url"
            label={label('icon')}
            value={values.icon}
            onChange={(value) => setField('icon', value)}
            placeholder="https://…"
          />
        </PendingField>
        <PendingField wide label={label('description_en')}>
          <TextArea
            label={label('description_en')}
            value={values.description_en}
            onChange={(value) => setField('description_en', value)}
            placeholder={t('pending.placeholders.description_en')}
          />
        </PendingField>
      </PendingSection>

      <PendingSection
        title={t('pending.sections.runtime')}
        testId="pending-section-runtime"
        open={sections.runtime}
        onToggle={() => toggleSection('runtime')}
      >
        <PendingField wide label={label('platforms')}>
          <PendingTextField
            {...CODE_INPUT}
            label={label('platforms')}
            value={text.platforms}
            onChange={(value) => setTextField('platforms', value)}
            placeholder="windows, linux"
          />
        </PendingField>
        <PendingField wide label={label('identifiers')} hint={t('pending.identifiers_hint')} error={error('identifiers')}>
          <TextArea
            {...CODE_INPUT}
            label={label('identifiers')}
            value={text.identifiers}
            invalid={Boolean(errors.identifiers)}
            onChange={(value) => setTextField('identifiers', value)}
            placeholder="windows=rustdesk.exe"
          />
        </PendingField>
      </PendingSection>
    </>
  );
};
