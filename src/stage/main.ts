import { getCurrentWindow } from '@tauri-apps/api/window';
import { api } from '../shared/api';
import { withoutApp } from '../shared/without-app';
import { Stage } from './stage';

await withoutApp();

document.body.style.cssText = 'margin: 0; background: #09080a; cursor: none; overflow: hidden';
const root = document.querySelector<HTMLElement>('#stage')!;
root.style.cssText = 'width: 100vw; height: 100vh';
new Stage(root);

// The mouse shows up only while someone moves it.
let hide = 0;
addEventListener('mousemove', () => {
  document.body.style.cursor = 'default';
  clearTimeout(hide);
  hide = window.setTimeout(() => (document.body.style.cursor = 'none'), 1500);
});
addEventListener('keydown', (event) => {
  if (event.key === 'Escape') void api.closeStage();
});
addEventListener('dblclick', async () => {
  const current = getCurrentWindow();
  await current.setFullscreen(!(await current.isFullscreen()));
});

/** Keeps the display on. The lock ends whenever the window is hidden. */
async function stayAwake(): Promise<void> {
  if (document.visibilityState !== 'visible') return;
  try {
    await navigator.wakeLock.request('screen');
  } catch (error) {
    console.warn('The display may turn off:', error);
  }
}
document.addEventListener('visibilitychange', () => void stayAwake());
void stayAwake();
