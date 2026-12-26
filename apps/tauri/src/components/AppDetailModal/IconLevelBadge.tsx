import { hasTauriBridge } from '../../services/tauriRuntime';
import React from 'react';
import { RefreshCw } from 'lucide-react';

/** 图标档位名经 i18n 键翻译（Header 持 t 上下文处取值），档位超出 1-5 时回落 L{n}。 */
type IconLevelNameKey =
  | 'detail.icon_level_1'
  | 'detail.icon_level_2'
  | 'detail.icon_level_3'
  | 'detail.icon_level_4'
  | 'detail.icon_level_5';

export const ICON_LEVEL_NAME_KEYS: Partial<Record<number, IconLevelNameKey>> = {
  1: 'detail.icon_level_1',
  2: 'detail.icon_level_2',
  3: 'detail.icon_level_3',
  4: 'detail.icon_level_4',
  5: 'detail.icon_level_5',
};

interface IconLevelBadgeProps {
  isCataloged: boolean;
  isCyclingIcon: boolean;
  nextLevelTitle: string;
  onCycleIcon: (e: React.MouseEvent) => void;
  /** 图标轮换口径是否就绪，就绪前不渲染以避免加载期闪出按钮。 */
  isCycleReady: boolean;
}

export const IconLevelBadge: React.FC<IconLevelBadgeProps> = ({
  isCataloged,
  isCyclingIcon,
  nextLevelTitle,
  onCycleIcon,
  isCycleReady,
}) => {
  const isTauri = hasTauriBridge();
  // 仅未收录保留切换入口：收录（isCataloged）彻底不渲染；
  // 口径未就绪（loading/兜底态）亦不渲染，防闪出。
  if (!isTauri || isCataloged || !isCycleReady) {
    return null;
  }

  return (
    <button
      type="button"
      className={`modal-icon-cycle-btn${isCyclingIcon ? ' is-cycling' : ''}`}
      onClick={onCycleIcon}
      disabled={isCyclingIcon}
      title={nextLevelTitle}
      aria-label={nextLevelTitle}
      aria-busy={isCyclingIcon || undefined}
    >
      <RefreshCw
        size={11}
        strokeWidth={1.5}
        className={isCyclingIcon ? 'icon-spin' : ''}
      />
    </button>
  );
};
