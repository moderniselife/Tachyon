import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';

const getMyEmail = vi.fn();
const setMyEmail = vi.fn();
vi.mock('../api/email', () => ({
  getMyEmail: () => getMyEmail(),
  setMyEmail: (e: string) => setMyEmail(e),
  clearMyEmail: vi.fn(),
}));
import EmailSection from './EmailSection';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  getMyEmail.mockReset();
  setMyEmail.mockReset();
});

async function mount() {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => { root!.render(<EmailSection />); });
}

describe('Settings email', () => {
  it('sends a confirmation link and says it is not used until opened', async () => {
    getMyEmail.mockResolvedValue({ email: null, confirmed: false, pending: null, signInEnabled: true });
    setMyEmail.mockResolvedValue({ email: null, confirmed: false, pending: 'a@b.co', signInEnabled: true });
    await mount();
    const input = host!.querySelector('input')!;
    await act(async () => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(input, 'a@b.co');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const send = [...host!.querySelectorAll('button')].find((b) => b.textContent === 'Send the link')!;
    await act(async () => { send.click(); });
    expect(setMyEmail).toHaveBeenCalledWith('a@b.co');
    expect(host!.textContent).toContain('not used');
  });

  it('shows a confirmed address with change and remove', async () => {
    getMyEmail.mockResolvedValue({ email: 'a@b.co', confirmed: true, pending: null, signInEnabled: true });
    await mount();
    expect(host!.textContent).toContain('a@b.co');
    expect([...host!.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Change', 'Remove']);
  });
});
