import React from 'react';

interface DownloadProgressBarProps {
  downloaded: number;
  total: number;
  transferComplete: boolean;
  label: string;
  style?: React.CSSProperties;
}

/** 仅表示文件传输进度。总量未知时保留空轨道，由旁边的状态文字说明进展。 */
export function DownloadProgressBar({ downloaded, total, transferComplete, label, style }: DownloadProgressBarProps) {
  const percent = transferComplete ? 100 : total > 0 ? Math.min(100, Math.max(0, downloaded / total * 100)) : undefined;
  return (
    <div
      className="install-progress-bar-container"
      style={style}
      role="progressbar"
      aria-label={label}
      aria-valuenow={percent}
    >
      <div className="install-progress-bar" style={{ width: `${percent ?? 0}%` }} />
    </div>
  );
}
