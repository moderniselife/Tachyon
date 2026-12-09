import { describe, expect, it } from 'vitest';
import { trackInputModality } from './inputModality';

describe('trackInputModality', () => {
  it('follows the last kind of input, ignoring modifier keys', () => {
    const root = document.createElement('div');
    const stop = trackInputModality(root);
    window.dispatchEvent(new Event('pointerdown'));
    expect(root.dataset.input).toBe('pointer');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift' }));
    expect(root.dataset.input).toBe('pointer');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown' }));
    expect(root.dataset.input).toBe('keys');
    stop();
    window.dispatchEvent(new Event('pointerdown'));
    expect(root.dataset.input).toBe('keys');
  });
});
