import { afterEach, describe, expect, it, vi } from 'vitest';
import { loadPdfIntoStore } from '../ipc/sidesSession';
import { useIntelligenceStore } from '../stores/intelligenceStore';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

describe('the saved PDF', () => {
  afterEach(() => useIntelligenceStore.setState({ sidesPdf: null, callSheetPdf: null, showPdf: false }));

  it.each([['an empty list', []], ['empty bytes', new ArrayBuffer(0)]])('is none when nothing is saved (%s)', async (_, reply) => {
    invoke.mockResolvedValue(reply);
    await loadPdfIntoStore();
    const s = useIntelligenceStore.getState();
    expect([s.sidesPdf, s.callSheetPdf, s.showPdf]).toEqual([null, null, false]);
  });

  it('opens what is saved', async () => {
    invoke.mockImplementation(async (_: string, a: { callSheet: boolean }) => (a.callSheet ? [] : new Uint8Array([1, 2]).buffer));
    await loadPdfIntoStore();
    const s = useIntelligenceStore.getState();
    expect([s.sidesPdf?.length, s.callSheetPdf, s.showPdf]).toEqual([2, null, true]);
  });
});
