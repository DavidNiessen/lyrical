import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { withoutApp } from '../shared/without-app';
import { App } from './App';
import './control.css';

await withoutApp();
createRoot(document.querySelector('#app')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
// The window stays hidden until there is something to see.
requestAnimationFrame(() => void getCurrentWindow().show());
