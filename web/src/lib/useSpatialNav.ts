import { useEffect } from 'react';
import { useNavigate } from 'react-router-dom';
import { isBackKey, isTextInput, KEY_DIR, moveFocus } from './focus';

/**
 * D-pad / arrow-key spatial navigation. Enter activates natively (links and buttons).
 * Back / Escape goes back in history. Handlers further down the tree can claim a key with
 * preventDefault() (the player's scrub bar does this for Left/Right).
 */
export function useSpatialNav(enabled: boolean): void {
  const navigate = useNavigate();
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
      const typing = isTextInput(document.activeElement);
      const dir = KEY_DIR[e.key];
      if (dir) {
        // Inside a text field Left/Right edit the text; Up/Down leave it.
        if (typing && (dir === 'left' || dir === 'right')) return;
        e.preventDefault();
        moveFocus(dir);
        return;
      }
      if (isBackKey(e)) {
        if (typing && e.key === 'Backspace') return;
        if (document.querySelector('[data-focus-trap]')) return;
        e.preventDefault();
        if (window.history.length > 1) navigate(-1);
        else navigate('/');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [enabled, navigate]);
}
