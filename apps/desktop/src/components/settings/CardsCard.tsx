import { useState } from 'react';
import type { CardInfo, CardOrder, CardSet } from '../../ipc/cards';
import { useCardsStore } from '../../stores/cardsStore';
import { useTransportStore } from '../../stores/transportStore';
import { CardFormat } from './CardFormat';

const KEY = 'hw-key px-2.5 min-h-[36px] text-[11px] disabled:opacity-40';
const named = (c: CardInfo) => c.label || 'NO NAME';
const takes = (n: number) => (n === 1 ? '1 take' : `${n} takes`);

function SetRow({ n, s, rolling, onFormat }: { n: number; s: CardSet; rolling: boolean; onFormat: (card: CardInfo) => void }) {
  const send = useCardsStore((st) => st.order);
  const refused = useCardsStore((st) => st.refused[n]);
  const order = (o: CardOrder) => void send(n, o);
  const color =
    s.state === 'FAULT' || s.state === 'FULL'
      ? 'text-status-rec'
      : s.state === 'READY'
        ? 'text-status-ok'
        : 'text-text-secondary';
  return (
    <section aria-label={`Card ${n}`} className="bg-bg-inset border border-border-soft p-2 flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="font-bold">CARD {n}</span>
        <span className={`font-bold ${color}`}>{s.card ? s.state : s.state === 'FAULT' ? 'FAULT' : 'NO CARD IN'}</span>
        {s.card && (
          <span className="text-text-secondary">
            {named(s.card)} • {s.card.at} • {s.card.freeGb} of {s.card.totalGb} GB free • {takes(s.onCard)} on it
          </span>
        )}
        {s.waiting > 0 && <span className="text-status-warn">{takes(s.waiting)} wait for a card</span>}
        {s.outdated > 0 && (
          <span className="text-status-warn">{takes(s.outdated)} changed since an earlier card was taken out</span>
        )}
      </div>
      {s.now && <div role="status" className="text-border-active">{s.now}</div>}
      {s.problems.map((p) => (
        <div key={p} className="text-status-warn">{p}</div>
      ))}
      {(refused || s.said) && (
        <div role="alert" className={!refused && s.said?.ok ? 'text-status-ok' : 'text-status-warn'}>
          {refused || s.said?.text}
        </div>
      )}
      {s.card && (
        <div className="flex flex-wrap gap-1.5">
          <button type="button" className={`${KEY} border-status-ok text-status-ok font-bold`} onClick={() => order({ do: 'eject', anyway: false })}>
            SAFE EJECT CARD {n}
          </button>
          {s.said?.again && (
            <button type="button" className={`${KEY} border-status-warn text-status-warn`} onClick={() => order({ do: 'eject', anyway: true })}>
              EJECT CARD {n} ANYWAY
            </button>
          )}
          <button
            type="button"
            aria-pressed={s.live}
            className={`${KEY} ${s.live ? 'border-border-active text-border-active' : ''}`}
            onClick={() => order({ do: 'live', on: !s.live })}
            title="The card gets the sound a second or two after the recording drive. It is read back after the take"
          >
            COPY WHILE IT ROLLS: {s.live ? 'ON' : 'OFF'}
          </button>
          <button type="button" className={KEY} onClick={() => order({ do: 'copyAll' })} title="Also takes that are on an earlier card">
            COPY ALL TAKES
          </button>
          {(s.state === 'FAULT' || s.problems.length > 0) && (
            <button type="button" className={KEY} onClick={() => order({ do: 'again' })}>TRY AGAIN</button>
          )}
          <button type="button" className={KEY} disabled={rolling} onClick={() => order({ do: 'speed' })}>SPEED TEST</button>
          <button type="button" className={KEY} disabled={rolling} onClick={() => order({ do: 'fullTest' })} title="Finds cards that are smaller than they say. Only for an empty card, takes long">
            FULL CARD TEST
          </button>
          <button type="button" className={`${KEY} text-status-rec`} disabled={rolling} onClick={() => s.card && onFormat(s.card)}>FORMAT…</button>
          <button type="button" className={KEY} onClick={() => order({ do: 'forget' })} title="Nothing on the card is changed">
            STOP USING IT
          </button>
        </div>
      )}
    </section>
  );
}

/** Copies on SD cards after each take: one set for the DIT, one to keep. */
export function CardsCard() {
  const cards = useCardsStore((s) => s.cards);
  const send = useCardsStore((s) => s.order);
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const [format, setFormat] = useState<{ set: number; card: CardInfo } | null>(null);
  if (!cards) return null;
  const free = cards.found.filter((c) => c.set === null);
  const asked = format && cards.found.some((c) => c.id === format.card.id) && !rolling ? format : null;
  return (
    <div className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2 font-mono text-xs">
      <div className="font-bold text-border-active uppercase">SD CARDS (A COPY AFTER EACH TAKE, READ BACK)</div>
      {cards.sets.map((s, i) => (
        <SetRow key={i} n={i + 1} s={s} rolling={rolling} onFormat={(card) => setFormat({ set: i + 1, card })} />
      ))}
      {asked && (
        <CardFormat key={asked.card.id} set={asked.set} card={asked.card} onClose={() => setFormat(null)} />
      )}
      {free.map((c) => (
        <div key={c.id} className="flex flex-wrap items-center gap-2 border border-border-soft p-2">
          <span className="text-text-secondary">
            {named(c)} • {c.at} • {c.freeGb} of {c.totalGb} GB free{c.fileSystem && ` • ${c.fileSystem}`}
          </span>
          {[1, 2].map((n) => (
            <button key={n} type="button" className={KEY} onClick={() => void send(n, { do: 'use', id: c.id })}>
              USE AS CARD {n}
            </button>
          ))}
          {[1, 2].map((n) => (
            <button key={n} type="button" disabled={rolling} className={`${KEY} text-status-rec`} onClick={() => setFormat({ set: n, card: c })}>
              FORMAT AS CARD {n}…
            </button>
          ))}
        </div>
      ))}
      {free.length === 0 && cards.sets.every((s) => !s.card) && (
        <div className="text-text-muted">Put in a card or a USB drive. It is not touched until you choose it here.</div>
      )}
    </div>
  );
}
