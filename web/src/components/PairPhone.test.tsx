import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';

const info = vi.fn();
const approve = vi.fn();
vi.mock('../lib/auth', () => ({ useAuth: () => ({ user: { name: 'amy' }, profile: { name: 'Amy' } }) }));
vi.mock('../api/pairing', () => ({ pairingInfo: (c: string) => info(c), approvePairing: (c: string) => approve(c) }));
import { PairPhone } from './PairPhone';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  info.mockReset();
  approve.mockReset();
});

function mount(first?: string) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(<PairPhone first={first} />));
}

const click = async (label: string) => {
  const b = [...host!.querySelectorAll('button')].find((x) => x.textContent === label)!;
  await act(async () => { b.click(); });
};

describe('PairPhone', () => {
  it('asks "Sign in <TV> as <profile>?" and approves only on yes', async () => {
    info.mockResolvedValue({ valid: true, device: 'Apple TV' });
    approve.mockResolvedValue({ ok: true, device: 'Apple TV' });
    mount('ab2c3d');
    await click('Next');
    expect(info).toHaveBeenCalledWith('AB2C3D');
    expect(host!.textContent).toContain('Sign in Apple TV as Amy?');
    expect(approve).not.toHaveBeenCalled();
    await click('Sign in');
    expect(approve).toHaveBeenCalledWith('AB2C3D');
    expect(host!.textContent).toContain('Apple TV is signed in');
  });

  it('says so plainly when the code is wrong, and approves nothing', async () => {
    info.mockRejectedValue(new Error('404'));
    mount('ab2c3d');
    await click('Next');
    expect(host!.textContent).toContain('wrong or has run out');
    expect(approve).not.toHaveBeenCalled();
  });
});
