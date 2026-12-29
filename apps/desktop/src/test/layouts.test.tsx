import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { LayoutsKey } from '../components/common/LayoutsKey';
import { TrackTable } from '../components/meters/TrackTable';
import { MixerView } from '../components/mixer/MixerView';
import { createInitialSnapshot } from '../ipc/virtualSim';
import { useLayoutStore } from '../stores/layoutStore';
import { useSavedLayouts } from '../stores/savedLayouts';
import { savedOrder, withView } from '../stores/trackView';
import { useTracksStore } from '../stores/tracksStore';

const seed = createInitialSnapshot().tracks;
const plain = seed.map((_, i) => i);

beforeEach(() => {
  window.localStorage.clear();
  useTracksStore.setState({ tracks: seed, displayOrder: plain, armedOnly: false });
  useSavedLayouts.setState({ list: [] });
  useLayoutStore.setState({ activeView: 'cart', meterOrientation: 'horizontal', rowDensity: 'normal' });
});
afterEach(cleanup);

const names = (box: HTMLElement) =>
  within(box).getAllByRole('textbox').map((i) => i.getAttribute('data-track-name-index'));

describe('Pinned tracks', () => {
  it('stand in a part of their own that does not scroll, and come first in the mixer', () => {
    render(<TrackTable />);
    expect(screen.queryByLabelText('Pinned Tracks')).toBeNull();
    const input = screen.getByLabelText('Track 6 Name');
    fireEvent.contextMenu(input);
    fireEvent.click(screen.getByRole('menuitem', { name: 'Pin Track to Top' }));
    expect(names(screen.getByLabelText('Pinned Tracks'))).toEqual(['5']);
    expect(names(screen.getByLabelText('Track Metering Bank'))).toHaveLength(seed.length);
    cleanup();
    render(<MixerView />);
    const first = screen.getAllByText(/./).find((e) => e.textContent === useTracksStore.getState().tracks[5].name);
    const other = screen.getAllByText(/./).find((e) => e.textContent === useTracksStore.getState().tracks[0].name);
    if (!first || !other) throw new Error('no strips');
    expect(first.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('are pinned after a restart, and go back to their place', () => {
    useTracksStore.getState().togglePin(5);
    expect(withView(seed).filter((t) => t.pinned).map((t) => t.index)).toEqual([5]);
    useTracksStore.getState().togglePin(5);
    expect(withView(seed).some((t) => t.pinned)).toBe(false);
    expect(useTracksStore.getState().displayOrder).toEqual(plain);
  });
});

describe('Saved layouts', () => {
  it('bring back the view, the sizes and the tracks, and change nothing else', () => {
    const tracks = useTracksStore.getState();
    tracks.togglePin(3);
    tracks.toggleHideTrack(7);
    tracks.reorderTrackDisplay(2, 0);
    const order = useTracksStore.getState().displayOrder;
    useLayoutStore.getState().setRowDensity('large');
    useLayoutStore.getState().setActiveView('mixer');
    render(<LayoutsKey />);
    fireEvent.click(screen.getByRole('button', { name: 'LAYOUTS' }));
    fireEvent.change(screen.getByLabelText('Layout name'), { target: { value: ' Van ' } });
    fireEvent.click(screen.getByRole('button', { name: 'SAVE' }));

    useTracksStore.setState({ tracks: seed.map((t) => ({ ...t, name: `New ${t.number}`, armed: true })), displayOrder: plain });
    useLayoutStore.getState().setRowDensity('compact');
    useLayoutStore.getState().setActiveView('cart');
    fireEvent.click(screen.getByRole('button', { name: 'Recall layout Van' }));

    const now = useTracksStore.getState();
    expect(now.displayOrder).toEqual(order);
    expect(savedOrder(seed.length)).toEqual(order);
    expect(now.tracks.filter((t) => t.pinned).map((t) => t.index)).toEqual([3]);
    expect(now.tracks.filter((t) => t.hidden).map((t) => t.index)).toEqual([7]);
    expect(now.tracks[0]).toMatchObject({ name: 'New 1', armed: true });
    expect(useLayoutStore.getState()).toMatchObject({ rowDensity: 'large', activeView: 'mixer', compactRows: false });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('with the same name are replaced, and can be deleted', () => {
    render(<LayoutsKey />);
    fireEvent.click(screen.getByRole('button', { name: 'LAYOUTS' }));
    const type = () => fireEvent.change(screen.getByLabelText('Layout name'), { target: { value: 'Van' } });
    type();
    fireEvent.click(screen.getByRole('button', { name: 'SAVE' }));
    useTracksStore.getState().togglePin(1);
    type();
    fireEvent.click(screen.getByRole('button', { name: 'REPLACE' }));
    expect(useSavedLayouts.getState().list).toMatchObject([{ name: 'Van', pinned: [1] }]);
    fireEvent.click(screen.getByRole('button', { name: 'Delete layout Van' }));
    expect(useSavedLayouts.getState().list).toEqual([]);
  });

  it('from a cart with another number of tracks keep the order that is there', () => {
    useSavedLayouts.getState().save('Big');
    useSavedLayouts.setState((s) => ({ list: s.list.map((l) => ({ ...l, order: [1, 0] })) }));
    useSavedLayouts.getState().recall('Big');
    expect(useTracksStore.getState().displayOrder).toEqual(plain);
  });
});
