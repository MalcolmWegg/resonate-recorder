import { expect, it, vi } from 'vitest';

const { env } = vi.hoisted(() => ({ env: vi.fn() }));
vi.mock('../ipc/commands', async (original) => ({
  ...(await original<typeof import('../ipc/commands')>()),
  cmdGetRuntimeEnv: env,
}));

import { useRuntimeStore } from '../stores/runtimeStore';

it('STRICT NDA never reads ON while the recorder still uses its normal folder', async () => {
  env.mockResolvedValue({ ...useRuntimeStore.getState().runtimeEnv, mode: 'installed', usesAppdata: true });
  await useRuntimeStore.getState().toggleStrictNda();
  expect(useRuntimeStore.getState().strictNdaMode).toBe(false);
});
