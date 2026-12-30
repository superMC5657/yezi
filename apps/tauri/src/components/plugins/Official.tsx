import { BadgeCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export function Official() {
  const { t } = useTranslation();
  return <span className="plugin-official"><BadgeCheck size={14} strokeWidth={1.7} aria-hidden />{t('plugins.official')}</span>;
}
