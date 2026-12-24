import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { readdirSync, readFileSync } from 'node:fs';

/** Fonts, character maps and picture decoders the PDF reader asks for while it draws a page. */
const pdfFiles = () => ({
  name: 'pdf-reader-files',
  apply: 'build' as const,
  generateBundle(this: { emitFile: (f: { type: 'asset'; fileName: string; source: Uint8Array }) => string }) {
    for (const dir of ['cmaps', 'standard_fonts', 'wasm']) {
      const from = `node_modules/pdfjs-dist/${dir}`;
      for (const f of readdirSync(from)) this.emitFile({ type: 'asset', fileName: `pdfjs/${dir}/${f}`, source: readFileSync(`${from}/${f}`) });
    }
  },
});

export default defineConfig({
  plugins: [react(), pdfFiles()],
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
