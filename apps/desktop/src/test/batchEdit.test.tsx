import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TakeBrowserTable } from '../components/takes/TakeBrowserTable';
import * as sync from '../ipc/backendSync';
import * as ipc from '../ipc/batchEdit';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { useSlateStore } from '../stores/slateStore';
import { useTakesStore } from '../stores/takesStore';
import { useTakeSelection } from '../stores/takeSelectionStore';

const base = createInitialSnapshot().takes[0];
const take = (id: string, scene: string, n: number, circled = false) => ({
  ...base,
  id,
  scene,
  take: n,
  circled,
  roll: 'S001',
  notes: '',
});
const key = (name: string | RegExp) => screen.getByRole('button', { name });
const tick = (name: string) => fireEvent.click(screen.getByRole('checkbox', { name }));

describe('change many takes at once', () => {
  beforeEach(() => {
    useTakesStore.setState({
      takes: [take('d', '2', 2), take('c', '2', 1, true), take('b', '1', 2), take('a', '1', 1)],
      searchQuery: '',
      allRollsScope: false,
    });
    useSlateStore.setState({ roll: 'S001' });
    useTakeSelection.getState().stop();
    vi.spyOn(ipc, 'cmdTrackNamesOf').mockResolvedValue(['BOOM', 'LAV 1']);
    vi.spyOn(sync, 'refreshFromBackend').mockResolvedValue(undefined as never);
  });
  afterEach(() => vi.restoreAllMocks());

  it('sends only what was filled in, for the chosen takes', async () => {
    const edit = vi.spyOn(ipc, 'cmdEditTakes').mockResolvedValue('2 takes changed');
    render(<TakeBrowserTable />);
    fireEvent.click(key('SELECT'));
    expect(key('EDIT 0 TAKES')).toBeDisabled();
    tick('Choose 1-1');
    tick('Choose 2-2');
    fireEvent.click(key('EDIT 2 TAKES'));
    const go = key('CHANGE 2 TAKES');
    expect(go).toBeDisabled();
    fireEvent.change(screen.getByLabelText('New scene'), { target: { value: ' 14A ' } });
    fireEvent.change(await screen.findByLabelText('New name of BOOM'), { target: { value: 'PLANT' } });
    fireEvent.click(go);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(edit).toHaveBeenCalledWith({
      takeIds: ['d', 'a'],
      scene: '14A',
      trackNames: [{ from: 'BOOM', to: 'PLANT' }],
    });
    expect(useTakeSelection.getState().selecting).toBe(false);
  });

  it('never changes a take that does not show', () => {
    render(<TakeBrowserTable />);
    fireEvent.click(key('SELECT'));
    fireEvent.click(key('ALL SHOWN'));
    expect(key('EDIT 4 TAKES')).toBeEnabled();
    fireEvent.click(key('★ CIRCLED'));
    expect(key('EDIT 1 TAKE')).toBeEnabled();
  });

  it('chooses with Ctrl and Shift, and a click on the row does not play', () => {
    const play = vi.spyOn(useTakesStore.getState(), 'startTakePlayback');
    render(<TakeBrowserTable />);
    const row = (n: number) => screen.getAllByRole('row')[n];
    fireEvent.click(row(1), { ctrlKey: true });
    fireEvent.click(row(3), { shiftKey: true });
    expect([...useTakeSelection.getState().chosen]).toEqual(['d', 'c', 'b']);
    fireEvent.click(row(2));
    expect([...useTakeSelection.getState().chosen]).toEqual(['d', 'b']);
    fireEvent.doubleClick(row(2));
    expect(play).not.toHaveBeenCalled();
  });

  it('a refusal stays on the screen with everything that was typed', async () => {
    vi.spyOn(ipc, 'cmdEditTakes').mockRejectedValue('the take list has changed');
    render(<TakeBrowserTable />);
    fireEvent.click(key('SELECT'));
    fireEvent.click(key('ALL SHOWN'));
    fireEvent.click(key('EDIT 4 TAKES'));
    fireEvent.change(screen.getByLabelText('New roll'), { target: { value: 'S002' } });
    fireEvent.click(key('CHANGE 4 TAKES'));
    expect(await screen.findByRole('alert')).toHaveTextContent('NOTHING CHANGED: the take list has');
    expect(screen.getByLabelText('New roll')).toHaveValue('S002');
    expect(key('CHANGE 4 TAKES')).toBeEnabled();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(useTakeSelection.getState().chosen.size).toBe(4);
  });

  it('says when two takes will have one name, and a take is never circled and false', async () => {
    const edit = vi.spyOn(ipc, 'cmdEditTakes').mockResolvedValue('ok');
    render(<TakeBrowserTable />);
    fireEvent.click(key('SELECT'));
    tick('Choose 1-1');
    fireEvent.click(key('EDIT 1 TAKE'));
    fireEvent.change(screen.getByLabelText('New scene'), { target: { value: '2' } });
    expect(screen.getByRole('status')).toHaveTextContent('More than one take will be 2 T01 on roll S001');
    const pick = (group: string, name: string) => {
      const radios = [...screen.getByRole('radiogroup', { name: group }).children];
      fireEvent.click(radios.find((r) => r.textContent === name) as Element);
    };
    pick('CIRCLED', 'ON');
    pick('FALSE', 'ON');
    pick('Notes', 'CLEAR');
    fireEvent.click(key('CHANGE 1 TAKE'));
    await waitFor(() => expect(edit).toHaveBeenCalled());
    expect(edit.mock.calls[0][0]).toEqual({
      takeIds: ['a'],
      scene: '2',
      notes: '',
      notesHow: 'replace',
      falseTake: true,
    });
  });
});
