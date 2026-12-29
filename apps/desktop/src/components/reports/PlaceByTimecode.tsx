import { useState } from 'react';
import { cmdPickFolder } from '../../ipc/commands';
import { cmdLookForPacks, cmdPlacePacks, type PlacePlan } from '../../ipc/place';
import { cmdCancelWrapPack } from '../../ipc/rollDelivery';
import { isTauriRuntime } from '../../ipc/daemonClient';
import { useSlateStore } from '../../stores/slateStore';
import { useTakesStore } from '../../stores/takesStore';

const KEY = 'hw-key px-2.5 min-h-[36px] text-[11px] font-mono disabled:opacity-40';

function PlanList({ plan }: { plan: PlacePlan }) {
  const lost = plan.files.filter((f) => f.problem || f.takes === 0);
  return (
    <div className="flex flex-col gap-1 max-h-[30vh] overflow-y-auto">
      {plan.takes.map((t) => (
        <div key={t.filename} className="flex flex-wrap gap-x-3 bg-bg-inset border border-border-soft px-2 py-1">
          <span className="font-bold">{t.filename}</span>
          <span className="text-text-muted">{t.tc}</span>
          {t.problem ? (
            <span className="text-status-warn">{t.problem}</span>
          ) : t.packs.length === 0 ? (
            <span className="text-text-muted">no pack recorded meanwhile</span>
          ) : (
            t.packs.map(([name, percent], i) => (
              <span key={i} className={percent === 100 ? 'text-status-ok' : 'text-status-warn'}>
                {name}{percent < 100 && ` (${percent}% of the take)`}
              </span>
            ))
          )}
        </div>
      ))}
      {lost.length > 0 && <div className="text-text-secondary pt-1">FILES THAT ARE NOT USED</div>}
      {lost.map((f) => (
        <div key={f.name} className="px-2 text-text-secondary">
          {f.name} {f.tc} <span className={f.problem ? 'text-status-warn' : ''}>{f.problem ?? 'no take of this roll was rolling then'}</span>
        </div>
      ))}
    </div>
  );
}

/** Files of body packs and other recorders beside the takes they belong to, by their timecode. */
export function PlaceByTimecode() {
  const active = useSlateStore((s) => s.roll);
  const rolls = useTakesStore((s) => [...new Set(s.takes.map((t) => t.roll))].join('\n')).split('\n').filter(Boolean);
  const [chosen, setChosen] = useState<string | null>(null);
  const [folder, setFolder] = useState('');
  const [ahead, setAhead] = useState('0');
  const [oneFile, setOneFile] = useState(true);
  const [plan, setPlan] = useState<PlacePlan | null>(null);
  const [busy, setBusy] = useState<'look' | 'place' | null>(null);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  if (!isTauriRuntime() || rolls.length === 0) return null;
  const roll = chosen && rolls.includes(chosen) ? chosen : rolls.includes(active) ? active : rolls[0];
  const aheadMs = Number(ahead);
  const count = plan?.takes.filter((t) => t.packs.length > 0).length ?? 0;

  const run = async (what: 'look' | 'place', work: () => Promise<void>) => {
    setBusy(what);
    setSaid(null);
    try {
      await work();
    } catch (e) {
      setSaid({ ok: false, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(null);
    }
  };
  const look = (from: string) =>
    run('look', async () => setPlan(await cmdLookForPacks({ roll, folder: from, aheadMs })));
  const pick = () =>
    run('look', async () => {
      const picked = await cmdPickFolder('Folder with the files of the body packs');
      if (!picked) return;
      setFolder(picked);
      setPlan(null);
      setPlan(await cmdLookForPacks({ roll, folder: picked, aheadMs }));
    });
  const place = () =>
    run('place', async () => {
      const to = await cmdPickFolder('Where should the placed files go?');
      if (to) setSaid({ ok: true, text: (await cmdPlacePacks({ roll, folder, aheadMs }, oneFile, to)) ?? '' });
    });

  return (
    <section aria-label="Place by timecode" className="shrink-0 bg-bg-panel border border-border-hard px-2.5 py-1.5 flex flex-col gap-1.5 font-mono text-[11px]">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">PLACE BY TIMECODE: files of body packs beside the takes they belong to. The recordings stay as they are.</span>
        <label className="flex items-center gap-1.5">
          ROLL
          <select
            value={roll}
            disabled={busy !== null}
            onChange={(e) => {
              setChosen(e.target.value);
              setPlan(null);
            }}
            className="bg-bg-inset border border-border-hard min-h-[36px] px-1.5"
          >
            {rolls.map((r) => <option key={r}>{r}</option>)}
          </select>
        </label>
        <button type="button" disabled={busy !== null} onClick={() => void pick()} className={KEY}>
          FOLDER WITH PACK FILES…
        </button>
        {folder && (
          <>
            <span className="text-text-muted break-all">{folder}</span>
            <label className="flex items-center gap-1.5" title="If the packs were jammed badly: how much later their clock was than the cart's. Negative: earlier">
              PACK CLOCKS AHEAD BY
              <input
                type="number"
                step="1"
                value={ahead}
                disabled={busy !== null}
                onChange={(e) => {
                  setAhead(e.target.value);
                  setPlan(null);
                }}
                aria-label="Pack clocks ahead, milliseconds"
                className="w-[84px] bg-bg-inset border border-border-hard min-h-[36px] px-1.5"
              />
              MS
            </label>
            {!plan && (
              <button type="button" disabled={busy !== null || !Number.isFinite(aheadMs)} onClick={() => void look(folder)} className={KEY}>
                LOOK AGAIN
              </button>
            )}
          </>
        )}
      </div>
      {plan && <PlanList plan={plan} />}
      {plan && count > 0 && (
        <div className="flex flex-wrap items-center gap-2">
          <label className="flex items-center gap-1.5 min-h-[36px]">
            <input type="checkbox" checked={!oneFile} disabled={busy !== null} onChange={(e) => setOneFile(!e.target.checked)} />
            A FILE OF ITS OWN FOR EACH PACK
          </label>
          <button type="button" disabled={busy !== null} onClick={() => void place()} className={`${KEY} border-status-ok text-status-ok font-bold`}>
            PLACE {count === 1 ? '1 TAKE' : `${count} TAKES`}…
          </button>
        </div>
      )}
      {busy === 'look' && <span role="status" className="text-status-accent">LOOKING…</span>}
      {busy === 'place' && (
        <button type="button" onClick={() => void cmdCancelWrapPack()} className={`${KEY} self-start`}>
          CANCEL PLACING
        </button>
      )}
      {said?.text && (
        <span role="alert" className={`break-all ${said.ok ? 'text-status-ok' : 'text-status-warn'}`}>{said.text}</span>
      )}
    </section>
  );
}
