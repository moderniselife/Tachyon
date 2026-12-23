import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import { StopNotice } from './StopNotice';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

function Where() {
  return <output>{JSON.stringify(useLocation().state)}</output>;
}

function show(state: unknown) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => {
    root!.render(
      <MemoryRouter initialEntries={[{ pathname: '/title/1', state }]}>
        <Routes>
          <Route path="/title/:id" element={<><StopNotice /><Where /></>} />
        </Routes>
      </MemoryRouter>,
    );
  });
  return host;
}

describe('StopNotice', () => {
  it('shows the admin message and clears it on OK', () => {
    const h = show({ stopMessage: 'Server maintenance, back in 10 minutes' });
    expect(h.querySelector('[role="alert"]')?.textContent).toContain('Server maintenance, back in 10 minutes');
    act(() => h.querySelector('button')!.click());
    expect(h.querySelector('[role="alert"]')).toBeNull();
    expect(h.querySelector('output')?.textContent).toBe('null');
  });
  it('shows nothing without a message', () => {
    const h = show(null);
    expect(h.querySelector('[role="alert"]')).toBeNull();
  });
});
