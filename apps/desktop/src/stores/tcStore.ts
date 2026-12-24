import { create } from 'zustand';
import { cmdSetAutoRoll, cmdSetTcConfig, cmdTcAction } from '../ipc/commands';
import type { AutoRollPhase, FullStateSnapshot, TcAction, TcMode, UbitsConfig } from '../ipc/types';

interface TcStoreState {
  panelOpen: boolean;
  mode: TcMode;
  ubits: UbitsConfig;
  /** Badge text from the backend (`TC LOCKED`, `LTC LOST`, ...); empty in the browser demo. */
  status: string;
  /** User bits being stamped right now, e.g. `12 22 26 00`. */
  userBits: string;
  autoRoll: AutoRollPhase;
  error: string | null;
  setPanelOpen: (open: boolean) => void;
  configure: (patch: { mode?: TcMode; ubits?: Partial<UbitsConfig> }) => Promise<boolean>;
  act: (action: TcAction) => Promise<boolean>;
  setAutoRoll: (on: boolean) => Promise<boolean>;
}

export const DEFAULT_UBITS: UbitsConfig = {
  source: 'auto',
  dateFormat: 'mmddyy',
  dateSuffix: '00',
  custom: '00000000',
};

/** The timecode fields of a backend snapshot. */
export function tcFields(snap: FullStateSnapshot) {
  const cur = useTcStore.getState();
  return {
    mode: snap.tcMode ?? cur.mode,
    ubits: snap.ubitsConfig ?? cur.ubits,
    status: snap.tcStatus ?? cur.status,
    userBits: snap.userBits ?? cur.userBits,
    autoRoll: snap.autoRoll ?? cur.autoRoll,
  };
}

export const useTcStore = create<TcStoreState>((set, get) => {
  const run = async (call: () => Promise<FullStateSnapshot | null>): Promise<boolean> => {
    try {
      const snap = await call();
      set({ error: null, ...(snap ? tcFields(snap) : {}) });
      return true;
    } catch (err) {
      set({ error: String(err) });
      return false;
    }
  };
  return {
    panelOpen: false,
    mode: 'follow_ltc',
    ubits: DEFAULT_UBITS,
    status: '',
    userBits: '',
    autoRoll: 'off',
    error: null,
    setPanelOpen: (panelOpen) => set({ panelOpen, error: null }),
    configure: (patch) => {
      const mode = patch.mode ?? get().mode;
      const ubits = { ...get().ubits, ...patch.ubits };
      return run(() => cmdSetTcConfig(mode, ubits));
    },
    act: (action) => run(() => cmdTcAction(action)),
    setAutoRoll: (on) => run(() => cmdSetAutoRoll(on)),
  };
});
