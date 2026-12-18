import { initializeI18n } from '../i18n';
import zhCN from '../../../../assets/locales/zh-CN.json';
import enUS from '../../../../assets/locales/en-US.json';

await initializeI18n('zh-CN', {
  'zh-CN': { translation: zhCN },
  'en-US': { translation: enUS },
});
