import type { Api, ApiError } from './api';

export const inTauri = '__TAURI_INTERNALS__' in window;

// Two chunks: the demonstration never loads in the application.
export const api: Api = inTauri
  ? (await import('./tauri')).tauriApi
  : (await import('./demo')).demoApi;

/** A rejection that is not an `ApiError` is a defect: still shown, never lost. */
export function toApiError(e: unknown): ApiError {
  if (typeof e === 'object' && e !== null && 'code' in e && 'detail' in e) return e as ApiError;
  return { code: 'io', detail: e instanceof Error ? e.message : String(e), path: null };
}
