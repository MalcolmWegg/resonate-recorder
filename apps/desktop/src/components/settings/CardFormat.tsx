import { useState } from 'react';
import { formatPassword } from '../../ipc/cards';
import type { CardInfo } from '../../ipc/cards';
import { useCardsStore } from '../../stores/cardsStore';

/** Asks for the card's name before everything on it is deleted. */
export function CardFormat({ set, card, onClose }: { set: number; card: CardInfo; onClose: () => void }) {
  const order = useCardsStore((s) => s.order);
  const [name, setName] = useState(`CARD_${set}`);
  const [typed, setTyped] = useState('');
  const want = formatPassword(card.label);
  return (
    <div className="border border-status-rec p-2 flex flex-col gap-2" role="group" aria-label={`Format ${card.label || 'card'}`}>
      <div className="text-status-rec font-bold">
        FORMAT DELETES EVERYTHING ON {card.label || 'THE CARD WITHOUT A NAME'} ({card.at}, {card.totalGb} GB)
      </div>
      <label className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">New name</span>
        <input
          value={name}
          maxLength={11}
          onChange={(e) => setName(e.target.value)}
          aria-label="New card name"
          className="bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
        />
      </label>
      <label className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">
          Type <span className="font-bold text-text-primary">{want}</span>
        </span>
        <input
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          aria-label="Confirm format"
          className="bg-bg-inset border border-border-hard px-2 py-1.5 text-text-primary"
        />
      </label>
      <div className="flex gap-2">
        <button
          type="button"
          disabled={typed.trim() !== want}
          onClick={() => {
            void order(set, { do: 'format', id: card.id, name, typed });
            onClose();
          }}
          className="hw-key px-3 min-h-[36px] border-status-rec text-status-rec font-bold disabled:opacity-40"
        >
          FORMAT AS CARD {set}
        </button>
        <button type="button" onClick={onClose} className="hw-key px-3 min-h-[36px]">
          KEEP IT AS IT IS
        </button>
      </div>
    </div>
  );
}
