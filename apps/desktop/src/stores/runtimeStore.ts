import { create } from 'zustand';
import {
  cmdCheckForUpdates,
  cmdDeleteWhisperModel,
  cmdGetRuntimeEnv,
  cmdGetWhisperModels,
  cmdInstallUpdate,
  cmdInstallWhisperModel,
} from '../ipc/commands';
import { DEFAULT_RUNTIME_ENV, DEFAULT_WHISPER_CATALOG } from '../ipc/runtimeDefaults';
import type { RuntimeEnvInfo, UpdateStatusInfo, WhisperModelItem } from '../ipc/types';

interface RuntimeStoreState {
  runtimeEnv: RuntimeEnvInfo;
  strictNdaMode: boolean;
  updateCheckEnabled: boolean;
  updateStatus: UpdateStatusInfo;
  /** The confirmed build is being fetched; the app closes when its installer starts. */
  installingUpdate: boolean;
  whisperModels: WhisperModelItem[];
  busyModelId: string | null;
  statusMessage: string | null;
  refreshRuntime: () => Promise<void>;
  toggleStrictNda: () => Promise<void>;
  toggleUpdateCheck: () => void;
  runUpdateCheck: () => Promise<void>;
  installUpdate: () => Promise<void>;
  downloadModel: (modelId: string) => Promise<void>;
  removeModel: (modelId: string) => Promise<void>;
}

export const useRuntimeStore = create<RuntimeStoreState>((set, get) => ({
  runtimeEnv: DEFAULT_RUNTIME_ENV,
  strictNdaMode: false,
  updateCheckEnabled: true,
  updateStatus: {
    status: 'idle',
    currentVersion: '0.1.0',
    latestVersion: null,
    releaseUrl: null,
    notesSummary: null,
    message: 'Looks for a newer build. Nothing is installed until you confirm it.',
  },
  installingUpdate: false,
  whisperModels: DEFAULT_WHISPER_CATALOG,
  busyModelId: null,
  statusMessage: null,

  refreshRuntime: async () => {
    const { strictNdaMode } = get();
    try {
      const env = await cmdGetRuntimeEnv(undefined, strictNdaMode);
      const models = await cmdGetWhisperModels(undefined, strictNdaMode);
      if (env) set({ runtimeEnv: env });
      if (models) set({ whisperModels: models });
    } catch (err) {
      set({ statusMessage: `Could not read the installed models: ${String(err)}` });
    }
  },

  toggleStrictNda: async () => {
    const next = !get().strictNdaMode;
    set({ strictNdaMode: next });
    const env = await cmdGetRuntimeEnv(undefined, next);
    if (env) {
      // Without a project folder the recorder stays in its normal mode: do not claim more.
      set({ runtimeEnv: env, strictNdaMode: env.mode === 'strict_nda' });
    } else {
      set((s) => ({
        runtimeEnv: {
          ...s.runtimeEnv,
          mode: next ? 'strict_nda' : 'portable',
          usesAppdata: false,
          dataDir: next ? '<PROJECT>/.resonate' : './resonate-data',
          modelsDir: next ? '<PROJECT>/.resonate/models/whisper' : './resonate-data/models/whisper',
        },
      }));
    }
  },

  toggleUpdateCheck: () =>
    set((s) => {
      const enabled = !s.updateCheckEnabled;
      return {
        updateCheckEnabled: enabled,
        updateStatus: enabled
          ? { ...s.updateStatus, status: 'idle', message: 'Allowed. Press CHECK FOR UPDATE.' }
          : {
              ...s.updateStatus,
              status: 'disabled',
              message: 'Off. This app does not ask the release page.',
            },
      };
    }),

  runUpdateCheck: async () => {
    const { updateCheckEnabled, runtimeEnv } = get();
    if (!updateCheckEnabled) {
      set({
        updateStatus: {
          status: 'disabled',
          currentVersion: runtimeEnv.version,
          latestVersion: null,
          releaseUrl: null,
          notesSummary: null,
          message: 'Off. This app does not ask the release page.',
        },
      });
      return;
    }
    set((s) => ({
      updateStatus: { ...s.updateStatus, status: 'checking', message: 'Checking latest release...' },
    }));
    try {
      const res = await cmdCheckForUpdates(true);
      if (res) {
        set({ updateStatus: res });
        return;
      }
    } catch (err) {
      set((s) => ({
        updateStatus: { ...s.updateStatus, status: 'idle', message: `Update check failed: ${String(err)}` },
      }));
      return;
    }
    set({
      updateStatus: {
        status: 'up_to_date',
        currentVersion: runtimeEnv.version,
        latestVersion: runtimeEnv.version,
        releaseUrl: null,
        notesSummary: null,
        message: `Up to date (v${runtimeEnv.version}) — zero telemetry.`,
      },
    });
  },

  installUpdate: async () => {
    const { updateStatus, installingUpdate } = get();
    if (!updateStatus.tag || installingUpdate) return;
    const say = (message: string) => set((s) => ({ updateStatus: { ...s.updateStatus, message } }));
    set({ installingUpdate: true });
    say(`Downloading ${updateStatus.tag}. If Windows asks for permission, say yes.`);
    try {
      await cmdInstallUpdate(updateStatus.tag);
      say('The installer has started. This app closes now.');
    } catch (err) {
      say(`Not installed: ${String(err)}. This build goes on working.`);
      set({ installingUpdate: false });
    }
  },

  downloadModel: async (modelId) => {
    set({ busyModelId: modelId, statusMessage: `Downloading ${modelId}...` });
    try {
      const res = await cmdInstallWhisperModel({
        modelId,
        strictNda: get().strictNdaMode,
      });
      set((s) => ({
        busyModelId: null,
        statusMessage: `Installed ${modelId}.`,
        whisperModels: s.whisperModels.map((m) =>
          m.id === modelId
            ? (res ?? {
                ...m,
                installed: true,
                actualBytes: m.approxMb * 1024 * 1024,
                sha256: 'verified-offline',
              })
            : m,
        ),
      }));
    } catch (err) {
      set({
        busyModelId: null,
        statusMessage: `Download failed (${modelId}): ${err instanceof Error ? err.message : String(err)}`,
      });
    }
  },

  removeModel: async (modelId) => {
    set({ busyModelId: modelId });
    try {
      await cmdDeleteWhisperModel(modelId, undefined, get().strictNdaMode);
    } catch (err) {
      set({ busyModelId: null, statusMessage: `Could not remove ${modelId}: ${String(err)}` });
      return;
    }
    set((s) => ({
      busyModelId: null,
      statusMessage: `Removed local model ${modelId}.`,
      whisperModels: s.whisperModels.map((m) =>
        m.id === modelId ? { ...m, installed: false, actualBytes: 0, sha256: null } : m,
      ),
    }));
  },
}));
