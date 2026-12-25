import { afterEach, beforeEach, expect, it, vi } from 'vitest';

type News = { payload: { from: string; rev: number; items: Record<string, string> } };
const { invoke, heard } = vi.hoisted(() => ({
  invoke: vi.fn(),
  heard: { tell: undefined as ((e: News) => void) | undefined },
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (_: string, tell: (e: News) => void) => ((heard.tell = tell), () => undefined),
}));

const MARKS = 'resonate.sides.markup.v1';

beforeEach(() => {
  window.__TAURI_INTERNALS__ = {};
  vi.resetModules();
  invoke.mockImplementation(async (cmd: string) =>
    cmd === 'get_window_items' ? { rev: 2, items: { [MARKS]: '{"a":[1]}' }, firstTime: false } : true,
  );
});
afterEach(() => delete window.__TAURI_INTERNALS__);

it('pen marks of the other window arrive, instead of being written over', async () => {
  const kept = await import('../stores/kept');
  await kept.loadKept();
  const { loadSidesMarkup, onSidesMarkup, saveSidesMarkup } = await import('../stores/sidesPrefs');
  const told = vi.fn();
  const stop = onSidesMarkup(told);
  const news = (value: string, rev = 2) => heard.tell?.({ payload: { from: 'pop-out', rev, items: { [MARKS]: value } } });

  news('{"a":[1],"b":[2]}');
  expect(told).toHaveBeenCalledTimes(1);
  expect(loadSidesMarkup()).toEqual({ a: [1], b: [2] });

  // Another show's, or older than what was just drawn here: not taken.
  news('{}', 1);
  saveSidesMarkup({ a: [1], b: [2, 3] });
  news('{"a":[]}');
  expect(loadSidesMarkup()).toEqual({ a: [1], b: [2, 3] });

  kept.flushKept();
  const sent = invoke.mock.calls.filter(([c]) => c === 'keep_window_items').map(([, a]) => a);
  expect(sent).toHaveLength(1);
  heard.tell?.({ payload: { ...sent[0], items: { [MARKS]: '{}' } } });
  expect(loadSidesMarkup()).toEqual({ a: [1], b: [2, 3] });
  stop();
});
