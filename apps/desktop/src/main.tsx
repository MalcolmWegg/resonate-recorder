import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { loadKept } from './stores/kept';
import './styles/tokens.css';

async function show(rootEl: HTMLElement): Promise<void> {
  await loadKept();
  // Only now: the stores read what is kept as soon as they are loaded.
  const { App } = await import('./App');
  createRoot(rootEl).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

const rootEl = document.getElementById('root');
if (rootEl) void show(rootEl);
