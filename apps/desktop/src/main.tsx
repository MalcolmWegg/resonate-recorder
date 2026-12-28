import { StrictMode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { FaultScreen } from './components/common/FaultScreen';
import { WindowGuard } from './components/common/Guard';
import { timesAgain } from './ipc/pageAgain';
import { noteWindowError, watchForErrors } from './ipc/windowErrors';
import { loadKept } from './stores/kept';
import './styles/tokens.css';

/** So many new pages within a minute: perhaps what the screens remember does it. */
const WITHOUT_KEPT = 4;

async function show(root: Root): Promise<void> {
  await loadKept(timesAgain() >= WITHOUT_KEPT);
  // Only now: the stores read what is kept as soon as they are loaded.
  const { App } = await import('./App');
  root.render(
    <StrictMode>
      <WindowGuard>
        <App />
      </WindowGuard>
    </StrictMode>,
  );
}

watchForErrors();
const rootEl = document.getElementById('root');
if (rootEl) {
  const root = createRoot(rootEl);
  show(root).catch((err) => {
    noteWindowError('starting the window', err);
    root.render(<FaultScreen />);
  });
}
