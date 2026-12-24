import { beforeEach, describe, expect, it, vi } from 'vitest';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import { saveSidesPdf } from '../ipc/sidesSession';
import { useIntelligenceStore } from '../stores/intelligenceStore';
import { useTransportStore } from '../stores/transportStore';

const store = () => useIntelligenceStore.getState();

describe('script import in the desktop app', () => {
  beforeEach(() => {
    window.__TAURI_INTERNALS__ = {};
    invokeMock.mockReset();
    useTransportStore.setState({ banners: [] });
  });

  it('says why a script was refused and keeps the one that is loaded', async () => {
    const before = store().sidesDoc;
    invokeMock.mockRejectedValue('parser error: broken FDX');
    await expect(store().importSidesContent('Day 4.fdx', '<?xml INT. TRUCK - DAY', 'fdx')).rejects.toThrow('broken FDX');
    expect(store().sidesDoc).toBe(before);
  });

  it('does not swap a loaded script for an empty one', async () => {
    const before = store().sidesDoc;
    invokeMock.mockResolvedValue({ title: 'x', revision_color: 'White', two_up_detected: false, watermarks_stripped: 0, raw_pdf_available: false, scenes: [] });
    await expect(store().importSidesContent('notes.txt', 'hello', 'text')).rejects.toThrow('no scenes');
    expect(store().sidesDoc).toBe(before);
  });

  it('tells the operator when the script could not be saved', async () => {
    invokeMock.mockRejectedValue('disk full');
    saveSidesPdf(new Uint8Array([1]));
    await vi.waitFor(() => expect(useTransportStore.getState().banners[0]?.message).toContain('disk full'));
  });
});
