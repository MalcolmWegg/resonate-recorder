import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import { useTransportStore } from './transportStore';

/** Banner code: a change to the outputs was refused. */
const OUTPUT_REFUSED = 'OUTPUTS';

export interface OutputDeviceDto {
  id: string;
  name: string;
  channels: number;
  sampleRate: number;
  isDefault: boolean;
  backend: string;
}

export interface OutputRouteDto {
  busIndex: number;
  busId: string;
  busLabel: string;
  physicalChannel: number; // 1..=16, 0 = unpatched
}

export interface TrackMixSendDto {
  index: number;
  faderDb: number;
  pan: number; // -1..1
  /** The IFB feeds leave the strip before the fader. Recorded tracks are raw either way. */
  ifbPre: boolean;
  sendMix: boolean;
  sendIfb1: boolean;
  sendIfb2: boolean;
  mute: boolean;
}

/** The mixer's own mic (Q62): SLATE = everyone, private_line = IFB 2 (boom op) alone. */
export type TalkKeyId = 'slate' | 'private_line';

export interface OutputMatrixStateDto {
  enabled: boolean;
  /** Only LTC OUT is running: it came back by itself after a restart, the rest is off. */
  ltcOnly: boolean;
  liveStreamActive: boolean;
  selectedDeviceId: string | null;
  selectedDeviceName: string;
  sampleRate: number;
  outputChannels: number;
  busRoutes: OutputRouteDto[];
  trackSends: TrackMixSendDto[];
  /** Hardware input of the talkback mic (0-based), null = none. */
  talkbackInput: number | null;
  slateActive: boolean;
  privateLineActive: boolean;
  ltcOutEnabled: boolean;
  thumperOutEnabled: boolean;
  /** SLATE is recorded on all armed tracks, not only heard. */
  slateOnTracks: boolean;
  masterMixDb: number;
  statusMessage: string;
}

const DEFAULT_ROUTES: OutputRouteDto[] = [
  { busIndex: 0, busId: 'hp_l', busLabel: 'HP L (Monitor)', physicalChannel: 1 },
  { busIndex: 1, busId: 'hp_r', busLabel: 'HP R (Monitor)', physicalChannel: 2 },
  { busIndex: 2, busId: 'mix_l', busLabel: 'MIX L (Master)', physicalChannel: 3 },
  { busIndex: 3, busId: 'mix_r', busLabel: 'MIX R (Master)', physicalChannel: 4 },
  { busIndex: 4, busId: 'ifb_1', busLabel: 'IFB 1 (Director)', physicalChannel: 5 },
  { busIndex: 5, busId: 'ifb_2', busLabel: 'IFB 2 (Boom Op)', physicalChannel: 6 },
  { busIndex: 6, busId: 'thumper', busLabel: 'THUMPER / CLICK', physicalChannel: 7 },
  { busIndex: 7, busId: 'ltc_out', busLabel: 'LTC OUT (SMPTE)', physicalChannel: 8 },
];

function buildDefaultSends(count = 16): TrackMixSendDto[] {
  return Array.from({ length: count }, (_, index) => ({
    index,
    faderDb: 0,
    pan: index === 0 ? -1 : index === 1 ? 1 : 0,
    ifbPre: false,
    sendMix: true,
    sendIfb1: index < 2,
    sendIfb2: index >= 2 && index < 6,
    mute: false,
  }));
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

interface OutputMatrixStore {
  matrix: OutputMatrixStateDto;
  devices: OutputDeviceDto[];
  /** Picked on this screen, but not opened yet: the recorder does not know it. */
  pickedDeviceId: string | null;
  pickDevice: (id: string) => void;
  refresh: () => Promise<void>;
  /** Read what the recorder is really doing, without looking for devices. */
  sync: () => Promise<void>;
  setEnabled: (enabled: boolean, deviceId?: string | null) => Promise<void>;
  setBusRoute: (busIndex: number, physicalChannel: number) => Promise<void>;
  /** Open or close the mic; rejects with the reason when it is refused. */
  setTalk: (key: TalkKeyId, active: boolean) => Promise<void>;
  /** Choose the talkback mic (null = none); rejects with the reason when it is refused. */
  setTalkbackInput: (input: number | null) => Promise<void>;
  patchOptions: (patch: {
    ltcOutEnabled?: boolean;
    thumperOutEnabled?: boolean;
    slateOnTracks?: boolean;
    masterMixDb?: number;
  }) => Promise<void>;
  patchTrackSend: (patch: {
    index: number;
    faderDb?: number;
    pan?: number;
    ifbPre?: boolean;
    sendMix?: boolean;
    sendIfb1?: boolean;
    sendIfb2?: boolean;
    mute?: boolean;
  }) => Promise<void>;
}

/** The output HW OUT has open, or opens next. Nothing chosen = the system default. */
export function chosenDeviceId({ matrix, pickedDeviceId, devices }: OutputMatrixStore): string | undefined {
  const next = matrix.enabled ? null : pickedDeviceId;
  return next ?? matrix.selectedDeviceId ?? devices.find((d) => d.isDefault)?.id;
}

export const useOutputMatrixStore = create<OutputMatrixStore>((set, get) => ({
  pickedDeviceId: null,
  pickDevice: (pickedDeviceId) => set({ pickedDeviceId }),
  matrix: {
    enabled: false,
    ltcOnly: false,
    liveStreamActive: false,
    selectedDeviceId: null,
    selectedDeviceName: 'OFF (Safe Boot)',
    sampleRate: 48000,
    outputChannels: 16,
    busRoutes: DEFAULT_ROUTES,
    trackSends: buildDefaultSends(16),
    talkbackInput: null,
    slateActive: false,
    privateLineActive: false,
    ltcOutEnabled: false,
    thumperOutEnabled: false,
    slateOnTracks: false,
    masterMixDb: 0,
    statusMessage: 'Hardware outputs OFF (safe boot — click HW OUT to enable)',
  },
  devices: [
    {
      id: 'out:Default System Output',
      name: 'Default System Output (Virtual / Host)',
      channels: 16,
      sampleRate: 48000,
      isDefault: true,
      backend: 'System',
    },
  ],

  refresh: async () => {
    if (!isTauriRuntime()) return;
    try {
      const [matrix, devices] = await Promise.all([
        invoke<OutputMatrixStateDto>('get_output_matrix_state'),
        invoke<OutputDeviceDto[]>('list_output_devices'),
      ]);
      set({ matrix, devices: devices.length > 0 ? devices : get().devices });
    } catch {
      // Fallback to local state when headless
    }
  },

  sync: async () => {
    if (!isTauriRuntime()) return;
    set({ matrix: await invoke<OutputMatrixStateDto>('get_output_matrix_state') });
  },

  setTalk: async (key, active) => {
    if (isTauriRuntime()) {
      set({ matrix: await invoke<OutputMatrixStateDto>('set_talk', { key, active }) });
      return;
    }
    // Never both: what is said in private must not also go to the mix.
    set((s) => ({
      matrix: {
        ...s.matrix,
        slateActive: key === 'slate' ? active : s.matrix.slateActive && !active,
        privateLineActive: key === 'private_line' ? active : s.matrix.privateLineActive && !active,
      },
    }));
  },

  setTalkbackInput: async (input) => {
    if (isTauriRuntime()) {
      const matrix = await invoke<OutputMatrixStateDto>('set_talkback_input', { input: input ?? -1 });
      set({ matrix });
      return;
    }
    set((s) => ({ matrix: { ...s.matrix, talkbackInput: input } }));
  },

  setEnabled: async (enabled, deviceId) => {
    if (deviceId) set({ pickedDeviceId: deviceId });
    const chosenId = get().pickedDeviceId ?? get().matrix.selectedDeviceId;
    const devName =
      get().devices.find((d) => d.id === chosenId)?.name ??
      (enabled ? 'Default System Output' : 'OFF (Safe Boot)');

    set((s) => ({
      matrix: {
        ...s.matrix,
        enabled,
        ltcOnly: false,
        liveStreamActive: enabled,
        selectedDeviceId: chosenId,
        selectedDeviceName: enabled ? devName : 'OFF (Safe Boot)',
        statusMessage: enabled
          ? `LIVE HW OUT: ${devName} (16ch @ ${s.matrix.sampleRate} Hz)`
          : 'Hardware outputs OFF (safe boot — click HW OUT to enable)',
      },
    }));
    await send('set_hardware_output_enabled', { enabled, deviceId: chosenId });
    if (enabled && get().matrix.liveStreamActive) set({ pickedDeviceId: null });
  },

  setBusRoute: async (busIndex, physicalChannel) => {
    set((s) => ({
      matrix: {
        ...s.matrix,
        busRoutes: s.matrix.busRoutes.map((r) =>
          r.busIndex === busIndex ? { ...r, physicalChannel } : r,
        ),
      },
    }));
    await send('set_bus_output_route', { busIndex, physicalChannel });
  },

  patchOptions: async (patch) => {
    set((s) => ({ matrix: { ...s.matrix, ...patch } }));
    await send('set_output_bus_options', { patch });
  },

  patchTrackSend: async (patch) => {
    set((s) => ({
      matrix: {
        ...s.matrix,
        trackSends: s.matrix.trackSends.map((t) =>
          t.index === patch.index ? { ...t, ...patch } : t,
        ),
      },
    }));
    await send('set_track_mix_send', { patch });
  },
}));

/** Tell the recorder, then show what it does. A refusal is explained, and the screen put right. */
async function send(command: string, args: Record<string, unknown>): Promise<void> {
  if (!isTauriRuntime()) return;
  const { pushBanner, dismissBanner } = useTransportStore.getState();
  try {
    useOutputMatrixStore.setState({ matrix: await invoke<OutputMatrixStateDto>(command, args) });
    dismissBanner(OUTPUT_REFUSED);
  } catch (err) {
    pushBanner({ id: `b-${OUTPUT_REFUSED}`, severity: 'WARNING', code: OUTPUT_REFUSED, message: String(err) });
    await useOutputMatrixStore.getState().sync().catch(() => undefined);
  }
}
