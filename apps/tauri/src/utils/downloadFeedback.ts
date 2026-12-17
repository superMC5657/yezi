import type { CancellationStage } from '../types';

export const cancellationLabel = {
  download: 'toast.download_cancelled',
  authorization: 'toast.authorization_cancelled',
  installer: 'toast.install_cancelled',
} as const satisfies Record<CancellationStage, string>;
