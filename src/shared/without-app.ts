/**
 * Stands in for the desktop side when the interface runs in a plain browser
 * during development.
 */
export async function withoutApp(): Promise<void> {
  if (import.meta.env.DEV && !('__TAURI_INTERNALS__' in window)) {
    const { pretend } = await import('../dev/pretend');
    await pretend();
  }
}
