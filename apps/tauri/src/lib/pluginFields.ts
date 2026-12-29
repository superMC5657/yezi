import type { Field } from '../services/api/plugins';

export function fieldKey(field: Field) {
  return field === 'latestVersion' ? 'latest_version' : field;
}
