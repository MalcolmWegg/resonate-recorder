/**
 * Demo data is for `npm run dev` in a plain browser and for tests. A shipped build never has
 * it: the check is constant there, so the bundler drops the data as well.
 */
export function isDemo(): boolean {
  return import.meta.env.PROD ? false : !('__TAURI_INTERNALS__' in window);
}
