/**
 * Marks <html data-input> with how the person last interacted: 'pointer' (mouse, touch, pen) or
 * 'keys' (keyboard, TV remote). Focus rings only show for keys, so clicking around never leaves a
 * ring behind, while keyboard and remote users always see where they are.
 */
export function trackInputModality(root: HTMLElement = document.documentElement): () => void {
  const set = (v: 'pointer' | 'keys') => {
    if (root.dataset.input !== v) root.dataset.input = v;
  };
  const onPointer = () => set('pointer');
  const onKey = (e: KeyboardEvent) => {
    // Modifier-only presses (Cmd+click, Shift+click) don't make it a keyboard session.
    if (e.metaKey || e.ctrlKey || e.altKey || ['Shift', 'Meta', 'Control', 'Alt'].includes(e.key)) return;
    set('keys');
  };
  window.addEventListener('pointerdown', onPointer, true);
  window.addEventListener('keydown', onKey, true);
  return () => {
    window.removeEventListener('pointerdown', onPointer, true);
    window.removeEventListener('keydown', onKey, true);
  };
}
