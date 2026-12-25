import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

const TEMPLATES = 'resonate.trackTemplates.v1';
const OFF = { on: false, restartDue: false, onThisComputer: false, folder: '/drive/.resonate/config' };

beforeEach(() => {
  window.__TAURI_INTERNALS__ = {};
  window.localStorage.clear();
  invoke.mockReset();
  vi.resetModules();
});
afterEach(() => {
  cleanup();
  delete window.__TAURI_INTERNALS__;
  vi.restoreAllMocks();
});

const answer = (items: unknown) =>
  invoke.mockImplementation(async (cmd: string) => (cmd === 'get_window_items' ? items : true));
const sent = () => invoke.mock.calls.filter(([cmd]) => cmd === 'keep_window_items').map(([, args]) => args);

it('in the app the window itself keeps nothing, the recorder does', async () => {
  answer({ rev: 3, items: { [TEMPLATES]: '[{"name":"Show","trackNames":["LEAD"]}]' }, firstTime: false });
  await (await import('../stores/kept')).loadKept();
  const { loadTemplates, persistTemplates } = await import('../stores/trackTemplates');
  expect(loadTemplates([]).map((t) => t.name)).toContain('Show');
  persistTemplates([{ name: 'New', trackNames: ['SECOND LEAD'] }]);
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(sent()[0]).toMatchObject({ rev: 3, items: { [TEMPLATES]: expect.stringContaining('SECOND LEAD') } });
  expect(window.localStorage.length).toBe(0);
});

it('what an older version left in the window is taken over once', async () => {
  window.localStorage.setItem(TEMPLATES, '[{"name":"Old","trackNames":["X"]}]');
  window.localStorage.setItem('someone.else', '1');
  answer({ rev: 0, items: {}, firstTime: true });
  await (await import('../stores/kept')).loadKept();
  expect((await import('../stores/trackTemplates')).loadTemplates([]).map((t) => t.name)).toContain('Old');
  expect(sent()).toMatchObject([{ rev: 0, items: { [TEMPLATES]: expect.stringContaining('Old') } }]);
});

it('a screen that never got its settings does not write its defaults over them', async () => {
  vi.useFakeTimers();
  invoke.mockRejectedValue('not yet');
  const kept = await import('../stores/kept');
  const loading = kept.loadKept();
  await vi.advanceTimersByTimeAsync(11_000);
  await loading;
  vi.useRealTimers();
  expect(kept.readKept(TEMPLATES)).toBeNull();
  kept.keep(TEMPLATES, '[]');
  kept.flushKept();
  // The recorder refuses a rev it never gave out.
  expect(sent().every((a) => a.rev === -1)).toBe(true);
});

it('the key shows what the recorder says, and why it did not change', async () => {
  const { StrictNdaKey } = await import('../components/settings/StrictNdaKey');
  window.localStorage.setItem(TEMPLATES, '[]');
  let refuse = true;
  invoke.mockImplementation(async (cmd: string, args?: { on: boolean }) => {
    if (cmd === 'get_strict_nda') return OFF;
    if (cmd !== 'set_strict_nda') return true;
    if (refuse) throw '/drive is not connected';
    return { ...OFF, on: args?.on, restartDue: true, onThisComputer: true };
  });
  render(<StrictNdaKey />);
  const key = await screen.findByRole('button', { name: 'STRICT NDA MODE: OFF' });
  await waitFor(() => expect(key).toBeEnabled());
  fireEvent.click(key);
  expect(await screen.findByRole('alert')).toHaveTextContent('NOT CHANGED: /drive is not connected');
  expect(key).toHaveTextContent('OFF');
  expect(window.localStorage.getItem(TEMPLATES)).toBe('[]');
  refuse = false;
  fireEvent.click(key);
  await waitFor(() => expect(key).toHaveTextContent('STRICT NDA MODE: ON'));
  expect(screen.getByText(/RESTART THE APP ONCE/)).toBeInTheDocument();
  expect(screen.getByText(/ON THIS COMPUTER/)).toBeInTheDocument();
  expect(window.localStorage.getItem(TEMPLATES)).toBeNull();
});
