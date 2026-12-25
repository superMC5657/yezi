// IPC serializes AppError as a string; keep the native draft error code stable.
export const DRAFT_ID_CONFLICT = 'draft-id-conflict:';

export function isDraftIdConflict(error: unknown): boolean {
  return (error instanceof Error ? error.message : String(error)).startsWith(DRAFT_ID_CONFLICT);
}

export const DRAFT_ALREADY_CATALOGED = 'draft-already-cataloged:';

export function isDraftAlreadyCataloged(error: unknown): boolean {
  return (error instanceof Error ? error.message : String(error)).startsWith(DRAFT_ALREADY_CATALOGED);
}
