import { useEffect } from 'react';
import { useCardsStore } from '../../stores/cardsStore';
import type { CardSet } from '../../ipc/cards';

const LOOK_EVERY_MS = 1500;
const LOW_MINUTES = 60;
const VERY_LOW_MINUTES = 15;

function words(s: CardSet): { text: string; color: string } {
  const min = s.card?.minutesLeft ?? 0;
  const left = `${Math.floor(min / 60)}h${String(min % 60).padStart(2, '0')}m`;
  if (s.state === 'FAULT') return { text: 'FAULT', color: 'border-status-rec text-status-rec' };
  if (s.state === 'FULL') return { text: 'FULL', color: 'border-status-rec text-status-rec' };
  if (!s.card) return { text: `${s.waiting} WAIT`, color: 'border-status-warn text-status-warn' };
  if (s.state === 'BUSY') return { text: 'COPYING', color: 'border-border-active text-border-active' };
  if (min < VERY_LOW_MINUTES) return { text: left, color: 'border-status-rec text-status-rec' };
  if (min < LOW_MINUTES || s.problems.length > 0) {
    return { text: s.problems.length > 0 ? 'CHECK' : left, color: 'border-status-warn text-status-warn' };
  }
  return { text: left, color: 'border-status-ok text-status-ok' };
}

/** One pill for each set of cards in use. Nothing for who uses none. */
export function CardPills() {
  const cards = useCardsStore((s) => s.cards);
  const look = useCardsStore((s) => s.look);
  useEffect(() => {
    void look();
    const timer = window.setInterval(() => void look(), LOOK_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [look]);

  return (
    <>
      {cards?.sets.map((s, i) => {
        if (!s.card && s.waiting === 0 && s.state !== 'FAULT') return null;
        const { text, color } = words(s);
        return (
          <div
            key={i}
            data-testid={`card-pill-${i + 1}`}
            className={`flex items-center gap-1.5 border px-2 py-0.5 bg-bg-inset font-mono text-[10px] tabular-nums ${color}`}
            title={
              s.card
                ? `Card ${i + 1}: ${s.card.label || 'no name'} • ${s.onCard} takes on it • ${s.card.freeGb} GB free`
                : `Card ${i + 1} is out • ${s.waiting} takes wait for a card`
            }
          >
            <span className="font-semibold">SD{i + 1}</span>
            <span>{text}</span>
          </div>
        );
      })}
    </>
  );
}
