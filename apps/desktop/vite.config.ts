import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // The LAN companion page lives in rr-control; its tests load it from there.
    fs: { allow: ['.', '../../crates/rr-control/src/companion'] },
  },
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['./src/test/setup.ts'],
    // Full-app renders take 2-7 s on the shared CI box; the 5 s default fails under load.
    testTimeout: 30_000,
  },
});
