import { describe, expect, it } from 'vitest';
import { BACKEND_BANNER_CODES } from '../ipc/backendBanners';

const rust = import.meta.glob('../../src-tauri/src/**/*.rs', { query: '?raw', import: 'default', eager: true }) as Record<
  string,
  string
>;

describe('warnings of the recorder', () => {
  it('every one of them goes from the screen when the recorder takes it back', () => {
    const raised = Object.values(rust).flatMap((text) =>
      [...text.matchAll(/const BANNER_\w+: &str = "(\w+)"/g)].map((m) => m[1]),
    );
    expect(raised.length).toBeGreaterThan(20);
    const known: readonly string[] = BACKEND_BANNER_CODES;
    expect(raised.filter((code) => !known.includes(code))).toEqual([]);
  });
});
