import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { publishMeterFrame } from './meterBus';
import type { MeterFrame } from './types';

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && typeof window.__TAURI_INTERNALS__ !== 'undefined';
}

export async function invokeBridge<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return invoke<T>(command, args);
}

export async function subscribeTauriMeters(): Promise<() => void> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const unlisten = await listen<MeterFrame>('meter-frame', (event) => {
    publishMeterFrame(event.payload);
  });
  return unlisten;
}
