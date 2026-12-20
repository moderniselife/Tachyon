import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';

const rename = vi.fn().mockResolvedValue(undefined);
let profiles = [
  { id: '1', name: 'amy@example.com', hasPin: false, isDefault: false, maxRating: null },
  { id: '2', name: 'Kids', hasPin: false, isDefault: false, maxRating: 'PG' },
];
let current = profiles[0];
vi.mock('../lib/auth', () => ({ useAuth: () => ({ profiles, profile: current, renameProfile: rename }) }));
import { RenameProfile } from './RenameProfile';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  rename.mockClear();
  profiles = profiles.map((p) => p);
});

function mount() {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<RenameProfile />));
}

function type(input: HTMLInputElement, v: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
  act(() => {
    set.call(input, v);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

describe('RenameProfile', () => {
  it('renames the email-named first profile', async () => {
    mount();
    const input = host!.querySelector<HTMLInputElement>('#rp-name')!;
    expect(input.value).toBe('amy@example.com');
    const save = host!.querySelector<HTMLButtonElement>('button[type="submit"]')!;
    expect(save.disabled).toBe(true);
    type(input, '  Amy ');
    expect(save.disabled).toBe(false);
    await act(async () => { save.click(); });
    expect(rename).toHaveBeenCalledWith('1', '  Amy ');
  });

  it('lets a limited profile rename only itself', () => {
    current = profiles[1];
    mount();
    const select = host!.querySelector<HTMLSelectElement>('#rp-which')!;
    expect(select.value).toBe('2');
    expect(host!.querySelector<HTMLInputElement>('#rp-name')!.disabled).toBe(false);
    act(() => { select.value = '1'; select.dispatchEvent(new Event('change', { bubbles: true })); });
    expect(host!.querySelector<HTMLInputElement>('#rp-name')!.disabled).toBe(true);
    current = profiles[0];
  });
});
