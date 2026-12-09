import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';
import type { Version } from '../api/types';
import { allVersions, versionBadge } from '../lib/versions';
import { MoreWays, MoreWaysSheet } from './MoreWays';

const v = (over: Partial<Version>): Version => ({
  fileId: '1', label: '1080p · WEB-DL · Stereo', edition: null, source: 'webdl', storage: 'disk', size: 4_000_000_000, score: 500, resolution: 1080,
  hdr: null, videoCodec: 'h264', audioChannels: 2, atmos: false, bitrateKbps: 4000, preferred: true, ...over,
});
const local = v({ fileId: '10', storage: 'local-media', copiedLocally: true });
const remote = v({ fileId: '11', storage: 'webdav', preferred: false, hidden: true, reason: 'copied-locally' });

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

function Where() {
  return <output data-testid="where">{useLocation().pathname + useLocation().search}</output>;
}

function mount(ui: React.ReactNode) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => {
    root!.render(
      <MemoryRouter initialEntries={['/title/5']}>
        <Routes>
          <Route path="*" element={<>{ui}<Where /></>} />
        </Routes>
      </MemoryRouter>,
    );
  });
  return host;
}

describe('More ways to watch', () => {
  it('lists the hidden copies after the visible ones, with badges', () => {
    const all = allVersions([local], [remote]);
    expect(all.map((x) => x.fileId)).toEqual(['10', '11']);
    expect(versionBadge(local)).toBe('Copied locally');
    expect(versionBadge(remote)).toBe('Hidden: copied locally');
    expect(versionBadge(v({}))).toBeNull();
  });

  it('shows no button when nothing is hidden', () => {
    const h = mount(<MoreWays titleId="5" versions={[local]} more={[]} />);
    expect(h.querySelector('button')).toBeNull();
  });

  it('opens a sheet with every version, source, size and the Copied locally badge', () => {
    const h = mount(<MoreWays titleId="5" versions={[local]} more={[remote]} />);
    const open = [...h.querySelectorAll('button')].find((b) => b.textContent === 'More ways to watch')!;
    expect(open).toBeTruthy();
    act(() => open.click());
    const dialog = document.querySelector('[role="dialog"]')!;
    expect(dialog.getAttribute('aria-label')).toBe('More ways to watch');
    const rows = dialog.querySelectorAll('.ways-row');
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain('local-media');
    expect(rows[0].textContent).toContain('Copied locally');
    expect(rows[0].textContent).toContain('plays by default');
    expect(rows[1].textContent).toContain('webdav');
    expect(rows[1].textContent).toContain('Hidden: copied locally');
    expect(rows[1].textContent).toContain('4.0 GB');
  });

  it('plays the chosen version by file id, and Escape closes it', () => {
    const h = mount(<MoreWays titleId="5" versions={[local]} more={[remote]} />);
    act(() => ([...h.querySelectorAll('button')].find((b) => b.textContent === 'More ways to watch')!).click());
    const play = document.querySelector('a[aria-label^="Play"][aria-label*="webdav"]') as HTMLAnchorElement;
    expect(play.getAttribute('href')).toBe('/play/5?file=11');
    act(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    });
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it('closes from the close button and keeps the page where it was', () => {
    const onClose = vi.fn();
    mount(<MoreWaysSheet titleId="5" versions={[local]} more={[remote]} onClose={onClose} />);
    act(() => (document.querySelector('button[aria-label="Close"]') as HTMLButtonElement).click());
    expect(onClose).toHaveBeenCalled();
    expect(document.querySelector('[data-testid="where"]')!.textContent).toBe('/title/5');
  });
});
