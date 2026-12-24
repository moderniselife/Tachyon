import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, createRef, useRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { api } from '../api/client';
import type { Preferences } from '../api/ai';
import type { PlaySession } from '../api/types';
import { useDub, type HlsAudio } from './useDub';

const languages = {
  enabled: true,
  languages: [{ code: 'ar-EG', name: 'Arabic (Egyptian)' }, { code: 'es', name: 'Spanish' }],
  mixes: [{ id: 'duck', name: 'With the original sound underneath' }, { id: 'voice', name: 'Voices only' }],
  preferred: { language: null, mix: 'duck' },
};
const dubTrack = (index: number) => ({ index, type: 'audio', codec: 'aac', language: 'ar-EG', title: null, default: false, generated: 'ai-dub', state: 'pending' });
const session = (dub: boolean) => ({ id: 's1', tracks: [{ index: 1, type: 'audio', codec: 'eac3', language: 'eng', title: null, default: true }, ...(dub ? [dubTrack(5000), dubTrack(5001)] : [])] }) as unknown as PlaySession;
const hls = (): HlsAudio => ({
  audioTrack: 0,
  audioTracks: [
    { name: 'Original', url: '', lang: 'en' },
    { name: 'Arabic (Egyptian) (dub over original, ducked)', url: 'http://h/hls/s1/dub/duck/index.m3u8', lang: 'ar-EG' },
    { name: 'Arabic (Egyptian) (dub, voice only)', url: 'http://h/hls/s1/dub/voice/index.m3u8', lang: 'ar-EG' },
  ],
});

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  vi.restoreAllMocks();
});

function Harness({ s, on, prefs, player, restart }: { s: PlaySession; on: boolean; prefs?: Preferences; player: HlsAudio; restart: () => void }) {
  const hlsRef = useRef<unknown>(player);
  const dub = useDub({ session: s, videoRef: createRef<HTMLVideoElement>() as never, hlsRef, on, prefs, restart });
  return (
    <div>
      {dub.items.map((i) => (
        <button key={i.key} type="button" data-selected={i.selected ? '1' : '0'} className={i.section ? 'h' : ''} onClick={i.onSelect}>{i.label}</button>
      ))}
      <p id="line">{dub.line ?? ''}</p>
    </div>
  );
}

async function mount(props: Parameters<typeof Harness>[0]) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => {
    root!.render(<QueryClientProvider client={qc}><Harness {...props} /></QueryClientProvider>);
  });
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
}
const click = async (label: string) => {
  const b = [...host!.querySelectorAll('button')].find((x) => x.textContent === label)!;
  await act(async () => { b.click(); await new Promise((r) => setTimeout(r, 20)); });
};
const labels = () => [...host!.querySelectorAll('button')].map((b) => b.textContent);

function server(status: object = { state: 'preparing', leadSecs: 0, etaSecs: 20, error: null, language: 'ar-EG', mix: 'duck' }) {
  vi.spyOn(api, 'get').mockImplementation(((path: string) => {
    if (path === '/ai/dub/languages') return Promise.resolve(languages);
    if (path === '/ai/dub/s1/status') return Promise.resolve(status);
    return Promise.reject(new Error(path));
  }) as never);
  const post = vi.spyOn(api, 'post').mockResolvedValue({ ...status, reloadPlaylist: false } as never);
  const put = vi.spyOn(api, 'put').mockResolvedValue({ subtitleLanguage: null, dubLanguage: 'ar-EG', dubMix: 'duck' } as never);
  return { post, put };
}

describe('the dub picker', () => {
  it('is not there when dubbing is off', async () => {
    server();
    await mount({ s: session(true), on: false, player: hls(), restart: vi.fn() });
    expect(labels()).toEqual([]);
  });

  it('is not there when the server says this profile has none (a children\'s profile, nothing set up)', async () => {
    server();
    vi.spyOn(api, 'get').mockResolvedValue({ ...languages, enabled: false, languages: [], kidsBlocked: true } as never);
    await mount({ s: session(true), on: true, player: hls(), restart: vi.fn() });
    expect(labels()).toEqual([]);
  });

  it('lists the languages and the two mixes', async () => {
    server();
    await mount({ s: session(true), on: true, player: hls(), restart: vi.fn() });
    expect(labels()).toEqual(['Dub into…', 'Original sound', 'Arabic (Egyptian)', 'Spanish', 'Dub style', 'With the original sound underneath', 'Voices only']);
  });

  it('switches the sound inside the stream, without loading it again, and says the dub is starting', async () => {
    const { post } = server();
    const player = hls();
    const restart = vi.fn();
    await mount({ s: session(true), on: true, player, restart });
    await click('Arabic (Egyptian)');
    expect(post).toHaveBeenCalledWith('/ai/dub/start', { session: 's1', language: 'ar-EG', mix: 'duck', positionMs: 0 });
    expect(player.audioTrack).toBe(1);
    expect(restart).not.toHaveBeenCalled();
    expect(host!.querySelector('#line')!.textContent).toBe('Dub starting, about 20 s');
    // the other mix is the other rendition
    await click('Voices only');
    expect(player.audioTrack).toBe(2);
    // and back to the original sound
    await click('Original sound');
    expect(player.audioTrack).toBe(0);
  });

  it('turns itself on from the profile default when the stream offers that language', async () => {
    const { post } = server();
    const player = hls();
    await mount({ s: session(true), on: true, prefs: { subtitleLanguage: null, dubLanguage: 'ar-EG', dubMix: 'voice' }, player, restart: vi.fn() });
    expect(post).toHaveBeenCalledWith('/ai/dub/start', expect.objectContaining({ language: 'ar-EG', mix: 'voice' }));
    expect(player.audioTrack).toBe(2);
  });

  it('saves the choice and opens a new stream when this one was made without that dub', async () => {
    const { post, put } = server();
    const restart = vi.fn();
    await mount({ s: session(false), on: true, player: hls(), restart });
    await click('Spanish');
    expect(put).toHaveBeenCalledWith('/preferences', { dubLanguage: 'es', dubMix: 'duck' });
    expect(post).not.toHaveBeenCalled();
    expect(restart).toHaveBeenCalledTimes(1);
  });

  it('says so in plain words when the monthly limit is used up', async () => {
    server({ state: 'stopped', leadSecs: 0, etaSecs: null, error: null, language: 'ar-EG', mix: 'duck' });
    await mount({ s: session(true), on: true, player: hls(), restart: vi.fn() });
    await click('Arabic (Egyptian)');
    expect(host!.querySelector('#line')!.textContent).toContain('Monthly AI limit reached');
  });

  it('says when the dub could not start', async () => {
    const { post } = server();
    const { ApiError } = await import('../api/client');
    post.mockRejectedValue(new ApiError(503, 'unavailable', 'x'));
    await mount({ s: session(true), on: true, player: hls(), restart: vi.fn() });
    await click('Arabic (Egyptian)');
    expect(host!.querySelector('#line')!.textContent).toContain('not set up');
  });
});
