import type { TFunction } from 'i18next';

export interface CheckReport<T> {
  items: T[];
  unconfirmed: number;
  rate_limited: boolean;
}

export function checkWarning(report: CheckReport<unknown>, t: TFunction): string | undefined {
  if (!report.unconfirmed) return;
  return t(report.rate_limited ? 'toast.check_limited' : 'toast.check_partial', {
    count: report.unconfirmed,
  });
}
