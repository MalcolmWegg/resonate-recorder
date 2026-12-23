import { beforeEach, describe, expect, it, vi } from 'vitest';
import { guardDesktopBridge } from '../ipc/bridgeGuard';

const at = (hostname: string) => ({ hostname, protocol: 'http:', reload: vi.fn() });

describe('desktop bridge guard', () => {
  beforeEach(() => sessionStorage.clear());

  it('reloads the packaged app once, then reports the problem instead of showing demo data', () => {
    const loc = at('tauri.localhost');
    expect(guardDesktopBridge(loc, false)).toBe('Starting…');
    expect(loc.reload).toHaveBeenCalledTimes(1);
    expect(guardDesktopBridge(loc, false)).toMatch(/could not connect/);
    expect(loc.reload).toHaveBeenCalledTimes(1);
  });

  it('leaves a healthy app and the browser demo alone', () => {
    for (const [host, bridge] of [['tauri.localhost', true], ['localhost', false]] as const) {
      const loc = at(host);
      expect(guardDesktopBridge(loc, bridge)).toBeNull();
      expect(loc.reload).not.toHaveBeenCalled();
    }
  });
});
