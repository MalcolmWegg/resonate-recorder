import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';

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
  preFaderIso: boolean;
  sendMix: boolean;
  sendIfb1: boolean;
  sendIfb2: boolean;
  mute: boolean;
}

export interface OutputMatrixStateDto {
  enabled: boolean;
  liveStreamActive: boolean;
  selectedDeviceId: string | null;
  selectedDeviceName: string;
  sampleRate: number;
  outputChannels: number;
  busRoutes: OutputRouteDto[];
  trackSends: TrackMixSendDto[];
  slateActive: boolean;
  ltcOutEnabled: boolean;
  thumperOutEnabled: boolean;
  masterMixDb: number;
  busPeaksDbfs: number[];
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
    preFaderIso: true,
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
  refresh: () => Promise<void>;
  setEnabled: (enabled: boolean, deviceId?: string | null) => Promise<void>;
  setBusRoute: (busIndex: number, physicalChannel: number) => Promise<void>;
  patchOptions: (patch: {
    slateActive?: boolean;
    ltcOutEnabled?: boolean;
    thumperOutEnabled?: boolean;
    masterMixDb?: number;
  }) => Promise<void>;
  patchTrackSend: (patch: {
    index: number;
    faderDb?: number;
    pan?: number;
    preFaderIso?: boolean;
    sendMix?: boolean;
    sendIfb1?: boolean;
    sendIfb2?: boolean;
    mute?: boolean;
  }) => Promise<void>;
}

export const useOutputMatrixStore = create<OutputMatrixStore>((set, get) => ({
  matrix: {
    enabled: false,
    liveStreamActive: false,
    selectedDeviceId: null,
    selectedDeviceName: 'OFF (Safe Boot)',
    sampleRate: 48000,
    outputChannels: 16,
    busRoutes: DEFAULT_ROUTES,
    trackSends: buildDefaultSends(16),
    slateActive: false,
    ltcOutEnabled: false,
    thumperOutEnabled: false,
    masterMixDb: 0,
    busPeaksDbfs: [-96, -96, -96, -96, -96, -96, -96, -96],
    statusMessage: 'Hardware outputs OFF (safe boot — click HW OUT to enable)',
  },
  devices: [
    {
      id: 'out:Default System Output',
      name: 'Default System Output (Virtual / Host)',
      channels: 16,
      sampleRate: 48000,
      isDefault: true,
      backend: 'WASAPI / ASIO',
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

  setEnabled: async (enabled, deviceId) => {
    const chosenId = deviceId ?? get().matrix.selectedDeviceId;
    const devName =
      get().devices.find((d) => d.id === chosenId)?.name ??
      (enabled ? 'Default System Output' : 'OFF (Safe Boot)');

    set((s) => ({
      matrix: {
        ...s.matrix,
        enabled,
        liveStreamActive: enabled,
        selectedDeviceId: chosenId,
        selectedDeviceName: enabled ? devName : 'OFF (Safe Boot)',
        statusMessage: enabled
          ? `LIVE HW OUT: ${devName} (16ch @ ${s.matrix.sampleRate} Hz)`
          : 'Hardware outputs OFF (safe boot — click HW OUT to enable)',
      },
    }));

    if (isTauriRuntime()) {
      try {
        const next = await invoke<OutputMatrixStateDto>('set_hardware_output_enabled', {
          enabled,
          deviceId: chosenId,
        });
        set({ matrix: next });
      } catch {
        // keep optimistic state
      }
    }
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
    if (isTauriRuntime()) {
      try {
        const next = await invoke<OutputMatrixStateDto>('set_bus_output_route', {
          busIndex,
          physicalChannel,
        });
        set({ matrix: next });
      } catch {
        // ignore
      }
    }
  },

  patchOptions: async (patch) => {
    set((s) => ({
      matrix: {
        ...s.matrix,
        ...patch,
      },
    }));
    if (isTauriRuntime()) {
      try {
        const next = await invoke<OutputMatrixStateDto>('set_output_bus_options', { patch });
        set({ matrix: next });
      } catch {
        // ignore
      }
    }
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
    if (isTauriRuntime()) {
      try {
        const next = await invoke<OutputMatrixStateDto>('set_track_mix_send', { patch });
        set({ matrix: next });
      } catch {
        // ignore
      }
    }
  },
}));
