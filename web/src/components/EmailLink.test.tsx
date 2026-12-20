import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';

const enabled = vi.fn();
const request = vi.fn();
vi.mock('../api/email', () => ({ emailSignInOn: () => enabled(), requestEmailLink: (e: string, p?: string) => request(e, p) }));
import { EmailLink } from './EmailLink';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  enabled.mockReset();
  request.mockReset();
});

async function mount(pairCode?: string) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => { root!.render(<EmailLink pairCode={pairCode} />); });
}
const button = (label: string) => [...host!.querySelectorAll('button')].find((b) => b.textContent === label)!;

describe('EmailLink', () => {
  it('is not there when the server does not offer it', async () => {
    enabled.mockResolvedValue(false);
    await mount();
    expect(host!.textContent).toBe('');
  });

  it('asks for the link, with the TV code on a TV, and says the same thing whoever it was', async () => {
    enabled.mockResolvedValue(true);
    request.mockResolvedValue({ ok: true, message: '' });
    await mount('AB2C3D');
    await act(async () => { button('Email me a sign-in link').click(); });
    const input = host!.querySelector('input')!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, 'a@b.co');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await act(async () => { button('Send the link').click(); });
    expect(request).toHaveBeenCalledWith('a@b.co', 'AB2C3D');
    expect(host!.textContent).toContain('If that email has an account');
  });
});
