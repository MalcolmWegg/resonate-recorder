import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { guardDesktopBridge } from './ipc/bridgeGuard';
import './styles/tokens.css';

const rootEl = document.getElementById('root');
if (rootEl) {
  const problem = guardDesktopBridge();
  createRoot(rootEl).render(
    <StrictMode>
      {problem ? <p role="alert" className="p-6 text-text-primary">{problem}</p> : <App />}
    </StrictMode>,
  );
}
