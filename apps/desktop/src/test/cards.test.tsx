import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CardsCard } from '../components/settings/CardsCard';
import { CardPills } from '../components/top-bar/CardPills';
import * as ipc from '../ipc/cards';
import type { CardInfo, Cards, CardSet } from '../ipc/cards';
import { useCardsStore } from '../stores/cardsStore';
import { useTransportStore } from '../stores/transportStore';

const card = (id: string, set: number | null): CardInfo => ({
  id, set, label: `L${id}`, at: `${id}:\\`, fileSystem: 'exFAT', freeGb: 50, totalGb: 64, minutesLeft: 125,
});
const none: CardSet = {
  state: 'NONE', card: null, now: null, onCard: 0, waiting: 0, outdated: 0, problems: [], live: false, speed: null, said: null,
};
const show = async (cards: Cards | null) => {
  vi.spyOn(ipc, 'cmdGetCards').mockResolvedValue(cards);
  await act(async () => void render(<><CardPills /><CardsCard /></>));
};
const key = (name: string) => screen.getByRole('button', { name });

describe('SD cards', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    useCardsStore.setState({ cards: null, refused: {} });
    useTransportStore.setState({ transport: 'idle' });
  });

  it('shows no pill to who uses no cards, and touches a card only when it is chosen', async () => {
    const order = vi.spyOn(ipc, 'cmdOrderCard').mockResolvedValue(null);
    await show({ found: [card('E', null)], sets: [none, none] });
    expect(screen.queryByTestId('card-pill-1')).toBeNull();
    expect(order).not.toHaveBeenCalled();
    fireEvent.click(key('USE AS CARD 2'));
    await waitFor(() => expect(order).toHaveBeenCalledWith(2, { do: 'use', id: 'E' }));
  });

  it('says what a set is doing, what is wrong, and what waits', async () => {
    const full: CardSet = { ...none, state: 'FULL', card: card('E', 1), onCard: 9, waiting: 1 };
    const out: CardSet = { ...none, waiting: 3, outdated: 1 };
    await show({ found: [card('E', 1)], sets: [full, out] });
    expect(screen.getByTestId('card-pill-1').textContent).toBe('SD1FULL');
    expect(screen.getByTestId('card-pill-2').textContent).toBe('SD23 WAIT');
    expect(screen.getByText('1 take wait for a card')).toBeTruthy();
    expect(screen.getByText(/1 take changed since/)).toBeTruthy();
    expect(screen.queryByText('USE AS CARD 1')).toBeNull();
  });

  it('formats only after the name of the card is typed, and not while a take rolls', async () => {
    const order = vi.spyOn(ipc, 'cmdOrderCard').mockResolvedValue(null);
    await show({ found: [card('E', 1)], sets: [{ ...none, state: 'READY', card: card('E', 1) }, none] });
    fireEvent.click(key('FORMAT…'));
    expect(key('FORMAT AS CARD 1')).toHaveProperty('disabled', true);
    fireEvent.change(screen.getByLabelText('Confirm format'), { target: { value: 'FORMAT LE' } });
    fireEvent.change(screen.getByLabelText('New card name'), { target: { value: 'DIT' } });
    act(() => useTransportStore.setState({ transport: 'recording' }));
    expect(screen.queryByLabelText('Confirm format')).toBeNull();
    act(() => useTransportStore.setState({ transport: 'idle' }));
    fireEvent.change(screen.getByLabelText('Confirm format'), { target: { value: 'FORMAT LE' } });
    fireEvent.click(key('FORMAT AS CARD 1'));
    await waitFor(() =>
      expect(order).toHaveBeenCalledWith(1, expect.objectContaining({ do: 'format', id: 'E', typed: 'FORMAT LE' })),
    );
  });

  it('copies while a take rolls only if it is switched on', async () => {
    const order = vi.spyOn(ipc, 'cmdOrderCard').mockResolvedValue(null);
    await show({ found: [card('E', 1)], sets: [{ ...none, state: 'READY', card: card('E', 1) }, none] });
    fireEvent.click(key('COPY WHILE IT ROLLS: OFF'));
    await waitFor(() => expect(order).toHaveBeenCalledWith(1, { do: 'live', on: true }));
  });

  it('ejects in spite of a problem only when asked again, and shows a refusal', async () => {
    const order = vi.spyOn(ipc, 'cmdOrderCard').mockRejectedValue('this card is not in the computer any more');
    const said = { ok: false, again: true, text: 'S001.WAV: left alone' };
    await show({ found: [card('E', 1)], sets: [{ ...none, state: 'READY', card: card('E', 1), said }, none] });
    expect(screen.getByRole('alert').textContent).toBe('S001.WAV: left alone');
    fireEvent.click(key('EJECT CARD 1 ANYWAY'));
    await waitFor(() => expect(order).toHaveBeenCalledWith(1, { do: 'eject', anyway: true }));
    await waitFor(() => expect(screen.getByRole('alert').textContent).toMatch(/not in the computer/));
  });
});
